//! Real model operations share the same contract in the desktop and web clients.
//! The legacy planner and tool exercises remain isolated and never receive launch data.
mod agents;
mod bridge;
mod engine;
pub mod gateway;
mod hardware;
mod metrics;
mod models;
mod native;
pub mod surface;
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

const METHODS: [&str; 14] = [
    "studio.state",
    "metrics.recent",
    "api.state",
    "api.configure",
    "api.key",
    "api.rotate",
    "bench.run",
    "model.download",
    "model.pause",
    "engine.start",
    "engine.stop",
    "chat.send",
    "chat.read",
    "chat.cancel",
];
pub struct Studio {
    demo: Service,
    hardware: hardware::Probe,
    gateway: gateway::Gateway,
    agents: agents::Agents,
    home: PathBuf,
    dir: PathBuf,
    models: Vec<Model>,
    programs: std::collections::BTreeMap<&'static str, PathBuf>,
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
        let programs = ["fastq4", "fastnano", "fastdsv41"]
            .into_iter()
            .filter_map(|k| models::program(&home, k).map(|p| (k, p)))
            .collect();
        let history = Arc::new(Mutex::new(History::load(home.join("metrics-v1.json"))));
        let gateway = gateway::Gateway::default();
        Ok(Self {
            demo: Service::fixture()?,
            hardware: Default::default(),
            agents: agents::Agents::new(gateway.slot.clone())?,
            gateway,
            home,
            dir,
            history,
            programs,
            models: Model::catalog()?,
            download: None,
            download_error: None,
            loading: None,
            engine: None,
            engine_error: None,
            chat: None,
        })
    }
    pub fn has_agents(&self) -> bool {
        self.agents.enabled()
    }
    pub fn surface_route(&self) -> surface::Route {
        self.agents.route.clone()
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
                self.agents.close_web();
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
            } else if m.local() || file.exists() {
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
                "error":error, "engine":m.kind(), "supported":self.programs.contains_key(m.kind()), "local":m.local()
            }));
        }
        let running = if let Some(e) = &self.engine {
            json!({"id":e.launch.id,"status":"ready","protocols":self.protocols(),"context":e.launch.context,"pid":e.child.0.id(),"device":e.device,"loaded_ms":e.loaded_ms})
        } else if let Some(t) = &self.loading {
            json!({"id":t.id,"status":if t.cancelled(){"stopping"}else{"loading"},"elapsed":t.started.elapsed().as_millis()})
        } else {
            json!({"status":"idle"})
        };
        json!({"models":list,"engine":running,"error":self.engine_error,"directory":self.dir.display().to_string(),"runtime":self.programs.get("fastq4"),"runtimes":self.programs,"os":env::consts::OS,"version":env!("CARGO_PKG_VERSION")})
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
        if m.local() {
            return Err("该模型由节点管理员配置，仅支持本地加载".into());
        }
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
        let kind = model.kind();
        let program = self
            .programs
            .get(kind)
            .cloned()
            .ok_or_else(|| format!("请在推理节点设置 FASTLLM_HUB_{}", kind.to_ascii_uppercase()))?;
        fs::create_dir_all(&self.home).map_err(err)?;
        let launch = Launch {
            kind,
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
    fn metrics(&mut self) -> Value {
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
        let mut view = self.history.lock().unwrap().view(phase);
        view["hardware"] = self.hardware.view();
        view["schema"] = json!(1);
        if let Some(g) = self.chat.as_ref().filter(|_| phase.is_some()) {
            view["source"] = json!(g.source)
        }
        view["busy_rejections"] = json!(self.gateway.rejected());
        view["engine"] = Value::Null;
        view["native"] = Value::Null;
        view["native_at"] = Value::Null;
        if let Some(e) = &mut self.engine {
            if let Some(caps) = &e.caps {
                view["native_at"] = json!(e.native.refresh(e.port, caps));
                view["native"] = e.native.current().cloned().unwrap_or_default();
            }
            view["engine"] = json!({"id":e.launch.kind,"model":e.launch.id,"context":e.launch.context,
                "kv":e.kv,"prefix_cache":e.caps.as_ref().is_some_and(|c|c.prefix_cache),
                "metrics_schema":e.caps.as_ref().map(|_|1)});
        }
        view
    }
    fn call(&mut self, method: &str, params: Value) -> Result<Value> {
        self.tick();
        if method.starts_with("api.") {
            let protocols = self.protocols();
            return self.gateway.manage(method, params, protocols);
        }
        if agents::METHODS.contains(&method) {
            return self
                .agents
                .call(method, params, self.engine.as_ref(), self.history.clone());
        }
        match method {
            "studio.state" if params == json!({}) => {}
            "metrics.recent" if params == json!({}) => return Ok(self.metrics()),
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
                    // Stop may interrupt our own chat, but must not race a new
                    // request from the independently supervised Harness.
                    let _permit = if let Some(chat) =
                        self.chat.as_ref().filter(|c| !c.data.lock().unwrap().done)
                    {
                        chat.stop();
                        None
                    } else {
                        Some(self.gateway.slot.acquire().ok_or("模型忙，请先停止生成")?)
                    };
                    self.agents.close_web();
                    self.engine = None;
                } else {
                    return Err("引擎状态已改变".into());
                }
            }
            "chat.send" | "bench.run" => {
                let bench = method == "bench.run";
                let p: Generate = if bench {
                    let id = parse::<Id>(params)?.id;
                    let context =
                        "A server processes the input and generates a sequence of tokens. "
                            .repeat(64);
                    let content=format!("{context}\nList the integers from 1 to 300 in order, separated by spaces. Only return the numbers.");
                    Generate {
                        id,
                        messages: vec![engine::Message {
                            role: "user".into(),
                            content,
                        }],
                        temperature: 0.,
                        max_tokens: 128,
                    }
                } else {
                    parse(params)?
                };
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
                let permit = self.gateway.slot.acquire().ok_or("模型忙，请稍后重试")?;
                let chat = Generation::new(
                    permit,
                    p,
                    engine.port,
                    self.history.clone(),
                    engine.launch.context,
                    if bench { "benchmark" } else { "chat" },
                );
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
        if !agents::METHODS.contains(&req.method.as_str())
            && !METHODS.contains(&req.method.as_str())
        {
            let hello = req.method == "hello";
            let mut result = self.demo.reply(req);
            if hello && result.get("result").is_some() {
                let r = &mut result["result"];
                r["mode"] = json!("studio");
                r["inference"] = json!(true);
                r["capabilities"]
                    .as_array_mut()
                    .unwrap()
                    .extend(agents::METHODS.map(|s| json!(s)));
                r["capabilities"]
                    .as_array_mut()
                    .unwrap()
                    .extend(METHODS.map(|s| json!(s)));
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
        self.agents.close_web();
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
