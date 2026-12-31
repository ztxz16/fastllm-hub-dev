//! Media processes are independent of the text engine and share its GPU inventory.
//! Clients select an inspected model ID, never a command, an endpoint or a token.
use super::{
    agents::Agents,
    engine, err, hidden, models, parse,
    planner::{Gpu, Reservation, Reservations},
    storage, ChildGuard, Id, Studio, Task,
};
use crate::catalog::Result;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{Read, Write},
    net::TcpListener,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread,
    time::{Duration, Instant},
};
use uuid::Uuid;

mod workbench;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
enum Kind {
    #[serde(rename = "qwen-image")]
    Qwen,
    #[serde(rename = "h3-image")]
    H3Image,
    #[serde(rename = "h3-video")]
    H3,
    #[serde(rename = "pika-flex")]
    Pika,
    #[serde(rename = "hy-nomas")]
    Nomas,
    #[serde(rename = "magi2")]
    Magi,
}
impl Kind {
    fn engine(self) -> &'static str {
        match self {
            Self::Qwen => "fastqwenimage",
            Self::H3Image => "fasth3image",
            Self::Nomas => "fastnomas",
            Self::Magi => "fastmagi2",
            _ => "fasth3",
        }
    }
    fn name(self) -> &'static str {
        match self {
            Self::Qwen => "Qwen-Image-2.1",
            Self::H3Image => "MiniMax-H3-Image",
            Self::H3 => "MiniMax-H3",
            Self::Pika => "Pika-H3-Flex",
            Self::Nomas => "HY-NOMAS",
            Self::Magi => "MAGI-2 NVFP4",
        }
    }
    fn group(self) -> &'static str {
        match self {
            Self::Qwen | Self::H3Image => "image",
            Self::Nomas => "world",
            _ => "video",
        }
    }
    fn tools(self) -> &'static [&'static str] {
        match self {
            Self::Nomas => &["world.create", "world.move"],
            Self::Qwen | Self::H3Image => &["image.generate", "image.edit"],
            _ => &["video.generate", "video.animate"],
        }
    }
    fn supports_budget(self) -> bool {
        matches!(self, Self::H3Image | Self::H3 | Self::Pika)
    }
    fn host_default(self) -> u32 {
        match self {
            Self::Magi => 272 * 1024,
            Self::Qwen => 4096,
            _ => 16384,
        }
    }
    fn target(self) -> u32 {
        if self == Self::Qwen {
            36 * 1024
        } else {
            60 * 1024
        }
    }
    fn minimum(self) -> u32 {
        if self == Self::Qwen {
            // Staged inference unloads the 16.4 GiB text encoder before DiT.
            // Keep headroom for its activations and the CUDA context.
            20 * 1024
        } else {
            16 * 1024
        }
    }
}

// A partly copied split checkpoint must not look ready just because one shard exists.
fn has_weights(folder: &Path) -> bool {
    let Ok(entries) = fs::read_dir(folder) else {
        return false;
    };
    let mut found = false;
    let mut sets = BTreeMap::<String, std::collections::BTreeSet<usize>>::new();
    for entry in entries.take(513).flatten() {
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        let Some(stem) = name.strip_suffix(".safetensors") else {
            continue;
        };
        if !entry
            .path()
            .metadata()
            .is_ok_and(|m| m.is_file() && m.len() > 0)
        {
            return false;
        }
        found = true;
        if let Some((first, total)) = stem.rsplit_once("-of-") {
            let Some((prefix, n)) = first.rsplit_once('-') else {
                continue;
            };
            let (Ok(n), Ok(total)) = (n.parse::<usize>(), total.parse::<usize>()) else {
                continue;
            };
            if n == 0 || n > total || total > 512 {
                return false;
            }
            sets.entry(format!("{prefix}-{total}"))
                .or_insert_with(|| (1..=total).collect())
                .remove(&n);
        }
    }
    found && sets.values().all(|s| s.is_empty())
}
fn identify(path: &Path) -> Option<Kind> {
    if path.join(".invalid").exists() || path.file_name()?.to_str()?.ends_with(".part") {
        return None;
    }
    if path
        .join("DiT/distilled/diffusion_pytorch_model_ema_0_995.safetensors")
        .is_file()
        && path
            .join("VAE/PixelUMM_FT/diffusion_pytorch_model.safetensors")
            .is_file()
        && path.join("text_encoder/tokenizer.json").is_file()
        && path
            .join("text_encoder/model.safetensors.index.json")
            .is_file()
        && has_weights(&path.join("text_encoder"))
    {
        return Some(Kind::Nomas);
    }
    if path.join("base/model-00001-of-00041.safetensors").is_file()
        && [
            "base/model.safetensors.index.json",
            "base/audio_latent_stats.safetensors",
            "text_encoder/model.safetensors.index.json",
            "text_encoder/tokenizer.json",
            "text_encoder/model.safetensors-00001-of-00011.safetensors",
            "vae/Wan2.2_VAE.pth",
            "turbo_vae/model.safetensors",
            "ear_vae/pretrained_weight/ear_vae_44k.pyt",
        ]
        .iter()
        .all(|name| {
            path.join(name)
                .metadata()
                .is_ok_and(|m| m.is_file() && m.len() > 0)
        })
        && has_weights(&path.join("base"))
        && has_weights(&path.join("text_encoder"))
    {
        return Some(Kind::Magi);
    }
    let pika = path.join("base_model").is_dir()
        && ["ref2va", "fl2va"].iter().all(|d| {
            let p = path.join(d);
            p.join("manifest.json").is_file() && p.join("adapter.safetensors").is_file()
        });
    let base = if pika {
        path.join("base_model")
    } else {
        path.to_owned()
    };
    let index = base.join("model_index.json");
    let meta = fs::metadata(&index).ok()?;
    if !meta.is_file() || meta.len() > 256 * 1024 {
        return None;
    }
    let meta: Value = serde_json::from_slice(&fs::read(index).ok()?).ok()?;
    let kind = match meta["_class_name"].as_str()? {
        "QwenImage21Pipeline" if !pika && base.join("processor/tokenizer.json").is_file() => {
            Kind::Qwen
        }
        "MiniMaxH3ImagePipeline"
            if !pika
                && base.join("tokenizer/tokenizer.json").is_file()
                && base.join("pdd_fused_heads.safetensors").is_file() =>
        {
            Kind::H3Image
        }
        "MiniMaxH3ModularPipeline"
            if base.join("tokenizer/tokenizer.json").is_file()
                && has_weights(&base.join("transformer_ref"))
                && has_weights(&base.join("audio_vae")) =>
        {
            if pika {
                Kind::Pika
            } else {
                Kind::H3
            }
        }
        _ => return None,
    };
    ["text_encoder", "transformer", "vae"]
        .iter()
        .all(|part| {
            let p = base.join(part);
            p.join("config.json").is_file() && has_weights(&p)
        })
        .then_some(kind)
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct Options {
    devices: Vec<u32>,
    gpu_mib: u32,
    host_mib: u32,
    // Only expose operations implemented by the selected service.
    generate_only: bool,
    parallel: Option<String>,
    vae_precision: Option<String>,
}
impl Options {
    fn tools(&self, kind: Kind) -> &'static [&'static str] {
        let all = kind.tools();
        if self.generate_only {
            &all[..1]
        } else {
            all
        }
    }
    fn validate(&self, kind: Kind) -> Result<()> {
        if self.parallel.as_deref().is_some_and(|v| {
            !matches!(v, "tp" | "sp") || !kind.supports_budget() || self.devices.len() != 2
        }) {
            return Err("指定 TP 或 SP 需要选择两张显卡和支持该并行方式的引擎。".into());
        }
        if self.vae_precision.as_deref().is_some_and(|v| {
            !kind.supports_budget()
                || !(matches!(v, "bf16" | "fp32") || (v == "fp16" && kind.group() == "video"))
        }) {
            return Err("该引擎不支持所选 VAE 精度。".into());
        }
        Ok(())
    }
}
#[derive(Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Entry {
    id: String,
    kind: Kind,
    #[serde(default)]
    title: String,
    path: PathBuf,
    options: Options,
}
impl Entry {
    fn source_id(kind: Kind, path: &Path) -> String {
        use sha2::{Digest, Sha256};
        format!(
            "media-{:x}",
            Sha256::digest(format!("{}|{}", kind.name(), path.display()))
        )
    }
    fn title(&self) -> &str {
        if !self.title.is_empty() {
            &self.title
        } else {
            self.kind.name()
        }
    }
    fn inspect(path: &Path) -> Option<Self> {
        let kind = identify(path)?;
        path.to_str()?;
        Some(Self {
            id: Self::source_id(kind, path),
            title: String::new(),
            kind,
            path: path.to_owned(),
            options: Options::default(),
        })
    }
    fn verify(&self) -> Result<()> {
        if storage::canonical(&self.path).is_ok_and(|p| p == self.path)
            && identify(&self.path) == Some(self.kind)
        {
            Ok(())
        } else {
            Err("媒体模型目录已更改或缺少必要权重，请重新选择。".into())
        }
    }
    fn summary(&self, enabled: bool) -> Value {
        let k = self.kind;
        json!({"id":self.id,"source_id":Self::source_id(k,&self.path),"title":self.title(),"name":k.name(),"engine":k.engine(),"group":k.group(),"file":self.path,
          "supported":enabled,"options":self.options,"target_mib":k.target(),
          "host_default_mib":k.host_default(),"capabilities":k.tools()})
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    id: String,
    options: Options,
    title: Option<String>,
    #[serde(default)]
    create: bool,
}
struct Plan {
    cards: Vec<Gpu>,
    gpu: u32,
    host: u32,
}
impl Plan {
    fn reservation(&self, pid: u32) -> Reservation {
        Reservation {
            pid,
            devices: self.cards.iter().map(|c| c.id).collect(),
            gpu_mib: self.gpu,
            host_mib: self.host,
        }
    }
    fn view(&self) -> Value {
        json!({"devices":self.cards.iter().map(|g|g.id).collect::<Vec<_>>(),"gpu_mib":self.gpu,"host_mib":self.host})
    }
}
// An idle profile can be saved while another service occupies the GPU.
// Launch always goes through choose() with a fresh, reservation-aware snapshot.
fn fits_hardware(kind: Kind, opts: &Options, cards: &[Gpu]) -> Result<bool> {
    let mut idle = cards.to_vec();
    idle.sort_by_key(|g| std::cmp::Reverse(g.budget_ceiling()));
    Ok(plan_with(
        kind,
        opts,
        &idle,
        super::planner::host_ceiling()?,
        Gpu::budget_ceiling,
    )
    .is_ok())
}
fn choose(kind: Kind, opts: &Options, cards: &[Gpu], system: u32) -> Result<Plan> {
    plan_with(kind, opts, cards, system, Gpu::available)
}
fn plan_with(
    kind: Kind,
    opts: &Options,
    cards: &[Gpu],
    system: u32,
    capacity: fn(&Gpu) -> u32,
) -> Result<Plan> {
    opts.validate(kind)?;
    if opts.devices.len() > 2 || opts.devices.len() == 2 && opts.devices[0] == opts.devices[1] {
        return Err("请选择一到两张不同的显卡。".into());
    }
    let chosen = if opts.devices.is_empty() {
        vec![cards
            .iter()
            .find(|g| kind != Kind::Magi || g.sm >= 80)
            .or_else(|| cards.first())
            .cloned()
            .ok_or("没有可用的显卡")?]
    } else {
        opts.devices
            .iter()
            .map(|id| {
                cards
                    .iter()
                    .find(|g| g.id == *id)
                    .cloned()
                    .ok_or_else(|| format!("GPU {id} 当前不可用，请重新选卡。"))
            })
            .collect::<Result<Vec<_>>>()?
    };
    if kind == Kind::Magi && chosen.iter().any(|g| g.sm < 80) {
        return Err("MAGI-2 需要 SM80 或更新的 NVIDIA 显卡。".into());
    }
    let available = chosen.iter().map(capacity).min().unwrap_or(0);
    let gpu = if opts.gpu_mib == 0 {
        if kind == Kind::Magi {
            available
        } else {
            kind.target().min(available)
        }
    } else {
        opts.gpu_mib
    };
    let host = if opts.host_mib == 0 {
        if kind == Kind::Magi {
            kind.host_default().min(system.saturating_sub(16 * 1024))
        } else {
            kind.host_default().min(system)
        }
    } else {
        opts.host_mib
    };
    if opts.gpu_mib != 0 && gpu < kind.minimum() {
        return Err(format!(
            "{} 每卡规划至少 {} GiB，请调高显存预算或使用自动。",
            kind.name(),
            kind.minimum() / 1024
        ));
    }
    if gpu < kind.minimum() || gpu > available {
        return Err(format!(
            "{} 每卡规划至少 {} GiB，所选显卡每卡可用 {:.1} GiB。请更换显卡或调整预算。",
            kind.name(),
            kind.minimum() / 1024,
            available as f64 / 1024.
        ));
    }
    // These servers choose residency from free memory and have no budget flag.
    if (kind == Kind::Magi && gpu < available)
        || (!kind.supports_budget() && gpu < kind.target().min(available))
    {
        return Err(format!(
            "{} 会按空闲显存选择常驻权重，无法强制使用更低预算。请使用自动预留。",
            kind.name()
        ));
    }
    if host < 2048 || host > system || host > 1048576 {
        return Err(format!(
            "系统内存预算至少 2 GiB，当前可用 {:.1} GiB。",
            system as f64 / 1024.
        ));
    }
    Ok(Plan {
        cards: chosen,
        gpu,
        host,
    })
}

struct Service {
    child: ChildGuard,
    port: u16,
    key: String,
    kind: Kind,
    world: workbench::World,
    _scratch: Scratch,
}
impl Service {
    fn probe(&self) -> Result<bool> {
        let http = engine::client(2);
        let get = |path: &str| -> Result<Value> {
            let mut response = http
                .get(format!("http://127.0.0.1:{}{}", self.port, path))
                .header("Authorization", format!("Bearer {}", self.key))
                .call()
                .map_err(err)?;
            if response.status() != 200 {
                return Err("HTTP 状态异常".into());
            }
            let mut buf = Vec::new();
            response
                .body_mut()
                .as_reader()
                .take(65537)
                .read_to_end(&mut buf)
                .map_err(err)?;
            if buf.len() > 65536 {
                return Err("媒体响应过大".into());
            }
            serde_json::from_slice(&buf).map_err(err)
        };
        let Ok(health) = get("/health") else {
            return Ok(false);
        };
        if health["status"] != "ready" && !(self.kind == Kind::Magi && health["status"] == "ok") {
            if health["status"] == "error" || health["error"].is_string() {
                return Err("媒体服务初始化失败，请检查权重和显存。".into());
            }
            return Ok(false);
        }
        let manifest = get("/v1/plugin").map_err(|_| "无法读取媒体工具清单，请更新引擎。")?;
        if manifest["schema"] != 1
            || manifest["engine"] != self.kind.engine()
            || !manifest["capabilities"].as_array().is_some_and(|ops| {
                self.kind
                    .tools()
                    .iter()
                    .all(|op| ops.iter().any(|v| v == *op))
            })
        {
            return Err("引擎返回的工具清单与模型不匹配。".into());
        }
        Ok(true)
    }
}
struct Scratch(PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn launch(home: &Path, program: PathBuf, e: &Entry, plan: &Plan) -> Result<Task<Service, ()>> {
    let base = home.join("media-runs");
    fs::create_dir_all(&base).map_err(err)?;
    let dir = base.join(Uuid::new_v4().to_string());
    let builder = &mut fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(&dir).map_err(err)?;
    let scratch = Scratch(dir);
    let key = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
    let token = scratch.0.join("access.key");
    fs::write(&token, &key).map_err(err)?;
    let log = File::create(home.join(format!("{}-{}.log", e.kind.engine(), std::process::id())))
        .map_err(err)?;
    let listener = TcpListener::bind(("127.0.0.1", 0)).map_err(err)?;
    let port = listener.local_addr().map_err(err)?.port();
    let mut cmd = models::engine_command(&program)?;
    hidden(&mut cmd);
    let visible = plan
        .cards
        .iter()
        .map(|g| g.uuid.as_str())
        .collect::<Vec<_>>()
        .join(",");
    cmd.env("CUDA_VISIBLE_DEVICES", visible)
        .args(["--host", "127.0.0.1", "--port", &port.to_string()])
        .arg("--model")
        .arg(&e.path)
        .arg("--api-key-file")
        .arg(&token)
        .stdin(Stdio::null())
        .stdout(log.try_clone().map_err(err)?)
        .stderr(log);
    if e.kind == Kind::Magi {
        cmd.arg("--output-dir").arg(&scratch.0).args([
            "--device",
            "0",
            "--expert-gpus",
            &plan.cards.len().to_string(),
            "--cpu-heads",
            "auto",
        ]);
        if e.options.host_mib != 0 {
            // The engine limits the expert cache, not process RSS.
            cmd.args([
                "--ssd-cache",
                &(plan.host.saturating_sub(2048) / 1024).to_string(),
            ]);
        }
    } else {
        cmd.args(["--devices", if plan.cards.len() == 2 { "0,1" } else { "0" }]);
        if e.kind != Kind::Nomas {
            cmd.arg("--output").arg(&scratch.0);
        }
    }
    if e.kind.supports_budget() {
        cmd.args([
            "--gpu-memory-limit",
            &(plan.gpu as f64 / 1024.).to_string(),
            "--host-memory-limit",
            &(plan.host as f64 / 1024.).to_string(),
        ]);
    }
    if let Some(mode) = &e.options.parallel {
        cmd.args(["--parallel-mode", mode]);
    }
    if let Some(precision) = &e.options.vae_precision {
        cmd.args(["--vae-precision", precision]);
    }
    drop(listener);
    let child = ChildGuard::launch(&mut cmd).map_err(|e| format!("媒体引擎无法启动。{e}"))?;
    let mut service = Service {
        child,
        port,
        key,
        kind: e.kind,
        world: Default::default(),
        _scratch: scratch,
    };
    let cancel = Arc::new(AtomicBool::new(false));
    let check = cancel.clone();
    let started = Instant::now();
    let handle = thread::spawn(move || {
        while !check.load(Ordering::Relaxed) {
            if let Some(code) = service.child.0.try_wait().map_err(err)? {
                return Err(format!(
                    "{} 启动失败 ({code})，请检查权重、引擎依赖和显存。",
                    service.kind.name()
                ));
            }
            if service.probe()? {
                return Ok(service);
            }
            if started.elapsed() > Duration::from_secs(240) {
                return Err("媒体服务就绪超时，请检查引擎日志。".into());
            }
            thread::sleep(Duration::from_millis(240));
        }
        Err("已取消启动".into())
    });
    Ok(Task {
        id: e.id.clone(),
        #[cfg(feature = "release-tools")]
        program: Some(program),
        handle,
        cancel,
        started,
        progress: (),
    })
}

enum State {
    Loading(Task<Service, ()>),
    Ready(Service),
}
struct Instance {
    options: Options,
    plan: Plan,
    group: &'static str,
    state: State,
}
#[derive(Default)]
pub(super) struct Manager {
    works: workbench::Library,
    saved: Vec<Entry>,
    candidates: Vec<Entry>,
    running: BTreeMap<String, Instance>,
    errors: BTreeMap<String, String>,
    available: Vec<&'static str>,
    error: Option<String>,
}
fn read(home: &Path) -> Result<Vec<Entry>> {
    let path = home.join("media-v1.json");
    if !path.try_exists().map_err(err)? {
        return Ok(vec![]);
    }
    if !path.is_file() || path.is_symlink() || path.metadata().map_err(err)?.len() > 1048576 {
        return Err("媒体模型配置异常".into());
    }
    serde_json::from_slice(&fs::read(path).map_err(err)?).map_err(err)
}
impl Manager {
    pub fn new(home: &Path) -> Self {
        let mut m = Self::default();
        m.works = workbench::Library::load(home);
        match read(home) {
            Ok(items) => m.saved = items,
            Err(e) => m.error = Some(e),
        }
        m.refresh(home);
        m
    }
    pub fn refresh(&mut self, home: &Path) {
        self.available = models::MEDIA_ENGINES
            .into_iter()
            .filter(|k| models::program(home, k).is_some())
            .collect();
    }
    pub fn active(&self) -> bool {
        !self.running.is_empty()
    }
    pub fn clear_candidates(&mut self) {
        self.candidates.clear();
    }
    pub fn uses_root(&self, path: &Path) -> bool {
        self.saved.iter().any(|e| e.path.starts_with(path))
    }
    pub fn uses_model(&self, path: &Path) -> bool {
        self.saved
            .iter()
            .any(|e| e.path == path && self.running.contains_key(&e.id))
    }
    pub fn reservations(&self) -> Reservations {
        self.reservations_except(None)
    }
    fn reservations_except(&self, exclude: Option<&str>) -> Reservations {
        Reservations(
            self.running
                .iter()
                .filter_map(|(id, r)| (Some(id.as_str()) != exclude).then_some(r))
                .map(|r| {
                    r.plan.reservation(match &r.state {
                        State::Ready(s) => s.child.0.id(),
                        _ => 0,
                    })
                })
                .collect(),
        )
    }
    pub(super) fn parse_args(&self, id: &str, text: &str) -> Result<Value> {
        let entry = self.entry(id)?;
        let options = super::launch::parse_args(id, text, true)?;
        parse::<Options>(options.clone())?.validate(entry.kind)?;
        Ok(options)
    }
    fn entry(&self, id: &str) -> Result<&Entry> {
        self.saved
            .iter()
            .chain(&self.candidates)
            .find(|e| e.id == id)
            .ok_or("请重新选择媒体模型。".into())
    }
    fn store(&mut self, home: &Path, id: &str, item: Option<Entry>) -> Result<()> {
        if item.is_none() && self.running.contains_key(id) {
            return Err("请先停止此媒体模型。".into());
        }
        fs::create_dir_all(home).map_err(err)?;
        let lock = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(home.join("media-v1.lock"))
            .map_err(err)?;
        lock.try_lock()
            .map_err(|_| "媒体设置正在更新，请稍后重试。")?;
        let current = read(home)?;
        if current != self.saved {
            self.saved = current;
            return Err("配置已更新，请刷新后重试。".into());
        }
        let mut entries = self.saved.clone();
        if let Some(ref item) = item {
            super::presets::check_name(item.title())?;
            if entries
                .iter()
                .any(|e| e.id != id && e.path == item.path && e.title() == item.title())
            {
                return Err("该模型已有同名启动项，请更换名称。".into());
            }
        }
        let index = entries.iter().position(|e| e.id == id);
        match (index, item) {
            (Some(i), Some(e)) => entries[i] = e,
            (Some(i), None) => {
                entries.remove(i);
            }
            (None, Some(e)) if entries.len() < 64 => entries.push(e),
            _ => return Err("请检查模型是否存在，最多保存 64 个媒体启动项。".into()),
        }
        let temp = home.join(format!(".media-{}", Uuid::new_v4()));
        let write = || -> Result<()> {
            let mut f = File::create_new(&temp).map_err(err)?;
            f.write_all(&serde_json::to_vec(&entries).map_err(err)?)
                .map_err(err)?;
            f.sync_all().map_err(err)?;
            drop(f);
            fs::rename(&temp, home.join("media-v1.json")).map_err(err)
        };
        if let Err(e) = write() {
            let _ = fs::remove_file(&temp);
            return Err(e);
        }
        self.saved = entries;
        self.errors.remove(id);
        Ok(())
    }
    fn summary(&self, e: &Entry) -> Value {
        let mut v = e.summary(self.available.contains(&e.kind.engine()));
        v["status"] = json!("idle");
        if let Some(r) = self.running.get(&e.id) {
            v["plan"] = r.plan.view();
            v["capabilities"] = json!(r.options.tools(e.kind));
            v["pending_changes"] = json!(r.options != e.options);
            v["status"] = json!(match &r.state {
                State::Ready(_) => "ready",
                State::Loading(t) if t.cancelled() => "stopping",
                State::Loading(_) => "loading",
            });
        }
        v["error"] = json!(self.errors.get(&e.id));
        v
    }
    pub fn view(&self, agents: &Agents) -> Value {
        json!({"models":self.saved.iter().map(|e|self.summary(e)).collect::<Vec<_>>(),
            "error":self.error,"agent":agents.media_link(),"engines":self.available})
    }
    fn poll(&mut self, _home: &Path) -> bool {
        let mut changed = false;
        for id in self.running.keys().cloned().collect::<Vec<_>>() {
            let r = self.running.get_mut(&id).unwrap();
            let alive = match &mut r.state {
                State::Loading(t) => !t.handle.is_finished(),
                State::Ready(s) => matches!(s.child.0.try_wait(), Ok(None)),
            };
            if alive {
                continue;
            }
            changed = true;
            let Instance {
                plan,
                state,
                group,
                options,
            } = self.running.remove(&id).unwrap();
            match state {
                State::Ready(_) => {
                    self.errors
                        .insert(id, "服务意外退出，请检查引擎日志。".into());
                }
                State::Loading(t) => {
                    let cancelled = t.cancelled();
                    #[cfg(feature = "release-tools")]
                    let program = t.program.clone();
                    let result = t.finish();
                    #[cfg(feature = "release-tools")]
                    let result = if let Some(path) = program.as_deref().filter(|_| !cancelled) {
                        let name = path.file_stem().and_then(|v| v.to_str()).unwrap_or("");
                        match super::updates::health(_home, name, path, result.is_ok()) {
                            Ok(true) => {
                                result.map_err(|e| format!("{e} · 已恢复上一版本，请重新启动"))
                            }
                            Err(e) => result.map_err(|why| format!("{why} · 回滚检查失败 {e}")),
                            _ => result,
                        }
                    } else {
                        result
                    };
                    if !cancelled {
                        match result {
                            Ok(s) => {
                                self.running.insert(
                                    id,
                                    Instance {
                                        plan,
                                        group,
                                        options,
                                        state: State::Ready(s),
                                    },
                                );
                            }
                            Err(e) => {
                                self.errors.insert(id, e);
                            }
                        }
                    }
                }
            }
        }
        changed
    }
}
impl Drop for Manager {
    fn drop(&mut self) {
        for (_, r) in std::mem::take(&mut self.running) {
            if let State::Loading(t) = r.state {
                t.stop();
                let _ = t.finish();
            }
        }
    }
}
impl Studio {
    pub(super) fn tick_media(&mut self) {
        if self.media.poll(&self.home) {
            self.media_changed()
        }
        self.agents.settle_media();
    }
    fn media_changed(&mut self) {
        self.planner.invalidate();
        self.preflight = Default::default();
        self.advisor = Default::default();
        self.agents.publish_media(
            self.media
                .running
                .values()
                .filter_map(|r| match &r.state {
                    State::Ready(s) => Some((
                        s.kind.engine(),
                        r.options.tools(s.kind),
                        s.port,
                        s.key.as_str(),
                    )),
                    _ => None,
                })
                .collect(),
        );
    }
    fn media_sources(&mut self) -> Value {
        let mut found = Vec::new();
        for path in self
            .storage
            .media_roots()
            .map(PathBuf::as_path)
            .chain(std::iter::once(self.dir.as_path()))
        {
            let Ok(root) = storage::canonical(path) else {
                continue;
            };
            if root != path {
                continue;
            }
            if let Some(e) = Entry::inspect(&root) {
                found.push(e);
                continue;
            }
            if let Ok(dirs) = fs::read_dir(&root) {
                for d in dirs.take(512).flatten() {
                    if !d.file_type().is_ok_and(|t| t.is_dir())
                        || d.file_name().to_string_lossy().starts_with('.')
                    {
                        continue;
                    }
                    if let Some(e) = Entry::inspect(&d.path()) {
                        found.push(e)
                    }
                }
            }
        }
        found.sort_by(|a, b| a.path.cmp(&b.path));
        found.dedup_by(|a, b| a.id == b.id);
        found.retain(|e| !self.media.saved.iter().any(|s| s.path == e.path));
        self.media.candidates = found;
        self.media.refresh(&self.home);
        json!({"sources":self.media.candidates.iter().map(|e|self.media.summary(e)).collect::<Vec<_>>()})
    }
    /// Called with a native selection or a path resolved inside an authorized location.
    pub fn inspect_media(&mut self, path: &Path) -> Result<Value> {
        if !path.is_absolute() {
            return Err("请选择模型目录的绝对路径。".into());
        }
        let path = storage::canonical(path)?;
        let entry =
            Entry::inspect(&path).ok_or("未识别到图片、视频或世界模型，请选择完整的模型目录。")?;
        if let Some(existing) = self.media.saved.iter().find(|e| e.path == entry.path) {
            return Ok(self.media.summary(existing));
        }
        let item = self.media.summary(&entry);
        self.media.candidates.retain(|e| e.id != entry.id);
        self.media.candidates.insert(0, entry);
        self.media.candidates.truncate(512);
        Ok(item)
    }
    fn media_budget(&self, replacing: Option<&str>) -> Result<(Vec<Gpu>, u32)> {
        let mut reserved = self.media.reservations_except(replacing);
        let reclaim = replacing
            .and_then(|id| self.media.running.get(id))
            .and_then(|r| match &r.state {
                State::Ready(s) => Some(s.child.0.id()),
                _ => None,
            });
        // Hold the peak from the accepted text plan, not its user-specified ceiling.
        if let Some(p) = self
            .engine
            .as_ref()
            .and_then(|engine| engine.launch.plan.as_ref())
        {
            let estimate = &p.plan["estimate_mib"];
            reserved.0.push(Reservation {
                pid: self.pid().unwrap_or_default(),
                devices: p
                    .devices
                    .split(',')
                    .filter_map(|v| v.parse().ok())
                    .collect(),
                gpu_mib: estimate["peak"].as_u64().unwrap_or_default() as u32,
                host_mib: estimate["host"].as_u64().unwrap_or_default() as u32,
            });
        }
        reserved.resources(reclaim)
    }
    pub(super) fn media_call(&mut self, method: &str, params: Value) -> Result<Value> {
        match method {
            "media.sources" if params == json!({}) => return Ok(self.media_sources()),
            "media.remove" => {
                let id = parse::<Id>(params)?.id;
                self.media.store(&self.home, &id, None)?;
            }
            "media.stop" => {
                let id = parse::<Id>(params)?.id;
                if self.media.works.busy(&id) {
                    return Err("请先在工作台取消当前任务，或等待生成完成。".into());
                }
                let r = self.media.running.get(&id).ok_or("服务已停止")?;
                if let State::Loading(t) = &r.state {
                    t.stop()
                } else {
                    if self.agents.studio_busy() {
                        return Err("FastAgent 正在执行任务，请先完成或中断任务。".into());
                    }
                    self.media.running.remove(&id);
                    self.media_changed();
                }
            }
            "media.plan" | "media.save" | "media.start" => {
                let start = method == "media.start";
                let e = if start {
                    let id = parse::<Id>(params)?.id;
                    self.media
                        .saved
                        .iter()
                        .find(|e| e.id == id)
                        .ok_or("请先添加媒体模型")?
                        .clone()
                } else {
                    let req: Request = parse(params)?;
                    let mut e = self.media.entry(&req.id)?.clone();
                    e.options = req.options;
                    if let Some(title) = req.title {
                        super::presets::check_name(&title)?;
                        e.title = title;
                    }
                    if req.create {
                        e.id = format!("launch-{}", Uuid::new_v4().simple());
                    }
                    e
                };
                e.verify()?;
                if start && self.media.running.contains_key(&e.id) {
                    return Err("此模型正在运行，请先停止。".into());
                }
                if start && (self.loading.is_some() || self.agents.studio_busy()) {
                    return Err("请等待文本模型启动或 FastAgent 任务完成。".into());
                }
                if self.models.iter().any(|m| {
                    m.category() != "text"
                        && m.path(&self.dir) == e.path
                        && (self.downloads.pending(&m.id)
                            || self.failed_checks.contains_key(&m.id)
                            || (m.managed(&self.dir) && !m.installed(&e.path)))
                }) {
                    return Err("模型文件不完整或正在校验，请先完成下载或修复。".into());
                }
                let (mut cards, system) = self.media_budget((!start).then_some(e.id.as_str()))?;
                let kind = e.kind.engine();
                let installed = models::program(&self.home, kind);
                if let Some(root) = installed.as_deref().and_then(models::variant_root) {
                    cards.retain(|g| models::variant(&root, kind, g.sm).is_some());
                    if cards.is_empty() {
                        return Err(format!(
                            "绿色包没有适用于可见显卡的 {} 引擎。",
                            e.kind.name()
                        ));
                    }
                }
                let plan = choose(e.kind, &e.options, &cards, system);
                let can_save =
                    plan.is_ok() || (!start && fits_hardware(e.kind, &e.options, &cards)?);
                if method == "media.plan" {
                    let gpus = cards
                        .iter()
                        .map(|g| json!({"id":g.id,"name":g.name,"available":g.available()}))
                        .collect::<Vec<_>>();
                    return Ok(
                        json!({"gpus":gpus,"system":system,"can_save":can_save,"plan":plan.as_ref().ok().map(Plan::view),"error":plan.err()}),
                    );
                }
                if start {
                    let plan = plan?;
                    let group = e.kind.group();
                    if self.media.running.values().any(|r| r.group == group) {
                        return Err("已有同类服务，请先停止当前同类模型再切换。".into());
                    }
                    let program = installed
                        .ok_or_else(|| format!("请先安装 {} 对应的引擎。", e.kind.name()))?;
                    let program = super::planner::choose_program(
                        &program,
                        kind,
                        &plan.cards,
                        &e.options.devices,
                        false,
                        plan.cards.len() > 1,
                    )?;
                    let task = launch(&self.home, program, &e, &plan)?;
                    self.media.errors.remove(&e.id);
                    self.media.running.insert(
                        e.id,
                        Instance {
                            plan,
                            group,
                            options: e.options,
                            state: State::Loading(task),
                        },
                    );
                    self.planner.invalidate();
                    self.preflight = Default::default();
                    self.advisor = Default::default();
                } else {
                    if !can_save {
                        plan?;
                    }
                    let id = e.id.clone();
                    self.media.store(&self.home, &id, Some(e))?;
                }
            }
            _ => return Err("无效的媒体操作".into()),
        }
        Ok(self.state())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn media_paths_and_routes_are_not_rpc_options() {
        for key in ["path", "program", "endpoint", "token", "api_key"] {
            assert!(parse::<Request>(json!({"id":"a","options":{(key):"x"}})).is_err());
            assert!(parse::<Request>(json!({"id":"a","options":{},(key):"x"})).is_err());
        }
        let catalog: Vec<Value> = serde_json::from_str(include_str!("plugins.json")).unwrap();
        for kind in [
            Kind::Qwen,
            Kind::H3Image,
            Kind::H3,
            Kind::Pika,
            Kind::Nomas,
            Kind::Magi,
        ] {
            let plugin = catalog
                .iter()
                .find(|m| m["engine"] == kind.engine())
                .unwrap();
            assert_eq!(plugin["capabilities"], json!(kind.tools()));
        }
    }

    #[test]
    fn magi_requires_both_shard_sets_and_audio_vae() {
        let root = std::env::temp_dir().join(Uuid::new_v4().to_string());
        let _scratch = Scratch(root.clone());
        for name in [
            "base/model.safetensors.index.json",
            "base/audio_latent_stats.safetensors",
            "text_encoder/model.safetensors.index.json",
            "text_encoder/tokenizer.json",
            "turbo_vae/model.safetensors",
            "vae/Wan2.2_VAE.pth",
            "ear_vae/pretrained_weight/ear_vae_44k.pyt",
        ] {
            let file = root.join(name);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, "data").unwrap();
        }
        for i in 1..=41 {
            fs::write(
                root.join(format!("base/model-{i:05}-of-00041.safetensors")),
                "data",
            )
            .unwrap();
        }
        for i in 1..=11 {
            assert_eq!(identify(&root), None);
            fs::write(
                root.join(format!(
                    "text_encoder/model.safetensors-{i:05}-of-00011.safetensors"
                )),
                "data",
            )
            .unwrap();
        }
        assert_eq!(identify(&root), Some(Kind::Magi));
        fs::remove_file(root.join("base/model-00013-of-00041.safetensors")).unwrap();
        assert_eq!(identify(&root), None);
    }
    #[test]
    fn nomas_requires_world_checkpoint_and_complete_text_encoder() {
        let root = std::env::temp_dir().join(Uuid::new_v4().to_string());
        let _scratch = Scratch(root.clone());
        for name in [
            "DiT/distilled/diffusion_pytorch_model_ema_0_995.safetensors",
            "VAE/PixelUMM_FT/diffusion_pytorch_model.safetensors",
            "text_encoder/tokenizer.json",
            "text_encoder/model.safetensors.index.json",
            "text_encoder/model-00001-of-00002.safetensors",
        ] {
            let p = root.join(name);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, "data").unwrap();
        }
        assert_eq!(identify(&root), None);
        fs::write(
            root.join("text_encoder/model-00002-of-00002.safetensors"),
            "data",
        )
        .unwrap();
        assert_eq!(identify(&root), Some(Kind::Nomas));
    }
    #[test]
    fn media_launch_options_are_checked_by_engine() {
        let old: Options =
            serde_json::from_value(json!({"devices":[0],"gpu_mib":0,"host_mib":0})).unwrap();
        assert_eq!(old.tools(Kind::Qwen), Kind::Qwen.tools());
        let mut opts = Options {
            parallel: Some("tp".into()),
            ..old
        };
        assert!(opts.validate(Kind::Pika).is_err());
        opts.devices.push(1);
        assert!(opts.validate(Kind::Qwen).is_err());
        assert!(opts.validate(Kind::Nomas).is_err());
        assert!(opts.validate(Kind::H3Image).is_ok());
        opts.vae_precision = Some("fp16".into());
        assert!(opts.validate(Kind::H3Image).is_err());
        assert!(opts.validate(Kind::Pika).is_ok());
    }

    #[test]
    fn launch_checks_visible_cards_smallest_budget_and_host() {
        let cards = super::super::planner::gpus(
            "3, GPU-aaa, A, 74000, 70000, 12.0\n1, GPU-bbb, B, 48000, 25400, 8.9",
            "",
            None,
            None,
        )
        .unwrap();
        let mut opts = Options::default();
        let plan = choose(Kind::Qwen, &opts, &cards, 24000).unwrap();
        assert_eq!(plan.cards[0].id, 3);
        for ids in [vec![0], vec![1, 1], vec![3, 1, 2]] {
            opts.devices = ids;
            assert!(choose(Kind::H3, &opts, &cards, 24000).is_err());
        }
        opts.devices = vec![3, 1];
        let staged = choose(Kind::Qwen, &opts, &cards, 24000).unwrap();
        assert_eq!(staged.gpu, 25400 - 1024);
        opts.gpu_mib = 36864;
        assert!(choose(Kind::Qwen, &opts, &cards, 24000).is_err());
        assert!(fits_hardware(Kind::Qwen, &opts, &cards).unwrap());
        opts.gpu_mib = 8192;
        assert!(!fits_hardware(Kind::Qwen, &opts, &cards).unwrap());
        opts.gpu_mib = 0;
        assert_eq!(
            choose(Kind::H3, &opts, &cards, 24000).unwrap().gpu,
            25400 - 1024
        );
        opts.host_mib = 32000;
        assert!(choose(Kind::H3, &opts, &cards, 24000).is_err());
    }

    #[test]
    fn remove_keeps_weights_and_incomplete_shards_block_start() {
        let root = std::env::temp_dir().join(Uuid::new_v4().to_string());
        fs::create_dir(&root).unwrap();
        let _scratch = Scratch(root.clone());
        let folder = root.join("folder");
        for dir in ["transformer", "text_encoder", "vae"] {
            let path = folder.join(dir);
            fs::create_dir_all(&path).unwrap();
            fs::write(path.join("config.json"), "{}").unwrap();
            fs::write(path.join("model-00001-of-00001.safetensors"), "weight").unwrap();
        }
        let folder = storage::canonical(&folder).unwrap();
        fs::write(
            folder.join("model_index.json"),
            r#"{"_class_name":"QwenImage21Pipeline"}"#,
        )
        .unwrap();
        assert!(Entry::inspect(&folder).is_none());
        fs::create_dir(folder.join("processor")).unwrap();
        fs::write(folder.join("processor/tokenizer.json"), "{}").unwrap();
        let e = Entry::inspect(&folder).unwrap();
        assert_eq!(e.title(), e.kind.name());
        let mut manager = Manager::default();
        manager.store(&root, &e.id, Some(e.clone())).unwrap();
        let mut copy = e.clone();
        copy.id = format!("launch-{}", Uuid::new_v4().simple());
        assert!(manager.store(&root, &copy.id, Some(copy.clone())).is_err());
        copy.title = "备用画图".into();
        copy.options.generate_only = true;
        assert_eq!(copy.options.tools(copy.kind), &["image.generate"]);
        manager.store(&root, &copy.id, Some(copy.clone())).unwrap();
        let items = read(&root).unwrap();
        assert_eq!(items.len(), 2);
        assert_ne!(items[0].options, items[1].options);
        assert_eq!(items[0].path, items[1].path);
        items[1].verify().unwrap();
        manager.store(&root, &copy.id, None).unwrap();
        assert_eq!(read(&root).unwrap()[0].id, e.id);
        fs::write(
            folder.join("transformer/part-00001-of-00002.safetensors"),
            "data",
        )
        .unwrap();
        assert!(e.verify().is_err());
        fs::write(
            folder.join("transformer/part-00002-of-00002.safetensors"),
            "data",
        )
        .unwrap();
        manager.store(&root, &e.id, None).unwrap();
        assert!(read(&root).unwrap().is_empty());
        e.verify().unwrap();
    }
}
