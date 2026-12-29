//! Only jobs submitted by the workbench are exposed. Engine credentials, Agent
//! jobs and scratch paths stay on the Hub. Completed clips survive model stops.
use super::*;
use base64::{engine::general_purpose::STANDARD, Engine as _};
use std::io::{Seek, SeekFrom};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_BYTES: u64 = 128 << 20;
const CHUNK: u64 = 512 << 10;
const MAX_JOBS: usize = 256;

type Body = (String, Vec<u8>);
fn body_json(value: Value) -> Body {
    ("application/json".into(), value.to_string().into_bytes())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Generate {
    id: String,
    prompt: String,
    width: u32,
    height: u32,
    frames: Option<u32>,
    seconds: Option<f64>,
    fps: Option<f64>,
    steps: u32,
    seed: Option<u32>,
    first: Option<String>,
    last: Option<String>,
}

impl Generate {
    fn validate(&self, kind: Kind, only_text: bool) -> Result<u32> {
        if self.prompt.trim().is_empty() || self.prompt.len() > 8192 || self.prompt.contains('\0') {
            return Err("请填写提示词，最多 8192 字节。".into());
        }
        let (unit, max_edge, max_area, min_steps, max_steps) = match kind {
            Kind::Magi => (16, 1920, 1920 * 1920, 1, 100),
            Kind::Nomas => (32, 1280, 1280 * 704, 1, 32),
            Kind::H3Image => (32, 2048, 2048 * 2048, 6, 6),
            Kind::Qwen => (32, 2048, 2048 * 2048, 2, 100),
            Kind::Pika => (32, 4096, 1344 * 768, 6, 6),
            Kind::H3 => (32, 4096, 1344 * 768, 2, 100),
        };
        if ![self.width, self.height]
            .iter()
            .all(|n| (64..=max_edge).contains(n) && n % unit == 0)
            || self.width * self.height > max_area
        {
            return Err(format!("画幅超出模型限制，宽高应为 {unit} 的倍数。"));
        }
        if !(min_steps..=max_steps).contains(&self.steps)
            || self.seed.is_some_and(|v| v > i32::MAX as u32)
        {
            return Err("请检查采样步数和随机种子。".into());
        }
        if only_text && kind != Kind::Nomas && (self.first.is_some() || self.last.is_some()) {
            return Err("此启动项只接受文字，请在启动配置中启用图片输入并重启。".into());
        }
        if !matches!(kind, Kind::H3 | Kind::Pika) && self.last.is_some() {
            return Err("此模型不支持尾帧。".into());
        }
        match (kind, self.frames, self.seconds, self.fps) {
            (Kind::H3 | Kind::Pika, Some(n @ 124..=345), None, None) if n % 17 == 5 => Ok(n),
            (Kind::Qwen | Kind::H3Image, None, None, None) => Ok(0),
            (Kind::Nomas, None, None, None) => Ok(if self.first.is_some() { 12 } else { 20 }),
            (Kind::Magi, None, Some(seconds), Some(fps))
                if seconds > 0. && seconds <= 30. && [12.5, 25.].contains(&fps) =>
            {
                // Same VAE rounding and optional last frame as FastMAGI2 Layout.
                let tail = u32::from(fps == 25.);
                let intervals = ((seconds * fps - 1. - tail as f64) / 4. - 1e-9).ceil() as u32;
                if (intervals + 1) * (self.width / 16) * (self.height / 16) > 240000 {
                    return Err("请缩短视频时长或降低分辨率。".into());
                }
                Ok(1 + intervals * 4 + tail)
            }
            _ => Err("时长或帧率与模型不匹配。".into()),
        }
    }
    fn body(&self, kind: Kind, seed: u32) -> Result<Body> {
        let mut fields = json!({"prompt":self.prompt.trim(),"seed":seed});
        if kind == Kind::Nomas {
            fields["width"] = json!(self.width);
            fields["height"] = json!(self.height);
            fields["steps"] = json!(self.steps);
        } else {
            fields["size"] = json!(format!("{}x{}", self.width, self.height));
            fields["num_inference_steps"] = json!(self.steps);
            match kind {
                Kind::H3 | Kind::Pika => fields["frames"] = json!(self.frames),
                Kind::H3Image => fields["min_generation_area"] = json!(self.width * self.height),
                Kind::Magi => {
                    fields["seconds"] = json!(self.seconds);
                    fields["fps"] = json!(self.fps);
                }
                _ => {}
            }
        }
        if self.first.is_none() && self.last.is_none() {
            return Ok(body_json(fields));
        }
        let png = kind.group() != "video";
        let (name, ext, mime) = if png {
            ("image", "png", "png")
        } else {
            ("first_frame", "jpg", "jpeg")
        };
        let boundary = format!("fastllm{}", Uuid::new_v4().simple());
        let mut body = Vec::new();
        for (key, value) in fields.as_object().unwrap() {
            let text = value
                .as_str()
                .map(str::to_owned)
                .unwrap_or_else(|| value.to_string());
            write!(
                body,
                "--{boundary}\r\nContent-Disposition: form-data; name=\"{key}\"\r\n\r\n{text}\r\n"
            )
            .map_err(err)?;
        }
        for (key, img) in [(name, &self.first), ("last_frame", &self.last)] {
            let Some(img) = img else { continue };
            let bytes = STANDARD.decode(img).map_err(|_| "图片编码无效。")?;
            let valid = if png {
                bytes.starts_with(b"\x89PNG\r\n\x1a\n")
            } else {
                bytes.starts_with(b"\xff\xd8\xff") && bytes.ends_with(b"\xff\xd9")
            };
            if bytes.len() > 3 << 20 || !valid {
                return Err("请选择有效的图片，处理后每张最多 3 MiB。".into());
            }
            write!(body, "--{boundary}\r\nContent-Disposition: form-data; name=\"{key}\"; filename=\"frame.{ext}\"\r\nContent-Type: image/{mime}\r\n\r\n").map_err(err)?;
            body.extend_from_slice(&bytes);
            body.extend_from_slice(b"\r\n");
        }
        write!(body, "--{boundary}--\r\n").map_err(err)?;
        Ok((format!("multipart/form-data; boundary={boundary}"), body))
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Motion {
    id: String,
    cursor: String,
    action: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Release {
    id: String,
    cursor: String,
}
// Only the Hub's latest clip ID is a valid cursor. Native credentials and identifiers
// cannot be supplied by the client or restored from a previous engine process.
struct Scene {
    handle: String,
    clip: Clip,
    updated: Instant,
}
#[derive(Default, Clone)]
pub(super) struct World(Arc<Mutex<Option<Scene>>>);
impl World {
    // FastNomas releases its state 600 seconds after the last completed job.
    // An in-flight movement can run past the previous deadline.
    fn current(&self, busy: bool, can_move: bool) -> Option<Value> {
        let mut world = self.0.lock().unwrap();
        let scene = world.as_ref()?;
        if !busy && scene.updated.elapsed() >= Duration::from_secs(600) {
            *world = None;
            return None;
        }
        let clip = &scene.clip;
        Some(json!({"id":clip.entry, "cursor":clip.id, "prompt":clip.prompt,"can_move":can_move}))
    }
    fn handle(&self, cursor: &str) -> Result<(String, Clip)> {
        self.0
            .lock()
            .unwrap()
            .as_ref()
            .filter(|w| w.clip.id == cursor)
            .map(|s| (s.handle.clone(), s.clip.clone()))
            .ok_or_else(|| "场景已更改，请刷新后再试。".into())
    }
    fn clear(&self) {
        *self.0.lock().unwrap() = None;
    }
}

#[derive(Default, Clone, Copy, Serialize, Deserialize, PartialEq, Debug)]
#[serde(rename_all = "lowercase")]
enum Group {
    #[default]
    Video,
    Image,
    World,
}
impl Group {
    fn ext(self) -> &'static str {
        if self == Group::Image {
            "png"
        } else {
            "mp4"
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
struct Clip {
    #[serde(default)]
    group: Group,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    fps: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    seconds: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    action: Option<String>,
    id: String,
    entry: String,
    model: String,
    prompt: String,
    width: u32,
    height: u32,
    frames: u32,
    steps: u32,
    seed: u32,
    first: bool,
    last: bool,
    created: u64,
    elapsed: u64,
    status: String,
    stage: String,
    progress: u32,
    current: u32,
    total: u32,
    error: Option<String>,
}
impl Clip {
    fn pending(&self) -> bool {
        matches!(
            self.status.as_str(),
            "queued" | "in_progress" | "cancelling"
        )
    }
}
struct Job {
    clip: Arc<Mutex<Clip>>,
    cancel: Arc<AtomicBool>,
}
impl Job {
    fn new(clip: Clip) -> Self {
        Self {
            clip: Arc::new(Mutex::new(clip)),
            cancel: Arc::new(AtomicBool::new(false)),
        }
    }
}
#[derive(Default)]
pub(super) struct Library {
    jobs: BTreeMap<String, Job>,
}
fn valid_id(id: &str) -> bool {
    Uuid::parse_str(id).is_ok_and(|v| v.to_string() == id)
}
fn hex_id(id: &str, prefix: &str) -> bool {
    id.strip_prefix(prefix).is_some_and(|s| {
        s.len() == 32
            && s.bytes()
                .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
    })
}
fn native_id(id: &str, group: Group) -> bool {
    if group == Group::World {
        return hex_id(id, "video_");
    }
    id.strip_prefix(if group == Group::Image {
        "image_"
    } else {
        "video_"
    })
    .and_then(|rest| rest.split_once('_'))
    .is_some_and(|(a, b)| {
        [a, b]
            .iter()
            .all(|s| !s.is_empty() && s.len() <= 22 && s.bytes().all(|c| c.is_ascii_digit()))
    })
}
fn directory(home: &Path) -> Result<PathBuf> {
    let dir = home.join("videos");
    if !dir.exists() {
        let mut builder = fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.create(&dir).map_err(err)?;
    }
    if dir.is_symlink() || !dir.is_dir() {
        return Err("作品目录不可用。".into());
    }
    Ok(dir)
}
impl Library {
    pub(super) fn load(home: &Path) -> Self {
        let mut lib = Self::default();
        let dir = home.join("videos");
        if dir.is_symlink() {
            return lib;
        }
        let Ok(list) = fs::read_dir(dir) else {
            return lib;
        };
        for file in list.flatten() {
            if lib.jobs.len() >= MAX_JOBS {
                break;
            }
            let path = file.path();
            let Some(id) = path.file_stem().and_then(|v| v.to_str()) else {
                continue;
            };
            if path.extension().is_none_or(|e| e != "json")
                || !valid_id(id)
                || !file.file_type().is_ok_and(|t| t.is_file())
                || !file.metadata().is_ok_and(|m| m.len() <= 65536)
            {
                continue;
            }
            let Some(clip) = fs::read(&path)
                .ok()
                .and_then(|v| serde_json::from_slice::<Clip>(&v).ok())
            else {
                continue;
            };
            let media = path.with_extension(clip.group.ext());
            if clip.id == id && clip.status == "completed" && media.is_file() && !media.is_symlink()
            {
                lib.jobs.insert(id.into(), Job::new(clip));
            }
        }
        lib
    }
    pub(super) fn busy(&self, entry: &str) -> bool {
        self.jobs.values().any(|j| {
            let c = j.clip.lock().unwrap();
            c.entry == entry && c.pending()
        })
    }
    fn get(&self, id: &str) -> Result<&Job> {
        self.jobs
            .get(id)
            .filter(|_| valid_id(id))
            .ok_or_else(|| "没有找到这个任务。".into())
    }
    fn open(&self, home: &Path, id: &str) -> Result<(File, &'static str)> {
        let clip = self.get(id)?.clip.lock().unwrap();
        if clip.status != "completed" {
            return Err("作品尚未完成。".into());
        }
        let ext = clip.group.ext();
        let path = directory(home)?.join(format!("{id}.{ext}"));
        if path.is_symlink() || !path.is_file() {
            return Err("作品文件不可用。".into());
        }
        let file = File::open(path).map_err(err)?;
        if !(12..=MAX_BYTES).contains(&file.metadata().map_err(err)?.len()) {
            return Err("作品大小异常。".into());
        }
        Ok((file, ext))
    }
}
impl Drop for Library {
    fn drop(&mut self) {
        for job in self.jobs.values() {
            job.cancel.store(true, Ordering::Release)
        }
    }
}
impl Studio {
    pub fn open_work(&self, id: &str) -> Result<(File, &'static str)> {
        self.media.works.open(&self.home, id)
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReadChunk {
    id: String,
    offset: u64,
}

impl Manager {
    pub(in crate::studio) fn workbench_call(
        &mut self,
        method: &str,
        params: Value,
        home: &Path,
    ) -> Result<Value> {
        let lib = &mut self.works;
        match method {
            "workbench.list" if params == json!({}) => {
                let mut clips: Vec<_> = lib
                    .jobs
                    .values()
                    .map(|j| j.clip.lock().unwrap().clone())
                    .collect();
                clips.sort_by_key(|c| std::cmp::Reverse(c.created));
                let cursor = self.running.iter().find_map(|(id, r)| match &r.state {
                    State::Ready(s) if s.kind == Kind::Nomas => {
                        s.world.current(lib.busy(id), !r.options.generate_only)
                    }
                    _ => None,
                });
                Ok(json!({"items":clips,"world":cursor}))
            }
            "workbench.read" => {
                let ReadChunk { id, offset } = parse(params)?;
                let (mut file, _) = lib.open(home, &id)?;
                let size = file.metadata().map_err(err)?.len();
                if offset >= size {
                    return Err("无效的文件位置。".into());
                }
                file.seek(SeekFrom::Start(offset)).map_err(err)?;
                let mut data = vec![0; CHUNK.min(size - offset) as usize];
                file.read_exact(&mut data).map_err(err)?;
                Ok(json!({"size":size,"data":STANDARD.encode(data)}))
            }
            "workbench.cancel" => {
                let id = parse::<Id>(params)?.id;
                let job = lib.get(&id)?;
                let mut c = job.clip.lock().unwrap();
                if c.pending() {
                    job.cancel.store(true, Ordering::Release);
                    c.status = "cancelling".into();
                }
                Ok(json!(*c))
            }
            "workbench.remove" => {
                let id = parse::<Id>(params)?.id;
                let item = lib.get(&id)?.clip.lock().unwrap().clone();
                if item.pending() {
                    return Err("请先取消生成。".into());
                }
                if item.status == "completed" {
                    let dir = directory(home)?;
                    for ext in [item.group.ext(), "json"] {
                        let p = dir.join(format!("{id}.{ext}"));
                        if p.try_exists().map_err(err)? {
                            fs::remove_file(p).map_err(err)?
                        }
                    }
                }
                lib.jobs.remove(&id);
                Ok(json!({}))
            }
            "workbench.release" => {
                let Release { id, cursor } = parse(params)?;
                if lib.busy(&id) {
                    return Err("请先等待当前片段完成。".into());
                }
                let r = self.running.get(&id).ok_or("请先启动世界模型。")?;
                let State::Ready(s) = &r.state else {
                    return Err("模型未就绪。".into());
                };
                let (handle, _) = s.world.handle(&cursor)?;
                release(s.port, &s.key, &handle)?;
                s.world.clear();
                Ok(json!({}))
            }
            "workbench.move" | "workbench.generate" => {
                let (req, motion) = if method == "workbench.move" {
                    let a: Motion = parse(params)?;
                    if !matches!(
                        a.action.as_str(),
                        "stay"
                            | "forward"
                            | "backward"
                            | "left"
                            | "right"
                            | "look_left"
                            | "look_right"
                            | "look_up"
                            | "look_down"
                            | "follow_prompt"
                    ) {
                        return Err("无效的镜头动作。".into());
                    }
                    let r = self.running.get(&a.id).ok_or("请先启动世界模型。")?;
                    let State::Ready(s) = &r.state else {
                        return Err("请等待模型就绪。".into());
                    };
                    if s.kind != Kind::Nomas || r.options.generate_only {
                        return Err("该启动项未启用连续移动。".into());
                    }
                    let (handle, prev) = s.world.handle(&a.cursor)?;
                    (
                        Generate {
                            id: a.id,
                            prompt: prev.prompt,
                            width: prev.width,
                            height: prev.height,
                            steps: prev.steps,
                            seed: Some(prev.seed),
                            first: None,
                            last: None,
                            frames: None,
                            seconds: None,
                            fps: None,
                        },
                        Some((handle, a.action)),
                    )
                } else {
                    (parse::<Generate>(params)?, None)
                };
                let r = self.running.get(&req.id).ok_or("请先启动对应的模型。")?;
                let State::Ready(s) = &r.state else {
                    return Err("请等待模型就绪。".into());
                };
                let frames = req.validate(s.kind, r.options.generate_only)?;
                let group = match s.kind {
                    Kind::Nomas => Group::World,
                    Kind::H3Image | Kind::Qwen => Group::Image,
                    _ => Group::Video,
                };
                if group == Group::World {
                    if lib.busy(&req.id) {
                        return Err("正在生成当前场景，请稍后再试。".into());
                    }
                    if motion.is_none() && s.world.0.lock().unwrap().is_some() {
                        return Err("请先结束当前世界。".into());
                    }
                }
                if lib.jobs.len() >= MAX_JOBS {
                    return Err("作品记录已满，请先清理旧作品。".into());
                }
                if lib
                    .jobs
                    .values()
                    .filter(|j| j.clip.lock().unwrap().pending())
                    .count()
                    >= 4
                {
                    return Err("已有 4 个任务，请等待其中一个完成。".into());
                }
                let dir = directory(home)?;
                let seed = req
                    .seed
                    .unwrap_or_else(|| (Uuid::new_v4().as_u128() as u32) & 0x7fffffff);
                let body = if let Some((_, action)) = &motion {
                    body_json(json!({"action":action}))
                } else {
                    req.body(s.kind, seed)?
                };
                let id = Uuid::new_v4().to_string();
                let clip = Clip {
                    id: id.clone(),
                    entry: req.id,
                    model: s.kind.name().into(),
                    prompt: req.prompt.trim().into(),
                    width: req.width,
                    height: req.height,
                    group,
                    action: motion.as_ref().map(|(_, a)| a.clone()),
                    fps: req.fps,
                    seconds: req.seconds,
                    frames,
                    steps: req.steps,
                    seed,
                    first: req.first.is_some(),
                    last: req.last.is_some(),
                    created: SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_millis() as u64,
                    elapsed: 0,
                    status: "queued".into(),
                    stage: "queued".into(),
                    progress: 0,
                    current: 0,
                    total: 0,
                    error: None,
                };
                let job = Job::new(clip.clone());
                let client = Worker {
                    world: s.world.clone(),
                    handle: motion.as_ref().map(|(h, _)| h.clone()),
                    motion,
                    can_delete: matches!(
                        s.kind,
                        Kind::Pika | Kind::H3 | Kind::H3Image | Kind::Qwen
                    ),
                    port: s.port,
                    key: s.key.clone(),
                    clip: job.clip.clone(),
                    cancel: job.cancel.clone(),
                };
                lib.jobs.insert(id, job);
                thread::spawn(move || client.run(body, dir));
                Ok(json!(clip))
            }
            _ => Err("无效的工作台操作。".into()),
        }
    }
}

fn release(port: u16, key: &str, handle: &str) -> Result<()> {
    let res = engine::client(3)
        .delete(format!("http://127.0.0.1:{port}/v1/worlds/{handle}"))
        .header("Authorization", format!("Bearer {key}"))
        .config()
        .http_status_as_error(false)
        .build()
        .call()
        .map_err(err)?;
    if res.status().is_success() || res.status().as_u16() == 404 {
        Ok(())
    } else {
        Err("无法结束世界，请稍后再试。".into())
    }
}
struct Worker {
    world: World,
    handle: Option<String>,
    motion: Option<(String, String)>,
    can_delete: bool,
    port: u16,
    key: String,
    clip: Arc<Mutex<Clip>>,
    cancel: Arc<AtomicBool>,
}
impl Worker {
    fn request(&self, path: &str, body: Option<(String, Vec<u8>)>) -> Result<Value> {
        let url = format!("http://127.0.0.1:{}{path}", self.port);
        let auth = format!("Bearer {}", self.key);
        let http = engine::client(if body.is_some() { 45 } else { 8 });
        let mut response = if let Some((ty, bytes)) = body {
            http.post(url)
                .header("Authorization", auth)
                .header("Content-Type", ty)
                .config()
                .http_status_as_error(false)
                .build()
                .send(bytes.as_slice())
        } else {
            http.get(url)
                .header("Authorization", auth)
                .config()
                .http_status_as_error(false)
                .build()
                .call()
        }
        .map_err(|_| "连接媒体模型失败，请检查运行状态。")?;
        let mut bytes = Vec::new();
        response
            .body_mut()
            .as_reader()
            .take(65537)
            .read_to_end(&mut bytes)
            .map_err(err)?;
        let v: Value = serde_json::from_slice(&bytes).map_err(|_| "无法读取生成任务状态。")?;
        if !response.status().is_success() {
            if response.status().as_u16() == 429 {
                return Err("媒体模型的任务队列已满，请稍后重试。".into());
            }
            return Err(v["error"]["message"]
                .as_str()
                .or_else(|| v["error"].as_str())
                .unwrap_or("媒体模型拒绝此任务。")
                .into());
        }
        Ok(v)
    }
    fn run(mut self, body: Body, dir: PathBuf) {
        let start = Instant::now();
        let result = self.generate(body, &dir, start);
        if result.is_err() {
            if let Some(handle) = &self.handle {
                let _ = release(self.port, &self.key, handle);
                self.world.clear();
            }
        }
        let mut clip = self.clip.lock().unwrap();
        if let Err(e) = result {
            clip.elapsed = start.elapsed().as_millis() as u64;
            if self.cancel.load(Ordering::Acquire) {
                clip.status = "cancelled".into();
            } else {
                clip.status = "failed".into();
                clip.error = Some(e.chars().take(800).collect());
            }
        }
    }
    fn generate(&mut self, body: Body, dir: &Path, start: Instant) -> Result<()> {
        if self.cancel.load(Ordering::Acquire) {
            return Err("已取消".into());
        }
        // Never retry a submission. Only poll the exact ID returned by this service.

        let group = self.clip.lock().unwrap().group;
        let (route, field) = match (group, &self.motion) {
            (Group::World, Some((handle, _))) => (format!("/v1/worlds/{handle}/actions"), "id"),
            (Group::World, None) => ("/v1/worlds".into(), "current_job"),
            (Group::Video, _) => ("/v1/videos".into(), "id"),
            (Group::Image, _) => ("/v1/images/jobs".into(), "id"),
        };
        let first = self.request(&route, Some(body))?;
        if group == Group::World && self.motion.is_none() {
            let handle = first["id"]
                .as_str()
                .filter(|id| hex_id(id, "world_"))
                .ok_or("世界编号无效。")?;
            self.handle = Some(handle.to_owned());
        }
        let native = first[field]
            .as_str()
            .filter(|id| native_id(id, group))
            .ok_or("模型未返回有效任务编号。")?;
        let path = if group == Group::Image {
            format!("/v1/images/jobs/{native}")
        } else {
            format!("/v1/videos/{native}")
        };
        let mut sent = false;
        let mut failures = 0;
        let result = loop {
            if self.cancel.load(Ordering::Acquire) && !sent {
                // A model may already be muxing the result and reject cancellation.
                // Keep the stop guard until the native task is terminal.
                let _ = self.request(&format!("{path}/cancel"), Some(body_json(json!({}))));
                sent = true;
            }
            let v = match self.request(&path, None) {
                Ok(v) => {
                    failures = 0;
                    v
                }
                Err(_) if failures < 2 => {
                    failures += 1;
                    thread::sleep(Duration::from_millis(800));
                    continue;
                }
                Err(e) => return Err(e),
            };
            if v["id"] != native
                || self
                    .handle
                    .as_ref()
                    .is_some_and(|h| v["world_id"].as_str() != Some(h.as_str()))
            {
                return Err("生成任务编号不匹配。".into());
            }
            match v["status"].as_str() {
                Some("completed") => {
                    if self.cancel.load(Ordering::Acquire) {
                        break Err("已取消".into());
                    }
                    break self.save(dir, &path, start);
                }
                Some("cancelled") => {
                    self.cancel.store(true, Ordering::Release);
                    break Err("已取消".into());
                }
                Some("failed") => {
                    break Err(v["error"]["message"]
                        .as_str()
                        .or_else(|| v["error"].as_str())
                        .unwrap_or("生成失败。")
                        .into())
                }
                Some("queued" | "in_progress" | "cancelling") => {
                    let mut clip = self.clip.lock().unwrap();
                    if !self.cancel.load(Ordering::Acquire) {
                        clip.status = v["status"].as_str().unwrap().into()
                    }
                    clip.stage = v["stage"].as_str().unwrap_or_default().into();
                    clip.progress = v["progress"].as_u64().unwrap_or(0).min(99) as u32;
                    clip.current = v["current"].as_u64().unwrap_or(0) as u32;
                    clip.total = v["total"].as_u64().unwrap_or(0) as u32;
                    clip.elapsed = start.elapsed().as_millis() as u64;
                }
                _ => return Err("无法识别生成任务状态。".into()),
            }
            thread::sleep(Duration::from_millis(750));
        };
        // Keep the engine's temporary copy if persisting the completed clip failed.
        if self.can_delete && (result.is_ok() || sent) {
            let _ = engine::client(3)
                .delete(format!("http://127.0.0.1:{}{path}", self.port))
                .header("Authorization", format!("Bearer {}", self.key))
                .call();
        }
        result
    }
    fn save(&self, dir: &Path, path: &str, start: Instant) -> Result<()> {
        let (id, group) = {
            let mut clip = self.clip.lock().unwrap();
            clip.stage = "saving".into();
            clip.progress = 99;
            (clip.id.clone(), clip.group)
        };
        let mut response = engine::client(60)
            .get(format!("http://127.0.0.1:{}{path}/content", self.port))
            .header("Authorization", format!("Bearer {}", self.key))
            .call()
            .map_err(err)?;
        if response.status().as_u16() != 200 {
            return Err("读取作品失败。".into());
        }
        let mut reader = response.body_mut().as_reader();
        let mut header = [0; 12];
        reader.read_exact(&mut header).map_err(err)?;
        if group == Group::Image {
            if !header.starts_with(b"\x89PNG\r\n\x1a\n") {
                return Err("图片模型没有返回 PNG 文件。".into());
            }
        } else if &header[4..8] != b"ftyp" {
            return Err("模型没有返回 MP4 文件。".into());
        }
        let media = dir.join(format!("{id}.{}", group.ext()));
        let meta = dir.join(format!("{id}.json"));
        let tmp = dir.join(format!("{id}.part"));
        let mut f = File::create_new(&media).map_err(err)?;
        let save = || -> Result<()> {
            f.write_all(&header).map_err(err)?;
            let size = std::io::copy(&mut reader.take(MAX_BYTES + 1), &mut f).map_err(err)? + 12;
            if size <= 12 || size > MAX_BYTES {
                return Err("作品超过 128 MiB 或为空。".into());
            }
            f.sync_all().map_err(err)?;
            drop(f);
            let mut clip = self.clip.lock().unwrap();
            if self.cancel.load(Ordering::Acquire) {
                return Err("已取消".into());
            }
            let mut done = clip.clone();
            done.status = "completed".into();
            done.stage = "completed".into();
            done.progress = 100;
            done.elapsed = start.elapsed().as_millis() as u64;
            let mut sidecar = File::create_new(&tmp).map_err(err)?;
            serde_json::to_writer(&mut sidecar, &done).map_err(err)?;
            sidecar.sync_all().map_err(err)?;
            drop(sidecar);
            fs::rename(&tmp, &meta).map_err(err)?;
            if let Some(handle) = &self.handle {
                *self.world.0.lock().unwrap() = Some(Scene {
                    handle: handle.clone(),
                    clip: done.clone(),
                    updated: Instant::now(),
                });
            }
            *clip = done;
            Ok(())
        };
        if let Err(e) = save() {
            let _ = fs::remove_file(tmp);
            let _ = fs::remove_file(media);
            return Err(e);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn request() -> Generate {
        parse(json!({"id":"m","prompt":"a forest","width":832,"height":480,"steps":6,"frames":124}))
            .unwrap()
    }
    #[test]
    fn limits_match_h3_and_reject_other_routes() {
        let mut g = request();
        assert!(g.validate(Kind::Pika, false).is_ok());
        assert!(g.validate(Kind::Nomas, false).is_err());
        g.steps = 10;
        assert!(g.validate(Kind::Pika, false).is_err());
        assert!(g.validate(Kind::H3, false).is_ok());
        g.frames = Some(125);
        assert!(g.validate(Kind::H3, false).is_err());
        g.frames = Some(345);
        g.width = 4096;
        assert!(g.validate(Kind::H3, false).is_err());
        assert!(!native_id("video_9_1/../content", Group::Video));
        assert!(native_id("video_1_2", Group::Video));
        assert!(!valid_id("../config"));
    }
    #[test]
    fn completed_clips_survive_restart_and_only_the_selected_clip_is_removed() {
        let tmp = super::super::Scratch(std::env::temp_dir().join(Uuid::new_v4().to_string()));
        let dir = directory(&tmp.0).unwrap();
        let id = Uuid::new_v4().to_string();
        let clip = json!({
            "id":id,"entry":"example","model":"Pika-H3-Flex","prompt":"lake",
            "width":832,"height":480,"frames":124,"steps":6,"seed":13,"first":false,"last":false,
            "created":1,"elapsed":5,"status":"completed","stage":"completed","progress":100,
            "current":6,"total":6,"error":null
        });
        let media = dir.join(format!("{id}.mp4"));
        let meta = dir.join(format!("{id}.json"));
        fs::write(&media, b"0000ftypisomTEST").unwrap();
        fs::write(&meta, clip.to_string()).unwrap();
        let unrelated = dir.join("other.mp4");
        fs::write(&unrelated, b"untouched").unwrap();
        let mut manager = Manager::new(&tmp.0);
        let items = manager
            .workbench_call("workbench.list", json!({}), &tmp.0)
            .unwrap();
        let mut legacy = clip;
        legacy["group"] = json!("video");
        assert_eq!(items["items"], json!([legacy]));
        let read = |offset| json!({"id":id,"offset":offset});
        let last = manager
            .workbench_call("workbench.read", read(12), &tmp.0)
            .unwrap();
        assert_eq!(last["data"], STANDARD.encode("TEST"));
        assert_eq!(last["size"], 16);
        assert!(manager
            .workbench_call("workbench.read", read(16), &tmp.0)
            .is_err());
        assert!(manager
            .workbench_call("workbench.remove", json!({"id":"other"}), &tmp.0)
            .is_err());
        manager
            .workbench_call("workbench.remove", json!({"id":id}), &tmp.0)
            .unwrap();
        assert!(unrelated.is_file());
        assert!(!media.exists() && !meta.exists());
        assert!(Library::load(&tmp.0).jobs.is_empty());
    }

    #[test]
    fn frames_require_enabled_model_and_valid_payload() {
        let mut g = request();
        assert_eq!(g.body(Kind::Pika, 9).unwrap().0, "application/json");
        g.first = Some("invalid".into());
        assert!(g.validate(Kind::Pika, true).is_err());
        assert!(g.body(Kind::Pika, 9).is_err());
        g.first = Some(STANDARD.encode([255, 216, 255, 217]));
        g.last = g.first.clone();
        let (ty, body) = g.body(Kind::Pika, 7).unwrap();
        assert!(ty.starts_with("multipart/form-data"));
        let text = String::from_utf8_lossy(&body);
        assert!(text.contains("name=\"first_frame\"") && text.contains("name=\"last_frame\""));
    }

    #[test]
    fn workbench_uses_native_parameters_and_restricts_actions() {
        let mut g = request();
        g.frames = None;
        g.seconds = Some(1.6);
        g.fps = Some(12.5);
        assert_eq!(g.validate(Kind::Magi, false).unwrap(), 21);
        let read = |g: &Generate, k: Kind| {
            serde_json::from_slice::<Value>(&g.body(k, 42).unwrap().1).unwrap()
        };
        let req = read(&g, Kind::Magi);
        assert!(req.get("frames").is_none());
        assert_eq!(req["fps"], 12.5);
        assert_eq!(req["seconds"], 1.6);
        g.fps = Some(25.);
        assert_eq!(g.validate(Kind::Magi, false).unwrap(), 42);
        g.last = Some("x".into());
        assert!(g.validate(Kind::Magi, false).is_err());
        g.last = None;
        g.fps = None;
        g.seconds = None;
        assert_eq!(g.validate(Kind::H3Image, false).unwrap(), 0);
        assert_eq!(read(&g, Kind::H3Image)["min_generation_area"], 832 * 480);
        assert!(read(&g, Kind::Qwen).get("min_generation_area").is_none());
        assert_eq!(g.validate(Kind::Nomas, false).unwrap(), 20);
        assert_eq!(read(&g, Kind::Nomas)["steps"], 6);
        g.first = Some(STANDARD.encode(b"\x89PNG\r\n\x1a\n"));
        assert_eq!(g.validate(Kind::Nomas, false).unwrap(), 12);
        assert!(
            String::from_utf8_lossy(&g.body(Kind::Qwen, 1).unwrap().1).contains("name=\"image\"")
        );
        assert!(!native_id("video_1_2", Group::Image));
        assert!(!native_id("video_1_2", Group::World));
        assert!(native_id(
            "video_0123456789abcdef0123456789abcdef",
            Group::World
        ));
        assert!(!hex_id("world_0123456789abcdef0123456789abcde/", "world_"));
    }
}
