//! Real model operations share the same contract in the desktop and web clients.
//! The legacy planner and tool exercises remain isolated and never receive launch data.
pub mod acceptance;
mod agents;
pub use agents::browser_setup;
mod bridge;
mod chat;
pub use chat::ChatStream;
mod doctor;
mod downloads;
mod engine;
mod engram;
pub mod gateway;
mod hardware;
pub mod launch;
mod media;
mod metrics;
mod models;
mod native;
mod planner;
mod presets;
mod setup;
mod startup;
mod storage;
mod support;
pub mod surface;
#[cfg(feature = "release-tools")]
pub mod updates;
use crate::{
    catalog::{token, Result},
    control::{Request, Service},
    PROTOCOL,
};
use engine::{Engine, Generate, Launch};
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
struct Task<T, P> {
    id: String,
    #[cfg(feature = "release-tools")]
    program: Option<PathBuf>,
    handle: JoinHandle<Result<T>>,
    cancel: Arc<AtomicBool>,
    started: Instant,
    progress: P,
}
impl<T, P> Task<T, P> {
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
struct BenchRequest {
    id: String,
    instance: Option<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Start {
    id: String,
    context: Option<u32>,
    plan_id: Option<String>,
    candidate: Option<usize>,
    preset: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LaunchArgs {
    id: String,
    text: String,
}
const METHODS: [&str; 57] = [
    "workbench.generate",
    "workbench.move",
    "workbench.release",
    "workbench.list",
    "workbench.cancel",
    "workbench.remove",
    "workbench.read",
    "launch.parse",
    "media.sources",
    "media.plan",
    "media.save",
    "media.remove",
    "media.start",
    "media.stop",
    "node.doctor",
    "model.recheck",
    "model.advice",
    "model.catalog",
    "setup.begin",
    "setup.cancel",
    "storage.browse",
    "storage.places",
    "storage.library",
    "storage.choose",
    "storage.scan",
    "storage.results",
    "storage.default",
    "storage.import",
    "storage.detach",
    "storage.remove",
    "model.install",
    "model.repair",
    "model.resume",
    "model.cancel",
    "model.prioritize",
    "model.preflight",
    "model.verify",
    "model.remove",
    "preset.list",
    "preset.save",
    "preset.delete",
    "studio.state",
    "metrics.recent",
    "api.state",
    "api.configure",
    "api.key",
    "api.rotate",
    "bench.run",
    "model.download",
    "model.pause",
    "engine.plan",
    "engine.plan.read",
    "engine.start",
    "engine.stop",
    "chat.send",
    "chat.read",
    "chat.cancel",
];
pub struct Studio {
    #[cfg(feature = "release-tools")]
    updates: updates::Manager,
    demo: Service,
    hardware: hardware::Probe,
    planner: planner::Planner,
    preflight: planner::Preflight,
    advisor: setup::Advisor,
    doctor: doctor::Doctor,
    setup: Option<setup::Setup>,
    gateway: gateway::Gateway,
    agents: agents::Agents,
    media: media::Manager,
    home: PathBuf,
    dir: PathBuf,
    models: Vec<Model>,
    programs: std::collections::BTreeMap<&'static str, PathBuf>,
    history: Arc<Mutex<History>>,
    downloads: downloads::Queue,
    storage: storage::Storage,
    scanner: storage::Scanner,
    verified: std::collections::BTreeSet<String>,
    failed_checks: std::collections::BTreeMap<String, String>,
    loading: Option<Task<Engine, Arc<Mutex<startup::Progress>>>>,
    engine: Option<Engine>,
    running_preset: Option<String>,
    engine_error: Option<String>,
    chats: chat::Chats,
}
impl Studio {
    pub fn new() -> Result<Self> {
        let home = models::data_home()?;
        let dir = home.join("models");
        let mut models = Model::catalog(&home)?;
        let storage = storage::Storage::read(&dir)?;
        storage.bind(&dir, &mut models)?;
        let downloads = downloads::Queue::snapshot(&dir, &models);
        let programs = models::ENGINES
            .into_iter()
            .filter_map(|k| models::program(&home, k).map(|p| (k, p)))
            .collect();
        let history = Arc::new(Mutex::new(History::load(home.join("metrics-v1.json"))));
        let gateway = gateway::Gateway::default();
        Ok(Self {
            #[cfg(feature = "release-tools")]
            updates: Default::default(),
            demo: Service::fixture()?,
            hardware: Default::default(),
            planner: Default::default(),
            preflight: Default::default(),
            advisor: Default::default(),
            doctor: Default::default(),
            setup: None,
            agents: agents::Agents::new(gateway.slot.clone())?,
            media: media::Manager::new(&home),
            gateway,
            home,
            dir,
            history,
            programs,
            models,
            downloads,
            storage,
            scanner: Default::default(),
            verified: Default::default(),
            failed_checks: Default::default(),
            loading: None,
            engine: None,
            running_preset: None,
            engine_error: None,
            chats: Default::default(),
        })
    }
    /// A directory can only be mounted by a local program that owns the Studio.
    /// Never accept a client-provided filesystem path through the RPC endpoint.
    pub fn mount(&mut self, dir: &std::path::Path) -> Result<String> {
        let model = Model::from_directory(dir)?;
        let id = model.id.clone();
        if self.engine.is_some() || self.loading.is_some() || self.downloads.busy() {
            return Err("节点忙".into());
        }
        self.verified.remove(&id);
        self.failed_checks.remove(&id);
        self.models.retain(|m| m.id != id);
        self.models.push(model);
        self.planner.invalidate();
        Ok(id)
    }
    /// Separate HTTP surface for the API-only executable. It never serves control RPCs.
    pub fn gateway_only(engine: u16, port: u16, key: String) -> Result<Self> {
        if engine == port || key.len() < 32 || port == 0 {
            return Err("invalid gateway configuration".into());
        }
        let mut node = Self::new()?;
        node.history = Arc::new(Mutex::new(History::default()));
        node.attach(engine)?;
        node.listen(port);
        node.gateway.enable(key);
        Ok(node)
    }
    /// Attach only at local process startup. A client cannot choose a target port.
    pub fn attach(&mut self, port: u16) -> Result<()> {
        if port == 0 || self.engine.is_some() || self.loading.is_some() {
            return Err("节点忙或引擎端口无效".into());
        }
        let caps = native::Capabilities::attach(port)?;
        let native = native::Probe::initial(port, Some(&caps));
        let launch = Launch {
            build: Value::Null,
            setup_token: None,
            kind: caps.engine.clone(),
            draft: None,
            id: caps.model.clone(),
            context: caps.context,
            plan: None,
            program: PathBuf::new(),
            path: PathBuf::new(),
            log: PathBuf::new(),
        };
        self.gateway.slot = gateway::Slot::new(caps.max_concurrent_requests.min(128));
        self.agents.slot = self.gateway.slot.clone();
        self.running_preset = None;
        self.engine = Some(Engine {
            instance: uuid::Uuid::new_v4(),
            reasoning_efforts: engine::reasoning_efforts(&launch.kind, None),
            caps: Some(caps),
            native,
            endpoint: engine::Endpoint { port, top_k: None },
            launch,
            child: None,
            _weights: vec![],
            device: "loopback".into(),
            loaded_ms: 0,
            kv: None,
        });
        Ok(())
    }
    pub fn has_agents(&self) -> bool {
        self.agents.enabled()
    }
    pub fn chat_stream(&self, id: &str) -> Result<ChatStream> {
        self.chats.subscribe(id)
    }
    pub fn surface_route(&self) -> surface::Route {
        self.agents.route.clone()
    }
    pub fn tick(&mut self) {
        self.tick_media();
        self.poll_downloads();
        self.advance_setup();
        if self
            .loading
            .as_ref()
            .is_some_and(|d| d.handle.is_finished())
        {
            let t = self.loading.take().unwrap();
            #[cfg(feature = "release-tools")]
            let attempted = t.program.clone();
            #[cfg(feature = "release-tools")]
            let rollback_kind = if !t.progress.lock().unwrap().timed_out() {
                self.models.iter().find(|m| m.id == t.id).map(Model::kind)
            } else {
                None
            };
            let cancelled = t.cancelled();
            match t.finish() {
                Ok(engine) if !cancelled => {
                    let capacity = engine
                        .caps
                        .as_ref()
                        .map_or(1, |c| c.max_concurrent_requests.min(128));
                    self.gateway.slot = gateway::Slot::new(capacity);
                    self.agents.slot = self.gateway.slot.clone();
                    #[cfg(feature = "release-tools")]
                    if let Err(e) = updates::health(
                        &self.home,
                        &engine.launch.kind,
                        &engine.launch.program,
                        true,
                    ) {
                        self.engine_error = Some(e)
                    }
                    self.engine = Some(engine)
                }
                Err(e) if !cancelled => {
                    self.engine_error = Some(e);
                    #[cfg(feature = "release-tools")]
                    if let Some(kind) = rollback_kind {
                        if let Some(program) = attempted.as_deref() {
                            match updates::health(&self.home, kind, program, false) {
                                Ok(true) => {
                                    let reason = self.engine_error.take().unwrap_or_default();
                                    self.engine_error =
                                        Some(match self.refresh_installation(kind) {
                                            Ok(()) => {
                                                format!("{reason} · 已恢复上一版本，请重新启动")
                                            }
                                            Err(e) => format!("{reason} · {e}"),
                                        })
                                }
                                Err(e) => {
                                    self.engine_error = Some(format!(
                                        "{} · 回滚检查失败 {e}",
                                        self.engine_error.take().unwrap_or_default()
                                    ))
                                }
                                _ => {}
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        if let Some(eng) = self.engine.as_mut() {
            if eng
                .child
                .as_mut()
                .is_some_and(|ch| !matches!(ch.0.try_wait(), Ok(None)))
            {
                self.planner.invalidate();
                self.gateway.slot.close(true).unwrap();
                self.agents.close_web();
                self.engine = None;
                self.engine_error = Some("引擎进程已退出，请重新启动。".into());
            }
        }
        if self.chats.pending() {
            self.chats
                .dispatch(self.engine.as_ref(), &self.gateway.slot, &self.history);
        }
    }
    fn visible_model(&self, m: &Model) -> bool {
        m.listed()
            || m.local()
            || self.storage.pinned(&m.id)
            || self.downloads.pending(&m.id)
            || m.path(&self.dir).exists()
            || m.staged(&self.dir).exists()
    }
    fn state(&self) -> Value {
        let mut list = vec![];
        let reuse = models::Reuse::index(&self.dir, &self.models);
        let locations = self.storage_view(&reuse);
        for m in self.models.iter().filter(|m| self.visible_model(m)) {
            let file = m.path(&self.dir);
            let installed = m.installed(&file);
            let offset = m.progress(&self.dir);
            let status = if self.failed_checks.contains_key(&m.id) {
                "invalid"
            } else if installed {
                "installed"
            } else if m.local() || file.exists() {
                "invalid"
            } else if offset > 0 {
                "paused"
            } else {
                "available"
            };
            let mut savings = Value::Null;
            if !installed && !m.local() && !file.exists() {
                for location in &locations {
                    let Some(id) = location["id"].as_str() else {
                        continue;
                    };
                    let Ok(root) = self.storage.root(&self.dir, id) else {
                        continue;
                    };
                    let (bytes, linked, files) = reuse.estimate(&self.dir, m, root);
                    if files > 0 {
                        savings["bytes"] = json!(bytes);
                        savings["files"] = json!(files);
                        savings["links"][id] = json!(linked);
                    }
                }
            }
            list.push(json!({
                "reuse":savings,
                "id":m.id, "name":m.name, "file":file.display().to_string(),
                "series":m.bundle.series,"category":m.category(),"download_only":m.bundle.download_only,"module":m.bundle.module,
                "storage":(!m.local()).then(||self.storage.location(m,&self.dir)),"fixed":self.storage.pinned(&m.id)||m.local()||file.exists()||offset>0||self.downloads.pending(&m.id),
                "imported":m.imported,"draft":m.is_draft(),"draft_id":m.draft_id(),"in_use":self.in_use(&m.id),
                "managed":m.managed(&self.dir),"revision":m.revision,"verified":installed&&self.verified.contains(&m.id),
                "repo":m.repo, "size":m.size(), "quant":m.quant, "intro":m.intro,
                "status":status, "bytes":if installed {m.size()} else {offset}, "speed":0,"file_count":m.files.len(),
                "error":self.failed_checks.get(&m.id), "engine":m.kind(), "family":m.family, "supported":self.programs.contains_key(m.kind()), "local":m.local()
            }));
        }
        let queue = self.downloads.describe(&mut list);
        let (drafts, list): (Vec<_>, Vec<_>) = list.into_iter().partition(|m| m["draft"] == true);
        let (assets, mut list): (Vec<_>, Vec<_>) = list
            .into_iter()
            .partition(|m| m["download_only"] == true || m["category"] != "text");
        let running = if let Some(e) = &self.engine {
            if e.child.is_none() {
                // External models are selectable only for the lifetime of the attachment.
                list.retain(|m| m["id"] != e.launch.id);
                list.push(json!({
                    "id":e.launch.id, "name":e.launch.id, "engine":e.launch.kind,
                    "file":format!("127.0.0.1:{}",e.endpoint.port), "intro":"已连接本机推理服务。断开连接后，外部进程会继续运行。",
                    "status":"installed", "local":true, "supported":true,
                    "quant":"外部服务", "repo":"", "size":0, "bytes":0
                }));
            }
            json!({
                "id":e.launch.id,"preset":self.running_preset,"status":"ready","build":e.launch.build,"image_input":e.caps.as_ref().is_some_and(|c|c.image_input),
                "command":e.launch.plan.as_ref().and_then(|p|launch::command(&e.launch.id,&e.launch.kind,&p.options,&p.plan).ok()),
                "protocols":self.protocols(),"native_protocols":e.caps.as_ref().map(|c|&c.protocols),
                "reasoning_efforts":e.reasoning_efforts,
                "context":e.launch.context,"top_k":e.endpoint.top_k,"plan":e.launch.plan.as_ref().map(|p|&p.plan),
                "options":e.launch.plan.as_ref().map(|p|&p.options),
                "concurrency":self.gateway.slot.capacity(),"prefix_cache":e.caps.as_ref().map(|c|c.prefix_cache),
                "instance":e.instance.to_string(),"setup_token":e.launch.setup_token,"gpus":e.launch.plan.as_ref().map(|p|&p.devices),"pid":self.pid(),"attached":e.child.is_none(),"device":e.device,"loaded_ms":e.loaded_ms
            })
        } else if let Some(t) = &self.loading {
            let elapsed = t.started.elapsed();
            let progress = t.progress.lock().unwrap();
            let mut view = progress.view();
            view["id"] = json!(t.id);
            view["preset"] = json!(self.running_preset);
            view["status"] = json!(if t.cancelled() { "stopping" } else { "loading" });
            view["elapsed"] = json!(elapsed.as_millis());
            view["idle_seconds"] = json!(progress.idle(elapsed.as_secs()));
            view
        } else {
            json!({"status":"idle"})
        };
        let default = locations.iter().find(|r| r["default"] == true).unwrap();
        json!({"media":self.media.view(&self.agents),"locations":locations,"drafts":drafts,"assets":assets,"downloads":queue,"free_bytes":default["free_bytes"],"models":list,"engine":running,"error":self.engine_error,"directory":default["path"],"runtime":self.programs.get("fastq4"),"runtimes":self.programs,"os":env::consts::OS,"version":env!("CARGO_PKG_VERSION"),
            "setup":self.setup.as_ref().map(setup::Setup::view), "guided":true})
    }
    fn resolve(&self, id: &str) -> Result<(Model, PathBuf, PathBuf)> {
        if self.loading.is_some() {
            return Err("请等待当前启动完成".into());
        }
        let model = self
            .models
            .iter()
            .find(|m| m.id == id)
            .ok_or("未找到模型")?;
        if model.is_draft() {
            return Err("草稿不能单独启动".into());
        }
        if !model.is_text_target() {
            return Err("该权重不能用于 Hub 文本启动项".into());
        }
        if model.imported && !model.contained(&model.path(&self.dir)) {
            return Err("外部目录已变化，请重新导入".into());
        }
        if self.failed_checks.contains_key(id) || self.downloads.pending(id) {
            return Err("模型校验中或已损坏".into());
        }
        let path = model.path(&self.dir);
        if !model.installed(&path) {
            return Err("模型不完整，请检查分片或完成下载".into());
        }
        let kind = model.kind();
        let program =
            self.programs.get(kind).cloned().ok_or_else(|| {
                format!("请在推理节点设置 FASTLLM_HUB_{}", kind.to_ascii_uppercase())
            })?;
        Ok((self.with_draft(model), program, path))
    }
    fn draft_revision(&self, model: &Model) -> Option<String> {
        let path = model.draft.as_ref()?;
        self.models
            .iter()
            .find(|d| {
                Some(d.id.as_str()) == model.draft_id()
                    && *path == d.entry(&d.path(&self.dir))
                    && d.managed(&self.dir)
                    && crate::catalog::digest(&d.revision, 40)
            })
            .map(|d| d.revision.clone())
    }
    fn pid(&self) -> Option<u32> {
        self.engine.as_ref()?.child.as_ref().map(|ch| ch.0.id())
    }
    fn stop_idle(&mut self) -> Result<()> {
        if self.chats.pending() {
            return Err("仍有排队中的对话，请先取消或等待完成".into());
        }
        if self.agents.studio_busy() {
            return Err("FastAgent 正在执行任务".into());
        }
        self.gateway.slot.close(false)?;
        self.planner.invalidate();
        self.agents.close_web();
        self.engine = None;
        Ok(())
    }
    fn start_engine(&mut self, s: Start, setup_token: Option<String>) -> Result<()> {
        let (model, program, path) = self.resolve(&s.id)?;
        fs::create_dir_all(&self.home).map_err(err)?;
        let mut weights = vec![];
        if !model.local() {
            weights.push(model.lock(&self.dir, false)?);
        }
        if let Some(p) = &model.draft {
            let d = self
                .models
                .iter()
                .find(|d| Some(d.id.as_str()) == model.draft_id())
                .ok_or("草稿已变化")?;
            let root = d.path(&self.dir);
            if d.entry(&root) == *p {
                if !d.local() {
                    weights.push(d.lock(&self.dir, false)?);
                }
                if !d.installed(&root) || (d.imported && !d.contained(&root)) {
                    return Err("草稿已变化，请重新检查".into());
                }
            } else if model.adjacent_draft(d).as_ref() != Some(p) {
                return Err("草稿已变化，请重新检查".into());
            }
        }
        if !model.installed(&path) {
            return Err("权重发生变化".into());
        }
        if s.context.is_some() && model.format().is_some() {
            return Err("此权重格式需要自动规划参数，请先预览启动方案。".into());
        }
        if s.context.is_some() && self.media.active() {
            return Err("兼容启动无法核对媒体显存，请使用启动预览或先停止媒体模型。".into());
        }
        if s.preset.is_some() && (s.context.is_some() || s.candidate != Some(0)) {
            return Err("启动项仅适用于已规划的首选方案。".into());
        }
        let (context, plan, program) = match (s.context, s.plan_id, s.candidate) {
            (Some(context @ (2048 | 4096 | 8192 | 16384)), None, None) => {
                if self.engine.is_some() {
                    return Err("请先停止正在运行的模型".into());
                }
                let program = if models::variant_root(&program).is_some() {
                    planner::choose_program(
                        &program,
                        model.kind(),
                        &planner::devices(None)?,
                        &[],
                        false,
                        false,
                    )?
                } else {
                    program
                };
                (context, None, program)
            }
            (None, Some(key), Some(index @ 0..=2)) => {
                if self.gateway.busy() {
                    return Err("模型仍有运行中的请求，请稍后再试".into());
                }
                let (selected, program) = self.planner.select(
                    (&key, index),
                    &model,
                    self.pid(),
                    &program,
                    &path,
                    self.media.reservations(),
                )?;
                if let Some(name) = s.preset.as_deref() {
                    presets::verify_launch(
                        &self.home,
                        &self.models,
                        &model.id,
                        name,
                        &selected.options,
                    )?;
                }
                let context =
                    serde_json::from_value(selected.plan["context"].clone()).map_err(err)?;
                if self.engine.is_some() {
                    self.stop_idle()?;
                }
                (context, Some(selected), program)
            }
            _ => return Err("启动方案或上下文长度无效".into()),
        };
        let kind = model.kind();
        #[cfg(feature = "release-tools")]
        let engine_build = updates::engine_build(&self.home, kind, &program);
        #[cfg(not(feature = "release-tools"))]
        let engine_build: Option<Value> = None;
        let revision = |m: &Model| {
            (m.managed(&self.dir) && crate::catalog::digest(&m.revision, 40))
                .then(|| m.revision.clone())
        };
        let draft_revision = if model.draft.is_some()
            && plan
                .as_ref()
                .is_some_and(|p| p.plan["speculative"] == model.external_spec())
        {
            self.draft_revision(&model)
        } else {
            None
        };
        let launch = Launch {
            build: json!({"engine":engine_build,"model_revision":revision(&model),"draft_revision":draft_revision}),
            setup_token,
            kind: kind.to_owned(),
            draft: model.draft.clone(),
            id: s.id.clone(),
            program,
            path: model.entry(&path),
            context,
            plan,
            log: self.home.join(format!("engine-{}.log", std::process::id())),
        };
        let cancel = Arc::new(AtomicBool::new(false));
        let c = cancel.clone();
        self.engine_error = None;
        self.planner.invalidate();
        let mapped = launch.plan.as_ref().map_or(0, |p| p.mapped_bytes);
        let progress = Arc::new(Mutex::new(startup::Progress::new(model.size(), mapped)));
        self.running_preset = s.preset;
        self.loading = Some(Task {
            id: s.id,
            #[cfg(feature = "release-tools")]
            program: Some(launch.program.clone()),
            cancel,
            started: Instant::now(),
            progress: progress.clone(),
            handle: thread::spawn(move || {
                let top_k = model.sampling_top_k(&path);
                launch.start(c, weights, progress, top_k)
            }),
        });
        Ok(())
    }
    fn metrics(&mut self) -> Value {
        let live = self.chats.phase();
        let mut view = self.history.lock().unwrap().view(live.map(|v| v.0));
        view["hardware"] = self.hardware.view();
        view["schema"] = json!(1);
        if let Some((_, source)) = live {
            view["source"] = json!(source)
        }
        view["busy_rejections"] = json!(self.gateway.rejected());
        view["engine"] = Value::Null;
        view["native"] = Value::Null;
        view["native_at"] = Value::Null;
        if let Some(e) = &mut self.engine {
            if let Some(caps) = &e.caps {
                view["native_at"] = json!(e.native.refresh(e.endpoint.port, caps));
                view["native"] = e.native.current().cloned().unwrap_or_default();
            }
            view["engine"] = json!({"id":e.launch.kind,"model":e.launch.id,"context":e.launch.context,
                "kv":e.kv,"prefix_cache":e.caps.as_ref().is_some_and(|c|c.prefix_cache),
                "metrics_schema":e.caps.as_ref().map(|_|1)});
        }
        view
    }
    fn call(&mut self, method: &str, mut params: Value) -> Result<Value> {
        if method.starts_with("workbench.") {
            return self.media.workbench_call(method, params, &self.home);
        }
        if method == "launch.parse" {
            let LaunchArgs { id, text } = parse(params)?;
            return if let Some(model) = self
                .models
                .iter()
                .find(|m| m.id == id && m.is_text_target())
            {
                let opts = launch::parse_args(&id, &text, false)?;
                model.check_activation(opts["precision"].as_str())?;
                Ok(opts)
            } else {
                self.media.parse_args(&id, &text)
            };
        }
        if method == "setup.cancel" {
            self.cancel_setup(parse::<Id>(params)?.id)?;
            return Ok(self.state());
        }
        if method == "studio.state"
            || method == "setup.begin"
            || method.starts_with("storage.")
            || method.starts_with("media.")
            || method.starts_with("model.")
        {
            self.sync_storage()?;
        }
        self.tick();
        if self.setup.as_ref().is_some_and(setup::Setup::running)
            && matches!(
                method,
                "engine.start"
                    | "media.start"
                    | "release.run"
                    | "storage.detach"
                    | "storage.import"
                    | "storage.choose"
                    | "model.remove"
                    | "model.repair"
                    | "model.verify"
            )
        {
            return Err("正在准备模型，请先取消自动启动或等待完成".into());
        }
        #[cfg(feature = "release-tools")]
        {
            if updates::METHODS.contains(&method) {
                return self.update(method, params);
            }
            if self.updates.task.is_some()
                && matches!(
                    method,
                    "engine.start"
                        | "media.start"
                        | "model.download"
                        | "model.install"
                        | "model.verify"
                        | "model.remove"
                        | "model.repair"
                        | "model.resume"
                )
            {
                return Err("请等待组件更新完成".into());
            }
        }
        if method.starts_with("media.") {
            return self.media_call(method, params);
        }
        if method.starts_with("storage.") {
            #[cfg(feature = "release-tools")]
            if self.updates.task.is_some() {
                return Err("请等待组件更新完成".into());
            }
            return self.storage_call(method, params);
        }
        if method.starts_with("preset.") {
            // Saving the settings of a temporary launch attaches the new entry to
            // that exact instance. Adding a separate preset must never do this.
            let attach = method == "preset.save" && params.get("instance").is_some();
            if attach {
                let instance = params["instance"]
                    .as_str()
                    .and_then(|s| uuid::Uuid::parse_str(s).ok());
                if self.running_preset.is_some()
                    || params.get("previous").is_some()
                    || params.get("replace").is_some()
                    || !self.engine.as_ref().is_some_and(|e| {
                        e.child.is_some()
                            && Some(e.instance) == instance
                            && params["id"] == e.launch.id
                    })
                {
                    return Err("运行中的启动项已变化，请重新打开配置。".into());
                }
                params.as_object_mut().unwrap().remove("instance");
            }
            let previous = if method == "preset.delete" {
                &params["name"]
            } else {
                &params["previous"]
            };
            let editing = previous.is_string()
                && previous.as_str() == self.running_preset.as_deref()
                && params["id"].as_str()
                    == self
                        .engine
                        .as_ref()
                        .map(|e| e.launch.id.as_str())
                        .or_else(|| self.loading.as_ref().map(|t| t.id.as_str()));
            let next = if method == "preset.save" {
                params["name"].as_str().map(str::to_owned)
            } else {
                None
            };
            let result = presets::manage(&self.home, &self.models, method, params)?;
            if editing || attach {
                self.running_preset = next;
            }
            return Ok(result);
        }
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
            "node.doctor" => return self.diagnose(params),
            "model.catalog" if params == json!({}) => {
                let items=Model::published(&self.home)?.into_iter().map(|m|{
                    json!({"id":m.id,"name":m.name,"file":m.file,"size":m.size(),"intro":m.intro,
                        "series":m.bundle.series,"category":m.category(),"download_only":m.bundle.download_only,"module":m.bundle.module,
                        "repo":m.repo,"revision":m.revision,"quant":m.quant,"draft":m.is_draft(),
                        "draft_id":m.draft_id(),"engine":m.kind()})
                }).collect::<Vec<_>>();
                return Ok(json!({"items":items}));
            }
            "model.advice" | "model.recheck" if params == json!({}) => {
                return self.advice(method == "model.recheck")
            }
            "setup.begin" => self.begin_setup(params)?,
            "studio.state" if params == json!({}) => {}
            "metrics.recent" if params == json!({}) => return Ok(self.metrics()),
            "model.preflight" => {
                let id = parse::<Id>(params)?.id;
                let model = self
                    .models
                    .iter()
                    .find(|m| m.id == id)
                    .ok_or("模型目录已更新，请刷新")?;
                if !model.is_text_target() {
                    return Ok(json!({}));
                }
                let model = self.with_draft(model);
                return self.preflight.check(
                    &model,
                    self.programs.get(model.kind()),
                    self.pid(),
                    self.media.reservations(),
                );
            }
            "model.download" | "model.install" | "model.verify" | "model.repair"
            | "model.pause" | "model.resume" | "model.cancel" | "model.prioritize" => {
                self.manage_download(method, params)?
            }
            "model.remove" => {
                #[derive(Deserialize)]
                #[serde(deny_unknown_fields)]
                struct Remove {
                    id: String,
                    revision: String,
                    partial: bool,
                }
                let p = parse::<Remove>(params)?;
                let model = self
                    .models
                    .iter()
                    .find(|m| m.id == p.id && !m.local() && m.revision == p.revision)
                    .ok_or("请刷新模型列表")?;
                if self.in_use(&p.id) || self.downloads.pending(&p.id) {
                    return Err("请先停止使用模型并暂停下载".into());
                }
                if !p.partial
                    && model.category() != "text"
                    && self.media.uses_root(&model.path(&self.dir))
                {
                    return Err("请先移除使用该模型的启动项。".into());
                }
                self.downloads.own(&self.dir, &self.models)?;
                model.remove(&self.dir, p.partial)?;
                self.downloads.forget(&self.dir, &self.models, &p.id)?;
                if !model.path(&self.dir).exists() && !model.staged(&self.dir).exists() {
                    self.storage.unpin(&self.dir, &p.id)?;
                    if let Some(m) = self.models.iter_mut().find(|m| m.id == p.id) {
                        m.root = None;
                    }
                }
                self.planner.invalidate();
                self.preflight = Default::default();
                if !p.partial {
                    self.verified.remove(&p.id);
                    self.failed_checks.remove(&p.id);
                }
            }
            "engine.plan" => {
                if let Some(opts) = params.get("options") {
                    launch::validate(opts)?;
                }
                let intent: planner::Intent = parse(params)?;
                let (model, program, path) = self.resolve(&intent.id)?;
                return self.planner.begin(
                    self.home.clone(),
                    intent,
                    model,
                    program,
                    path,
                    self.pid(),
                    self.media.reservations(),
                );
            }
            "engine.plan.read" => return self.planner.read(&parse::<Id>(params)?.id),
            "engine.start" => {
                self.start_engine(parse(params)?, None)?;
                self.setup = None;
            }
            "engine.stop" => {
                let id = parse::<Id>(params)?.id;
                if let Some(t) = self.loading.as_ref().filter(|t| t.id == id) {
                    t.stop()
                } else if self.engine.as_ref().is_some_and(|e| e.launch.id == id) {
                    self.stop_idle()?;
                } else {
                    return Err("引擎状态已改变".into());
                }
            }
            "chat.send" | "bench.run" => {
                let bench = method == "bench.run";
                let mut p: Generate = if bench {
                    let BenchRequest { id, instance } = parse(params)?;
                    if let Some(expected) = instance {
                        if self
                            .engine
                            .as_ref()
                            .is_none_or(|e| e.instance.to_string() != expected)
                        {
                            return Err("模型实例已变化，已停止测速".into());
                        }
                    }
                    Generate {
                        id,
                        messages: vec![engine::Message {
                            role: "user".into(),
                            content: crate::bench::prompt(),
                        }],
                        temperature: crate::bench::TEMPERATURE,
                        top_k: None,
                        reasoning_effort: None,
                        max_tokens: crate::bench::MAX_TOKENS,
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
                if !engine.supports("chat/completions") {
                    return Err("该引擎不支持聊天".into());
                }
                if !bench {
                    engine.validate_effort(p.reasoning_effort.as_deref())?;
                    p.top_k = p.top_k.or(engine.endpoint.top_k);
                    p.fit_context(engine.launch.context);
                }
                let key = self
                    .chats
                    .submit(p, engine, &self.gateway.slot, &self.history, bench)?;
                return Ok(json!({"id":key}));
            }
            "chat.read" | "chat.cancel" => {
                let id = parse::<Id>(params)?.id;
                return self.chats.read(&id, method == "chat.cancel");
            }
            _ => return Err("unsupported_method".into()),
        }
        Ok(self.state())
    }
    pub fn reply(&mut self, req: Request) -> Value {
        #[cfg(feature = "release-tools")]
        let release_method = updates::METHODS.contains(&req.method.as_str());
        #[cfg(not(feature = "release-tools"))]
        let release_method = false;
        if !release_method
            && !agents::METHODS.contains(&req.method.as_str())
            && !METHODS.contains(&req.method.as_str())
        {
            let hello = req.method == "hello";
            let mut result = self.demo.reply(req);
            if hello && result.get("result").is_some() {
                let r = &mut result["result"];
                #[cfg(feature = "release-tools")]
                r["capabilities"]
                    .as_array_mut()
                    .unwrap()
                    .extend(updates::METHODS.map(|s| json!(s)));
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
        self.chats = Default::default();
        self.agents.close_web();
        self.engine.take();
        if let Some(t) = self.downloads.active.take() {
            t.stop();
            let _ = t.finish();
        }
        if let Some(t) = self.loading.take() {
            t.stop();
            let _ = t.finish();
        }
    }
}
