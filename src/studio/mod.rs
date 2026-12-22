//! Real model operations share the same contract in the desktop and web clients.
//! The legacy planner and tool exercises remain isolated and never receive launch data.
mod engine;
mod metrics;
mod models;
use crate::{
    catalog::{token, Result},
    control::{Request, Service},
    PROTOCOL,
};
use engine::{Engine, Generate, Generation, Launch};
use metrics::History;
use models::Model;
use serde::{de::DeserializeOwned, Deserialize};
use serde_json::{json, Value};
use std::{
    env, fs,
    path::PathBuf,
    process::{Child, Command},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    thread::{self, JoinHandle},
    time::Instant,
};

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}
fn parse<T: DeserializeOwned>(p: Value) -> Result<T> {
    serde_json::from_value(p).map_err(err)
}
fn hidden(_cmd: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        _cmd.creation_flags(0x08000000);
    }
}
struct ChildGuard(Child, #[cfg(windows)] std::os::windows::io::OwnedHandle);
impl ChildGuard {
    fn launch(cmd: &mut Command) -> Result<Self> {
        #[cfg(windows)]
        {
            use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
            use windows_sys::Win32::System::JobObjects::*;
            // The last handle is owned exclusively by FastLLM Hub. Closing the app also
            // terminates the engine and its workers on Windows.
            unsafe {
                let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
                if job.is_null() {
                    return Err(err(std::io::Error::last_os_error()));
                }
                let owner = OwnedHandle::from_raw_handle(job);
                let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
                limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                if SetInformationJobObject(
                    job,
                    JobObjectExtendedLimitInformation,
                    std::ptr::from_ref(&limits).cast(),
                    std::mem::size_of_val(&limits) as u32,
                ) == 0
                {
                    return Err(err(std::io::Error::last_os_error()));
                }
                let guard = Self(cmd.spawn().map_err(err)?, owner);
                if AssignProcessToJobObject(guard.1.as_raw_handle(), guard.0.as_raw_handle()) == 0 {
                    return Err(err(std::io::Error::last_os_error()));
                }
                Ok(guard)
            }
        }
        #[cfg(not(windows))]
        {
            Ok(Self(cmd.spawn().map_err(err)?))
        }
    }
}
impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
struct Task<T> {
    id: String,
    handle: JoinHandle<Result<T>>,
    cancel: Arc<AtomicBool>,
    verifying: Arc<AtomicBool>,
    started: Instant,
    initial: u64,
}
impl<T> Task<T> {
    fn stop(&self) {
        self.cancel.store(true, Ordering::Relaxed)
    }
    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }
    fn finish(self) -> Result<T> {
        self.handle.join().map_err(|_| "后台任务异常结束")?
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Id {
    id: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Start {
    id: String,
    context: u32,
}

pub struct Studio {
    demo: Service,
    home: PathBuf,
    dir: PathBuf,
    models: Vec<Model>,
    q4: Option<PathBuf>,
    history: Arc<Mutex<History>>,
    download: Option<Task<()>>,
    download_error: Option<(String, String)>,
    loading: Option<Task<Engine>>,
    engine: Option<Engine>,
    engine_error: Option<String>,
    chat: Option<Generation>,
}
impl Studio {
    pub fn new() -> Result<Self> {
        let home = models::data_home()?;
        let dir = home.join("models");
        let q4 = models::fastq4(&home);
        let history = Arc::new(Mutex::new(History::load(home.join("metrics-v1.json"))));
        Ok(Self {
            demo: Service::fixture()?,
            home,
            dir,
            history,
            q4,
            models: serde_json::from_str(include_str!("models.json")).map_err(err)?,
            download: None,
            download_error: None,
            loading: None,
            engine: None,
            engine_error: None,
            chat: None,
        })
    }
    fn tick(&mut self) {
        if self
            .download
            .as_ref()
            .is_some_and(|d| d.handle.is_finished())
        {
            let t = self.download.take().unwrap();
            let id = t.id.clone();
            let cancelled = t.cancelled();
            if let Err(e) = t.finish() {
                if !cancelled {
                    self.download_error = Some((id, e))
                }
            }
        }
        if self
            .loading
            .as_ref()
            .is_some_and(|d| d.handle.is_finished())
        {
            let t = self.loading.take().unwrap();
            let cancelled = t.cancelled();
            match t.finish() {
                Ok(engine) if !cancelled => self.engine = Some(engine),
                Err(e) if !cancelled => self.engine_error = Some(e),
                _ => {}
            }
        }
        if let Some(eng) = self.engine.as_mut() {
            if !matches!(eng.child.0.try_wait(), Ok(None)) {
                self.engine = None;
                self.engine_error = Some("引擎进程已退出，请重新启动。".into());
            }
        }
    }
    fn state(&self) -> Value {
        let mut list = vec![];
        for m in &self.models {
            let file = m.path(&self.dir);
            let installed = m.installed(&file);
            let offset = m.progress(&self.dir);
            let active = self.download.as_ref().filter(|d| d.id == m.id);
            let error = self
                .download_error
                .as_ref()
                .filter(|(id, _)| id == &m.id)
                .map(|(_, msg)| msg.as_str());
            let status = if installed {
                "installed"
            } else if file.exists() {
                "invalid"
            } else if let Some(t) = active {
                if t.cancelled() {
                    "pausing"
                } else if t.verifying.load(Ordering::Relaxed) {
                    "verifying"
                } else {
                    "downloading"
                }
            } else if offset > 0 {
                "paused"
            } else {
                "available"
            };
            let speed = active
                .map(|a| {
                    (offset.saturating_sub(a.initial) as f64
                        / a.started.elapsed().as_secs_f64().max(0.1)) as u64
                })
                .unwrap_or_default();
            list.push(json!({
                "id":m.id, "name":m.name, "file":file.display().to_string(),
                "repo":m.repo, "size":m.size(), "quant":m.quant, "intro":m.intro,
                "status":status, "bytes":if installed {m.size()} else {offset}, "speed":speed,
                "error":error, "engine":"fastq4", "supported":self.q4.is_some()
            }));
        }
        let running = if let Some(e) = &self.engine {
            json!({"id":e.launch.id,"status":"ready","context":e.launch.context,"pid":e.child.0.id(),"device":e.device,"loaded_ms":e.loaded_ms})
        } else if let Some(t) = &self.loading {
            json!({"id":t.id,"status":if t.cancelled(){"stopping"}else{"loading"},"elapsed":t.started.elapsed().as_millis()})
        } else {
            json!({"status":"idle"})
        };
        json!({"models":list,"engine":running,"error":self.engine_error,"directory":self.dir.display().to_string(),"runtime":self.q4.as_ref().map(|p|p.display().to_string()),"os":env::consts::OS,"version":env!("CARGO_PKG_VERSION")})
    }
    fn start_download(&mut self, id: String) -> Result<()> {
        if self.download.is_some() {
            return Err("请先完成或暂停正在下载的模型".into());
        }
        let m = self
            .models
            .iter()
            .find(|m| m.id == id)
            .ok_or("未找到模型")?
            .clone();
        let dir = self.dir.clone();
        if m.path(&dir).exists() {
            return Err("本地已有同名文件，请检查模型目录".into());
        }
        let initial = m.progress(&dir);
        let cancel = Arc::new(AtomicBool::new(false));
        let verifying = Arc::new(AtomicBool::new(false));
        let c = cancel.clone();
        let v = verifying.clone();
        self.download_error = None;
        self.download = Some(Task {
            id,
            cancel,
            verifying,
            initial,
            started: Instant::now(),
            handle: thread::spawn(move || models::download(&m, &dir, c, v)),
        });
        Ok(())
    }
    fn start_engine(&mut self, s: Start) -> Result<()> {
        if self.engine.is_some() || self.loading.is_some() {
            return Err("请先停止正在运行的模型".into());
        }
        if ![2048, 4096, 8192, 16384].contains(&s.context) {
            return Err("上下文长度无效".into());
        }
        let model = self
            .models
            .iter()
            .find(|m| m.id == s.id)
            .ok_or("未找到模型")?;
        let path = model.path(&self.dir);
        if !model.installed(&path) {
            return Err("模型不完整，请检查分片或完成下载".into());
        }
        let program = self
            .q4
            .clone()
            .ok_or("未配置 fastq4，请在 Linux 推理节点设置 FASTLLM_HUB_FASTQ4")?;
        fs::create_dir_all(&self.home).map_err(err)?;
        let launch = Launch {
            id: s.id.clone(),
            program,
            path,
            context: s.context,
            log: self.home.join(format!("engine-{}.log", std::process::id())),
        };
        let cancel = Arc::new(AtomicBool::new(false));
        let c = cancel.clone();
        self.engine_error = None;
        self.loading = Some(Task {
            id: s.id,
            cancel,
            started: Instant::now(),
            verifying: Arc::new(AtomicBool::new(false)),
            initial: 0,
            handle: thread::spawn(move || launch.start(c)),
        });
        Ok(())
    }
    fn call(&mut self, method: &str, params: Value) -> Result<Value> {
        self.tick();
        match method {
            "studio.state" if params == json!({}) => {}
            "metrics.recent" if params == json!({}) => {
                let phase = self.chat.as_ref().and_then(|g| {
                    let o = g.data.lock().unwrap();
                    if o.done {
                        None
                    } else if o.first_us > 0 {
                        Some("decode")
                    } else {
                        Some("prefill")
                    }
                });
                return Ok(self.history.lock().unwrap().view(phase));
            }
            "model.download" => self.start_download(parse::<Id>(params)?.id)?,
            "model.pause" => {
                let id = parse::<Id>(params)?.id;
                self.download
                    .as_ref()
                    .filter(|t| t.id == id)
                    .ok_or("该下载已结束")?
                    .stop()
            }
            "engine.start" => self.start_engine(parse(params)?)?,
            "engine.stop" => {
                let id = parse::<Id>(params)?.id;
                if let Some(t) = self.loading.as_ref().filter(|t| t.id == id) {
                    t.stop()
                } else if self.engine.as_ref().is_some_and(|e| e.launch.id == id) {
                    if let Some(chat) = &self.chat {
                        chat.stop()
                    }
                    self.engine = None;
                } else {
                    return Err("引擎状态已改变".into());
                }
            }
            "chat.send" => {
                let p: Generate = parse(params)?;
                p.validate()?;
                let engine = self
                    .engine
                    .as_ref()
                    .filter(|e| e.launch.id == p.id)
                    .ok_or("请先启动所选模型")?;
                if self
                    .chat
                    .as_ref()
                    .is_some_and(|c| !c.data.lock().unwrap().done)
                {
                    return Err("当前模型正在生成回复，请稍后再试".into());
                }
                let chat = Generation::new(p, engine.port, self.history.clone());
                let key = chat.key.clone();
                self.chat = Some(chat);
                return Ok(json!({"id":key}));
            }
            "chat.read" | "chat.cancel" => {
                let id = parse::<Id>(params)?.id;
                let c = self
                    .chat
                    .as_ref()
                    .filter(|c| c.key == id)
                    .ok_or("生成会话已经结束")?;
                if method == "chat.cancel" {
                    c.stop()
                }
                return Ok(json!(c.data.lock().unwrap().clone()));
            }
            _ => return Err("unsupported_method".into()),
        }
        Ok(self.state())
    }
    pub fn reply(&mut self, req: Request) -> Value {
        if !matches!(
            req.method.as_str(),
            "studio.state"
                | "metrics.recent"
                | "model.download"
                | "model.pause"
                | "engine.start"
                | "engine.stop"
                | "chat.send"
                | "chat.read"
                | "chat.cancel"
        ) {
            let hello = req.method == "hello";
            let mut result = self.demo.reply(req);
            if hello && result.get("result").is_some() {
                let r = &mut result["result"];
                r["mode"] = json!("studio");
                r["inference"] = json!(true);
                r["capabilities"].as_array_mut().unwrap().extend(
                    [
                        "studio.state",
                        "metrics.recent",
                        "model.download",
                        "model.pause",
                        "engine.start",
                        "engine.stop",
                        "chat.send",
                        "chat.read",
                        "chat.cancel",
                    ]
                    .map(|s| json!(s)),
                );
            }
            return result;
        }
        let r = if req.version != PROTOCOL || !token(&req.request_id) {
            Err("invalid_request".into())
        } else {
            self.call(&req.method, req.params)
        };
        match r {
            Ok(v) => json!({"version":PROTOCOL,"request_id":req.request_id,"result":v}),
            Err(e) => json!({"version":PROTOCOL,"request_id":req.request_id,"error":e}),
        }
    }
}
impl Drop for Studio {
    fn drop(&mut self) {
        if let Some(c) = &self.chat {
            c.stop()
        }
        self.engine.take();
        if let Some(t) = self.download.take() {
            t.stop();
            let _ = t.finish();
        }
        if let Some(t) = self.loading.take() {
            t.stop();
            let _ = t.finish();
        }
    }
}
