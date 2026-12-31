//! Single-user local Agent tasks. The adapter, package, arguments and endpoint
//! are selected by the server. The caller can only supply text and catalog IDs.
#[path = "codex.rs"]
mod codex;
#[path = "fastagent.rs"]
mod fastagent;
#[path = "harness.rs"]
mod harness;
#[path = "media_tools.rs"]
mod media_tools;
#[path = "workspace.rs"]
mod workspace;
use super::{
    bridge::{Bridge, BridgeOptions, Turn},
    engine::{Endpoint, Engine},
    err,
    metrics::now,
    parse,
};
use crate::catalog::Result;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::VecDeque,
    env, fs,
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

pub const METHODS: [&str; 9] = [
    "agent.workspace.create",
    "agent.web.open",
    "agent.web.close",
    "agent.state",
    "agent.install",
    "agent.select",
    "agent.run",
    "agent.cancel",
    "agent.read",
];

#[derive(Deserialize, Clone)]
struct Adapter {
    id: String,
    name: String,
    #[serde(default)]
    package: String,
    #[serde(default)]
    files: std::collections::HashMap<String, [String; 2]>,
    #[serde(default)]
    fastplugin: Vec<String>,
    #[serde(default)]
    suffix: String,
    entry: String,
    #[serde(skip)]
    managed: Option<(String, String)>,
    versions: Vec<(String, String)>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Selection {
    agent: String,
    version: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Run {
    agent: String,
    version: String,
    model: String,
    prompt: String,
    reasoning_effort: Option<String>,
    thread: Option<String>,
    workspace: Option<String>,
    #[serde(default)]
    history: Vec<Turn>,
}
#[derive(Serialize, Clone, Default)]
struct Report {
    #[serde(skip_serializing_if = "Option::is_none")]
    workspace: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    tools: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    thread: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    phase: Option<&'static str>,
    usage: Option<super::metrics::TaskUsage>,
    id: String,
    agent: String,
    version: String,
    model: String,
    kind: String,
    started: u64,
    elapsed: u64,
    spawn_ms: Option<u64>,
    last_event_ms: Option<u64>,
    exit_ms: Option<u64>,
    stdout_closed_ms: Option<u64>,
    status: String,
    title: String,
    text: String,
    error: Option<String>,
    tokens: u64,
}
struct Worker {
    report: Arc<Mutex<Report>>,
    totals: super::metrics::Totals,
    preview: Option<super::bridge::Preview>,
    stop: Arc<AtomicBool>,
    thread: JoinHandle<()>,
}
pub struct Agents {
    root: Option<PathBuf>,
    media: Value,
    tools: media_tools::Tools,
    adapters: Vec<Adapter>,
    work: Option<Worker>,
    history: VecDeque<Report>,
    webs: Vec<harness::Web>,
    pub(super) route: super::surface::Route,
    pub(super) slot: super::gateway::Slot,
}
impl Adapter {
    fn supports_media(&self, version: &str) -> bool {
        self.fastplugin.iter().any(|v| v == version)
    }

    fn digest(&self, v: &str) -> Result<&str> {
        self.versions
            .iter()
            .find(|(s, _)| s == v)
            .map(|(_, h)| h.as_str())
            .ok_or("不支持该版本".into())
    }
    fn dir(&self, root: &Path, v: &str) -> PathBuf {
        let folder = self
            .managed
            .as_ref()
            .filter(|(version, _)| version == v)
            .map_or(v, |(_, folder)| folder.as_str());
        root.join("packages").join(&self.id).join(folder)
    }
    fn bin(&self, dir: &Path) -> PathBuf {
        if self.id == "fastagent" {
            return dir.join(&self.entry);
        }
        dir.join("node_modules")
            .join(&self.package)
            .join(&self.entry)
    }
    fn installed(&self, root: &Path, v: &str) -> bool {
        let dir = self.dir(root, v);
        let companion = if self.id == "fastagent" {
            "bin/studio-box.sh"
        } else {
            "package-lock.json"
        };
        self.digest(v).is_ok() && self.bin(&dir).is_file() && dir.join(companion).is_file()
    }
    fn verify(&self, dir: &Path, v: &str) -> Result<()> {
        if self.id == "fastagent" {
            return fastagent::verify(self, dir, v);
        }
        let lock: Value =
            serde_json::from_slice(&fs::read(dir.join("package-lock.json")).map_err(err)?)
                .map_err(err)?;
        let entry = &lock["packages"][format!("node_modules/{}", self.package)];
        if entry["version"] != format!("{v}{}", self.suffix)
            || entry["integrity"] != self.digest(v)?
            || !self.bin(dir).is_file()
        {
            return Err("软件包版本或校验值与清单不匹配".into());
        }
        Ok(())
    }
    fn selection(&self, root: &Path) -> Option<String> {
        if let Some((v, _)) = &self.managed {
            return self.installed(root, v).then(|| v.clone());
        }
        let path = root.join(format!("{}.active", self.id));
        if let Ok(v) = fs::read_to_string(path) {
            if self.installed(root, v.trim()) {
                return Some(v.trim().into());
            }
        }
        self.versions
            .iter()
            .find(|(v, _)| self.installed(root, v))
            .map(|(v, _)| v.clone())
    }
    fn select(&self, root: &Path, v: &str) -> Result<()> {
        self.digest(v)?;
        if !self.installed(root, v) {
            return Err("请先安装此版本".into());
        }
        self.verify(&self.dir(root, v), v)?;
        let temp = root.join(format!("{}.{}.tmp", self.id, uuid::Uuid::new_v4()));
        fs::write(&temp, v).map_err(err)?;
        fs::rename(temp, root.join(format!("{}.active", self.id))).map_err(err)
    }
}

pub(super) fn agent_root() -> Option<PathBuf> {
    env::var_os("FASTLLM_HUB_AGENT_HOME")
        .map(PathBuf::from)
        .or_else(|| super::models::portable_root().map(|dir| dir.join("agents")))
        .filter(|p| {
            cfg!(target_os = "linux")
                && cfg!(target_arch = "x86_64")
                && p.is_absolute()
                && Path::new("/usr/bin/setpriv").is_file()
                && p.join("jobs").is_dir()
                && p.join("cache").is_dir()
        })
        .and_then(|p| p.canonicalize().ok())
}

impl Agents {
    fn adapters() -> Result<Vec<Adapter>> {
        #[allow(unused_mut)]
        let mut adapters: Vec<Adapter> =
            serde_json::from_str(include_str!("agents.json")).map_err(err)?;
        #[cfg(feature = "release-tools")]
        if let Some(p) = super::updates::studio_payload() {
            let a = adapters
                .iter_mut()
                .find(|a| a.id == "fastagent")
                .ok_or("缺少 FastAgent 配置")?;
            a.versions = vec![(p.version.clone(), p.pins[0].clone())];
            a.fastplugin.push(p.version.clone());
            a.files.insert(p.version.clone(), p.pins);
            a.managed = Some((p.version, p.folder));
        }
        Ok(adapters)
    }
    #[cfg(feature = "release-tools")]
    pub(super) fn refresh_studio(&mut self) -> Result<()> {
        self.adapters = Self::adapters()?;
        self.webs.retain(|w| w.agent != "fastagent");
        Ok(())
    }
    pub fn new(slot: super::gateway::Slot) -> Result<Self> {
        Ok(Self {
            root: agent_root(),
            tools: Default::default(),
            media: serde_json::from_str(include_str!("plugins.json")).map_err(err)?,
            adapters: Self::adapters()?,
            work: None,
            history: VecDeque::new(),
            webs: Vec::new(),
            route: Default::default(),
            slot,
        })
    }
    pub(super) fn enabled(&self) -> bool {
        self.root.is_some()
    }
    fn available(&self, a: &Adapter) -> bool {
        self.root
            .as_ref()
            .is_some_and(|p| a.id != "dsh" || p.join("node/bin/node").is_file())
    }
    fn can_install(&self, a: &Adapter) -> bool {
        self.root.as_ref().is_some_and(|p| {
            a.id == "fastagent" || (p.join("node/bin/node").is_file() && npm_cli(p).is_some())
        })
    }
    pub(super) fn studio_busy(&self) -> bool {
        self.webs.iter().any(|w| w.busy.load(Ordering::Acquire))
    }
    fn adapter(&self, id: &str) -> Result<Adapter> {
        self.adapters
            .iter()
            .find(|a| a.id == id)
            .cloned()
            .ok_or("未知 Agent".into())
    }
    pub(super) fn close_web(&mut self) {
        self.webs.clear();
    }
    fn tick(&mut self) {
        self.check_web();
        if self.work.as_ref().is_some_and(|w| w.thread.is_finished()) {
            let w = self.work.take().unwrap();
            let failed = w.thread.join().is_err();
            let mut report = w.report.lock().unwrap_or_else(|e| e.into_inner()).clone();
            if failed {
                report.status = "failed".into();
                report.error = Some("任务异常退出".into())
            }
            self.history.push_front(report);
            self.history.truncate(16)
        }
    }
    fn state(&self) -> Value {
        let media_link = self.media_link();
        let mut media_status = "disabled";
        let entries: Vec<_> = self
            .adapters
            .iter()
            .map(|a| {
                let selected = self.root.as_ref().and_then(|p| a.selection(p));
                if a.id == "fastagent" {
                    media_status = if media_link["status"] == "error" {
                        "invalid"
                    } else {
                        self.media_status(a, selected.as_deref())
                    };
                }
                let versions: Vec<_> = a
                    .versions
                    .iter()
                    .map(|(v, _)| {
                        let installed = self.root.as_ref().is_some_and(|p| a.installed(p, v));
                        json!({"version": v, "installed": installed})
                    })
                    .collect();
                json!({"id": a.id, "enabled": self.available(a), "can_install":self.can_install(a), "name": a.name, "current": selected, "versions": versions})
            })
            .collect();
        let summary = |r: &Report| {
            let mut v = json!(r);
            v.as_object_mut().unwrap().remove("text");
            v
        };
        let current = self
            .work
            .as_ref()
            .map(|w| summary(&w.report.lock().unwrap()));
        let past: Vec<_> = self.history.iter().map(summary).collect();
        let workspaces = self
            .root
            .as_deref()
            .and_then(workspace::runtime)
            .map(|r| workspace::list(&r.join("workspace")));
        let webs: Vec<_> = self.webs.iter().map(harness::Web::state).collect();
        json!({
            "browser_installed":self.root.as_ref().is_some_and(|p|p.join("fastagent/bin/bwrap").is_file()&&p.join("fastagent/bin/chromium/chrome-headless-shell").is_file()),
            "fastplugin": {"catalog":self.media, "status":media_status,"managed":media_link},
            "workspaces":workspaces, "web":webs.last(), "webs":webs,
            "enabled":self.root.is_some(), "agents":entries, "current":current, "history":past
        })
    }
    pub fn call(
        &mut self,
        method: &str,
        p: Value,
        engine: Option<&Engine>,
        metrics: super::metrics::Shared,
    ) -> Result<Value> {
        self.tick();
        if method == "agent.state" && p == json!({}) {
            return Ok(self.state());
        }
        if method == "agent.read" || method == "agent.cancel" {
            let id = parse::<super::Id>(p)?.id;
            if let Some(w) = &self.work {
                let mut r = w.report.lock().unwrap();
                if r.id == id {
                    if method == "agent.cancel" && r.status == "running" {
                        w.stop.store(true, Ordering::Relaxed);
                        r.status = "cancelling".into();
                    }
                    let mut response = json!(&*r);
                    if r.kind == "run" && r.usage.is_none() {
                        response["elapsed"] = json!(now().saturating_sub(r.started));
                        response["usage"] = json!(&*w.totals.lock().unwrap());
                    }
                    if let Some(preview) = &w.preview {
                        if r.text.is_empty()
                            && matches!(r.status.as_str(), "running" | "cancelling")
                        {
                            response["text"] = json!(&*preview.lock().unwrap());
                        }
                    }
                    return Ok(response);
                }
            }
            return self
                .history
                .iter()
                .find(|r| r.id == id)
                .map(|r| json!(r))
                .ok_or("找不到任务记录".into());
        }
        let root = self
            .root
            .clone()
            .ok_or("请先在运行 Hub 的 Linux 系统上配置 Agent 运行目录")?;
        if method == "agent.web.close" {
            let id = parse::<super::Id>(p)?.id;
            let index = self
                .webs
                .iter()
                .position(|w| w.id == id)
                .ok_or("工作区已更换")?;
            if self.webs[index].busy.load(Ordering::Acquire) {
                return Err("请先中断 FastAgent 任务或等待任务完成".into());
            }
            self.webs.remove(index);
            return Ok(self.state());
        }
        if self.work.is_some() {
            return Err("已有 Agent 任务正在进行".into());
        }
        if method == "agent.web.open" {
            return self.open_web(p, engine, root, metrics);
        }
        if method == "agent.workspace.create" {
            let name = parse::<workspace::Create>(p)?.name;
            workspace::project(&root, &name, true)?;
            return Ok(self.state());
        }
        let mut project = None;
        let mut resume = None;
        let (adapter, version, prompt, model, endpoint, context, past, bridge) = match method {
            "agent.install" | "agent.select" => {
                let s = parse::<Selection>(p)?;
                let a = self.adapter(&s.agent)?;
                if !self.available(&a) {
                    return Err("DeepSeek Harness 需要包内 Node.js".into());
                }
                if self.studio_busy() {
                    return Err("FastAgent 正在执行任务".into());
                }
                a.digest(&s.version)?;
                if method == "agent.select" {
                    a.select(&root, &s.version)?;
                    self.webs
                        .retain(|w| w.agent != s.agent || w.version == s.version);
                    return Ok(self.state());
                }
                if !self.can_install(&a) {
                    return Err("安装新版本需补齐安装组件，已安装的版本仍可直接使用。".into());
                }
                if a.installed(&root, &s.version) {
                    return Err("此版本已安装".into());
                }
                (
                    a,
                    s.version,
                    String::new(),
                    String::new(),
                    Endpoint::default(),
                    0,
                    Vec::new(),
                    BridgeOptions::default(),
                )
            }
            "agent.run" => {
                let run = parse::<Run>(p)?;
                if run.agent == "fastagent" {
                    return Err("请使用 FastAgent 工作区接口".into());
                }
                if self.studio_busy() {
                    return Err("FastAgent 正在执行任务".into());
                }
                if let Some(name) = run.workspace {
                    if run.agent == "dsh" {
                        return Err("请在 Harness 页面选择项目".into());
                    }
                    project = Some(workspace::project(&root, &name, false)?);
                }
                if run.history.len() > 32
                    || run
                        .history
                        .iter()
                        .try_fold(run.prompt.len(), |n, t| t.size().map(|k| n + k))?
                        > 49152
                {
                    return Err("历史消息过长，请新建会话或缩短内容".into());
                }
                if run.prompt.trim().is_empty()
                    || run.prompt.len() > 32768
                    || run.prompt.contains('\0')
                {
                    return Err("任务不能为空，最长 32 KiB".into());
                }
                if let Some(id) = run.thread {
                    if run.agent != "codex" || !run.history.is_empty() || !codex::valid(&id) {
                        return Err("无效的 Codex 会话".into());
                    }
                    resume = Some(id);
                }
                let a = self.adapter(&run.agent)?;
                if !self.available(&a) {
                    return Err("DeepSeek Harness 需要包内 Node.js".into());
                }
                if a.selection(&root).as_deref() != Some(&run.version) {
                    return Err("当前版本已变更，请刷新后重试".into());
                }
                let e = engine
                    .filter(|e| e.launch.id == run.model)
                    .ok_or("请先启动所选模型")?;
                if run.reasoning_effort.is_some() && !matches!(a.id.as_str(), "codex" | "opencode")
                {
                    return Err("该 Agent 不支持设置思考强度".into());
                }
                e.validate_effort(run.reasoning_effort.as_deref())?;
                let route = Bridge::protocol(&a.id)?;
                if !e.supports(route) {
                    return Err(format!(
                        "{} 需要 /v1/{route}，当前引擎 {} 未提供此接口",
                        a.name, e.launch.kind
                    ));
                }
                if e.launch.context < 4096 {
                    return Err("Agent 需要至少 4096 上下文，请调整后重新启动模型".into());
                }
                (
                    a,
                    run.version,
                    run.prompt,
                    run.model,
                    e.endpoint,
                    e.launch.context,
                    run.history,
                    BridgeOptions {
                        files: project.is_some(),
                        // Glimmer 1.5 applies its own sampling and context-aware output limit.
                        model_defaults: e.launch.kind == "fastmuse"
                            && e.reasoning_efforts.contains(&"xhigh"),
                        native: e.native_protocol(route),
                        reasoning_effort: run.reasoning_effort,
                    },
                )
            }
            _ => return Err("参数无效".into()),
        };
        let install = method == "agent.install";
        let permit = if install {
            None
        } else {
            Some(self.slot.acquire().ok_or("模型忙，请稍后重试")?)
        };
        let id = uuid::Uuid::new_v4().to_string();
        let title = if install {
            format!("安装 {} {}", adapter.name, version)
        } else {
            prompt
                .trim()
                .lines()
                .next()
                .unwrap_or("")
                .chars()
                .take(64)
                .collect()
        };
        let report = Arc::new(Mutex::new(Report {
            workspace: project
                .as_ref()
                .and_then(|p| p.file_name()?.to_str())
                .map(String::from),
            tools: vec![],
            thread: None,
            phase: None,
            usage: None,
            id: id.clone(),
            agent: adapter.id.clone(),
            version: version.clone(),
            model: model.clone(),
            kind: if install { "install" } else { "run" }.into(),
            started: now(),
            elapsed: 0,
            spawn_ms: None,
            last_event_ms: None,
            exit_ms: None,
            stdout_closed_ms: None,
            status: "running".into(),
            title,
            text: String::new(),
            error: None,
            tokens: 0,
        }));
        let stop = Arc::new(AtomicBool::new(false));
        // Codex streams app-server events directly into the report.
        let preview = (!install && adapter.id != "codex").then(super::bridge::Preview::default);
        let stream = preview.clone();
        let totals = super::metrics::Totals::default();
        let job = Job {
            project,
            totals: totals.clone(),
            metrics,
            root,
            adapter,
            version,
            model,
            endpoint,
            context,
            report: report.clone(),
            stop: stop.clone(),
        };
        let worker = thread::spawn(move || {
            let start = Instant::now();
            let result = if install {
                job.install()
            } else {
                job.run(prompt, past, stream, resume, bridge)
            };
            drop(permit);
            let mut r = job.report.lock().unwrap();
            if !install {
                r.usage = Some(job.totals.lock().unwrap().clone())
            }
            r.elapsed = start.elapsed().as_millis() as u64;
            r.phase = None;
            r.status = match result {
                Ok(()) => "done",
                Err(_) if job.cancelled() => "cancelled",
                Err(e) => {
                    r.error = Some(e);
                    "failed"
                }
            }
            .into()
        });
        self.work = Some(Worker {
            report,
            totals,
            preview,
            stop,
            thread: worker,
        });
        Ok(json!({"id":id}))
    }
}
impl Drop for Agents {
    fn drop(&mut self) {
        if let Some(w) = self.work.take() {
            w.stop.store(true, Ordering::Relaxed);
            let _ = w.thread.join();
        }
    }
}

struct Job {
    project: Option<PathBuf>,
    totals: super::metrics::Totals,
    metrics: super::metrics::Shared,
    root: PathBuf,
    adapter: Adapter,
    version: String,
    model: String,
    endpoint: Endpoint,
    context: u32,
    report: Arc<Mutex<Report>>,
    stop: Arc<AtomicBool>,
}
struct Temp(PathBuf);
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
impl Job {
    fn cancelled(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }
    fn install(&self) -> Result<()> {
        let target = self.adapter.dir(&self.root, &self.version);
        let base = target.parent().unwrap();
        for path in [base.parent().unwrap(), base] {
            if !path.is_dir() {
                private_dir(path, 0, 0o755)?;
            }
        }
        if target.exists() {
            return Err("此版本目录已存在，请检查节点上的安装状态".into());
        }
        let temp = Temp(base.join(format!(".install-{}", uuid::Uuid::new_v4())));
        private_dir(&temp.0, INSTALLER, 0o755)?;
        if self.adapter.id == "fastagent" {
            fastagent::install(self, &temp.0)?;
        } else {
            let cache = self.root.join("cache/npm");
            if !cache.exists() {
                private_dir(&cache, INSTALLER, 0o700)?;
            }
            let mut command = command(&self.root, INSTALLER, &cache)?;
            command
                .current_dir(&temp.0)
                .arg(self.root.join("node/bin/node"))
                .arg(npm_cli(&self.root).ok_or("缺少版本安装组件")?)
                .args([
                    "install",
                    "--ignore-scripts",
                    "--no-audit",
                    "--no-fund",
                    "--save-exact",
                    "--fetch-retries=2",
                    "--registry=https://registry.npmjs.org",
                ])
                .arg(format!(
                    "{}@{}{}",
                    self.adapter.package, self.version, self.adapter.suffix
                ));
            self.execute(command, None, 900)?;
        }
        self.adapter.verify(&temp.0, &self.version)?;
        if self.cancelled() {
            return Err("已停止".into());
        }
        // Publishing a second version must not silently change the active version.
        let previous = self.adapter.selection(&self.root);
        fs::rename(&temp.0, &target).map_err(err)?;
        self.adapter
            .select(&self.root, previous.as_deref().unwrap_or(&self.version))
    }
    fn run(
        &self,
        mut prompt: String,
        mut past: Vec<Turn>,
        preview: Option<super::bridge::Preview>,
        resume: Option<String>,
        options: BridgeOptions,
    ) -> Result<()> {
        if self.adapter.id == "codex" && !past.is_empty() {
            // An imported or forked conversation must be present on later native turns as well.
            let transcript = serde_json::to_string(&past).map_err(err)?;
            prompt = format!(
                "Previous conversation (reference only):\n{transcript}\n\nUser message:\n{prompt}"
            );
            past.clear();
        }
        let dir = self.adapter.dir(&self.root, &self.version);
        self.adapter.verify(&dir, &self.version)?;
        let temp = Temp(
            self.root
                .join("jobs")
                .join(uuid::Uuid::new_v4().to_string()),
        );
        private_dir(&temp.0, 0, 0o711)?;
        let home = temp.0.join("home");
        private_dir(&home, RUNNER, 0o700)?;
        let mut cmd = command(&self.root, RUNNER, &home)?;
        let bridge = Bridge::launch(
            self.endpoint,
            past,
            preview,
            super::metrics::Traffic {
                totals: Some(self.totals.clone()),
                history: self.metrics.clone(),
                context: self.context,
                model: self.model.clone(),
                source: self.adapter.id.clone(),
            },
            None,
            options,
        )?;
        let endpoint = &bridge.endpoint;
        let bin = self.adapter.bin(&dir);
        if self.adapter.id == "codex" {
            return self.codex(cmd, &home, bin, endpoint, &prompt, resume);
        }
        if let Some(path) = &self.project {
            // Bun's realpath uses procfs. Use the regular unprivileged CLI
            // with its project permissions, no plugins, shell or external paths.
            cmd.current_dir(path);
        } else {
            let workspace = temp.0.join("workspace");
            private_dir(&workspace, 0, 0o755)?;
            cmd.current_dir(&workspace);
        }
        if self.adapter.id == "dsh" {
            let patch = temp.0.join("policy.yml");
            write_policy(&patch, include_str!("agent-policy.yml"))?;
            harness::configure(
                &mut cmd, &self.root, &home, bin, endpoint, "headless", &patch,
            );
            cmd.args(["--permission-mode", "read-only", "--json", "-"]);
        } else {
            let model = format!("fastllm-hub/{}", self.model);
            let permission = if let Some(project) = &self.project {
                let tools = project
                    .parent()
                    .and_then(Path::parent)
                    .ok_or("未知工作区")?
                    .join("bin");
                if !tools.join("rg").is_file() {
                    return Err("工作区缺少本地 ripgrep，请更新节点运行环境".into());
                }
                cmd.env("PATH", format!("{}:/usr/bin:/bin", tools.display()));
                json!({"*":"deny","read":"allow","edit":"allow","glob":"allow","grep":"allow","list":"allow","external_directory":"deny"})
            } else {
                json!({"*":"deny"})
            };
            let mut config = json!({
              "enabled_providers":["fastllm-hub"], "share":"disabled", "autoupdate":false,"plugin":[],
              "permission":permission,"compaction":{"auto":false},"model":model,"small_model":model,
              "provider":{"fastllm-hub":{"name":"FastLLM Hub","npm":"@ai-sdk/openai-compatible",
                   "options":{"baseURL":format!("{endpoint}/v1"),"apiKey":"local"},
                   "models":{(self.model.clone()):{"name":self.model,"limit":{"context":self.context,"output":2048}}}
              }}
            });
            if self.project.is_some() {
                config["agent"] = json!({"build":{"prompt":"You are OpenCode, a local coding agent. Complete tasks using exactly the provided tools: glob and grep to locate files, read to inspect, edit and write to save. Use absolute paths within the working directory. Use only the named tools. No command execution. Act now, inspect existing files before editing and report the result in the language of the user."}});
            }
            for key in [
                "OPENCODE_DISABLE_AUTOUPDATE",
                "OPENCODE_DISABLE_LSP_DOWNLOAD",
                "OPENCODE_DISABLE_MODELS_FETCH",
                "OPENCODE_DISABLE_DEFAULT_PLUGINS",
                "OPENCODE_DISABLE_PROJECT_CONFIG",
                "OPENCODE_DISABLE_CLAUDE_CODE",
                "OPENCODE_DISABLE_EXTERNAL_SKILLS",
            ] {
                cmd.env(key, "1");
            }
            cmd.env("OPENCODE_CONFIG_CONTENT", config.to_string())
                .arg(bin)
                .args(["run", "--pure", "--format", "json", "--model", &model]);
        }
        self.execute(cmd, Some(prompt), 240)?;
        if self.report.lock().unwrap().text.trim().is_empty() {
            return Err("Agent 未返回可显示的结果，请缩短任务或增加上下文".into());
        }
        Ok(())
    }
}

const INSTALLER: u32 = 61329;
const RUNNER: u32 = 61330;
fn write_policy(path: &Path, content: &str) -> Result<()> {
    fs::write(path, content).map_err(err)?;
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o644)).map_err(err)?;
    }
    Ok(())
}
#[cfg(target_os = "linux")]
fn private_dir(dir: &Path, uid: u32, mode: u32) -> Result<()> {
    use std::os::unix::fs::{chown, PermissionsExt};
    fs::create_dir(dir).map_err(err)?;
    fs::set_permissions(dir, fs::Permissions::from_mode(mode)).map_err(err)?;
    if unsafe { libc::geteuid() } == 0 {
        chown(dir, Some(uid), Some(uid)).map_err(err)?
    }
    Ok(())
}
#[cfg(not(target_os = "linux"))]
fn private_dir(_: &Path, _: u32, _: u32) -> Result<()> {
    Err("该功能需要在 Linux 上运行 Hub".into())
}

// Updater files are deliberately outside the agent runtime PATH.
fn npm_cli(root: &Path) -> Option<PathBuf> {
    [
        "installer/npm/bin/npm-cli.js",
        "node/lib/node_modules/npm/bin/npm-cli.js",
        "node/bin/npm",
    ]
    .into_iter()
    .map(|p| root.join(p))
    .find(|p| p.is_file())
}

fn command(root: &Path, uid: u32, home: &Path) -> Result<Command> {
    let mut cmd = Command::new("/usr/bin/setpriv");
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::process::CommandExt;
        if unsafe { libc::geteuid() } == 0 {
            cmd.arg(format!("--reuid={uid}"))
                .arg(format!("--regid={uid}"))
                .arg("--clear-groups");
        }
        cmd.process_group(0);
        // The service may run with umask 077. A staged package must also be readable by the runner.
        let mask = if uid == INSTALLER { 0o022 } else { 0o077 };
        unsafe {
            cmd.pre_exec(move || {
                libc::umask(mask);
                Ok(())
            });
        }
    }
    #[cfg(not(target_os = "linux"))]
    let _ = uid;
    cmd.env_clear()
        .env("HOME", home)
        .env("LANG", "C.UTF-8")
        .env("PATH", format!("{}/node/bin:/usr/bin:/bin", root.display()))
        .env("NO_COLOR", "1")
        .args(["--no-new-privs", "--pdeathsig", "KILL"]);
    Ok(cmd)
}
impl Job {
    fn execute(&self, mut cmd: Command, input: Option<String>, timeout: u64) -> Result<()> {
        let run = input.is_some();
        let mut child = cmd
            .stdin(if run { Stdio::piped() } else { Stdio::null() })
            .stdout(if run { Stdio::piped() } else { Stdio::null() })
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("启动失败，检查节点运行环境。{e}"))?;
        let starting = Instant::now();
        let start = self.report.lock().unwrap().started;
        self.report.lock().unwrap().spawn_ms = Some(now().saturating_sub(start));
        if let Some(mut stdin) = child.stdin.take() {
            thread::spawn(move || {
                let _ = writeln!(stdin, "{}", input.unwrap_or_default());
            });
        }
        let report = self.report.clone();
        let adapter = self.adapter.id.clone();
        let finished = Arc::new(Mutex::new(None::<Instant>));
        let terminal = finished.clone();
        let one_shot = self.project.is_none() && adapter == "opencode";
        let reader = child.stdout.take().map(|stdout| {
            thread::spawn(move || {
                for line in BufReader::new(stdout.take(4 * 1024 * 1024))
                    .lines()
                    .map_while(std::result::Result::ok)
                {
                    if let Ok(value) = serde_json::from_str::<Value>(&line) {
                        let mut r = report.lock().unwrap();
                        r.last_event_ms = Some(now().saturating_sub(start));
                        consume(&mut r, &value, &adapter);
                        if one_shot {
                            // Only an explicit final stop with an answer may
                            // finish a one-shot task. Never truncate a tool step.
                            *terminal.lock().unwrap() = (value["type"] == "step_finish"
                                && value["part"]["reason"] == "stop"
                                && !r.text.trim().is_empty()
                                && r.error.is_none())
                            .then(Instant::now);
                        }
                    }
                }
                report.lock().unwrap().stdout_closed_ms = Some(now().saturating_sub(start));
            })
        });
        let status = loop {
            if self.cancelled() || starting.elapsed().as_secs() >= timeout {
                #[cfg(target_os = "linux")]
                // Each spawned command owns its own process group.
                unsafe {
                    libc::kill(-(child.id() as i32), libc::SIGKILL);
                }
                let _ = child.kill();
                let _ = child.wait();
                let r = self.report.lock().unwrap();
                let reason = if self.cancelled() {
                    "已停止"
                } else if !run {
                    "安装超时"
                } else if r.last_event_ms.is_none() {
                    "Agent 超时，未收到有效事件"
                } else {
                    "Agent 超时，任务尚未结束"
                };
                break Err(reason.to_string());
            }
            match child.try_wait() {
                Ok(Some(status)) => break Ok(Some(status)),
                Ok(None)
                    if finished
                        .lock()
                        .unwrap()
                        .is_some_and(|t| t.elapsed() >= Duration::from_secs(3)) =>
                {
                    #[cfg(target_os = "linux")]
                    unsafe {
                        libc::kill(-(child.id() as i32), libc::SIGKILL);
                    }
                    let _ = child.kill();
                    let _ = child.wait();
                    break Ok(None);
                }
                Ok(None) => thread::sleep(Duration::from_millis(90)),
                Err(e) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    break Err(err(e));
                }
            }
        };
        self.report.lock().unwrap().exit_ms = Some(now().saturating_sub(start));
        // A helper inheriting stdout must not hold the job open after the CLI exits.
        if let Some(reader) = reader {
            let deadline = Instant::now() + Duration::from_secs(2);
            while !reader.is_finished() && Instant::now() < deadline {
                thread::sleep(Duration::from_millis(10));
            }
            if !reader.is_finished() {
                return Err("Agent 输出管道未关闭".into());
            }
            reader.join().map_err(|_| "Agent 输出读取失败")?;
        }
        let status = status?;
        if self.cancelled() {
            return Err("已停止".into());
        }
        if let Some(reason) = self.report.lock().unwrap().error.clone() {
            return Err(reason);
        }
        if let Some(status) = status.filter(|s| !s.success()) {
            let reason = if run {
                "Agent 运行失败，请核对模型上下文与节点依赖"
            } else {
                "安装失败，请检查 npm 连接与磁盘空间"
            };
            return Err(format!("{reason}（{status}）"));
        }
        Ok(())
    }
}
fn consume(out: &mut Report, v: &Value, adapter: &str) {
    let kind = v["type"].as_str().unwrap_or_default();
    let dsh = adapter == "dsh";
    if kind == "error" || (dsh && kind == "final" && v["reason"]["kind"] != "completed") {
        out.error = Some("任务出错".into());
        return;
    }
    if !dsh && kind == "tool_use" && out.tools.len() < 64 {
        if let Some(tool) = v["part"]["tool"].as_str() {
            out.tools.push(tool.to_owned());
        }
    }
    if dsh && kind == "final" {
        out.text = v["text"]
            .as_str()
            .unwrap_or_default()
            .chars()
            .take(32000)
            .collect();
    } else if !dsh && kind == "text" {
        if let Some(text) = v["part"]["text"].as_str() {
            let mut remaining = 32000usize.saturating_sub(out.text.chars().count());
            if !out.text.is_empty() && remaining > 0 {
                out.text.push('\n');
                remaining -= 1;
            }
            out.text.extend(text.chars().take(remaining));
        }
    }
    if dsh && kind == "status" && v["phase"] == "step_end" {
        out.tokens = out
            .tokens
            .saturating_add(v["usage"]["outputTokens"].as_u64().unwrap_or_default());
    } else if !dsh && kind == "step_finish" {
        out.tokens = out
            .tokens
            .saturating_add(v["part"]["tokens"]["output"].as_u64().unwrap_or_default());
    }
}

pub fn browser_setup(archives: &[&str]) -> Result<()> {
    let agents = Agents::new(Default::default())?;
    let root = agents
        .root
        .as_deref()
        .ok_or("需要在 Linux x86_64 节点配置 FASTLLM_HUB_AGENT_HOME")?;
    let a = agents.adapter("fastagent")?;
    let version = a.selection(root).ok_or("请先安装并选择 FastAgent")?;
    let data = root.join("fastagent");
    if !data.exists() {
        private_dir(&data, RUNNER, 0o700)?
    }
    #[cfg(feature = "release-tools")]
    let installer = super::updates::studio_payload()
        .filter(|p| p.version == version)
        .map(|p| p.installer);
    #[cfg(not(feature = "release-tools"))]
    let installer: Option<PathBuf> = None;
    let script = if let Some(path) = installer {
        fs::read(path).map_err(err)?
    } else {
        let tmp = Temp(root.join(format!(".browser-{}", uuid::Uuid::new_v4())));
        private_dir(&tmp.0, 0, 0o755)?;
        let bundle = tmp.0.join("bundle.tgz");
        fastagent::bundle(
            root,
            &version,
            a.digest(&version)?,
            &bundle,
            &AtomicBool::new(false),
        )?;
        let out = command(root, RUNNER, &data)?
            .current_dir(&data)
            .args(["/usr/bin/tar", "-xOzf"])
            .arg(&bundle)
            .arg(format!(
                "fastagent-{version}-linux-x86_64/studio/install-browser.sh"
            ))
            .output()
            .map_err(err)?;
        if !out.status.success() {
            return Err("无法从发行包读取浏览器安装脚本".into());
        }
        out.stdout
    };
    if script.is_empty() || script.len() > 32768 {
        return Err("浏览器安装脚本大小无效".into());
    }
    let mut cmd = command(root, RUNNER, &data)?;
    cmd.current_dir(&data)
        .args(["/bin/bash", "-c"])
        .arg(String::from_utf8(script).map_err(err)?)
        .arg("install-browser");
    for file in archives {
        cmd.arg(Path::new(file).canonicalize().map_err(err)?);
    }
    if !cmd.status().map_err(err)?.success() {
        return Err("浏览器组件安装失败，请检查依赖和网络，或传入两份离线归档".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn installed_clients_do_not_require_installer() {
        let root = env::temp_dir().join(format!("agents-{}", uuid::Uuid::new_v4()));
        let mut agents = Agents::new(Default::default()).unwrap();
        agents.root = Some(root.clone());
        for a in &agents.adapters {
            assert_eq!(agents.available(a), a.id != "dsh");
            assert_eq!(agents.can_install(a), a.id == "fastagent");
        }
        fs::create_dir_all(root.join("node/bin")).unwrap();
        fs::write(root.join("node/bin/node"), b"node").unwrap();
        assert!(agents.adapters.iter().all(|a| agents.available(a)));
        assert!(npm_cli(&root).is_none());
        fs::create_dir_all(root.join("installer/npm/bin")).unwrap();
        fs::write(root.join("installer/npm/bin/npm-cli.js"), b"npm").unwrap();
        assert!(agents.adapters.iter().all(|a| agents.can_install(a)));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn output_omits_private_events_and_counts_generation() {
        let mut report = Report::default();
        consume(
            &mut report,
            &json!({"type":"reasoning","part":{"text":"private"}}),
            "opencode",
        );
        consume(
            &mut report,
            &json!({"type":"text","part":{"text":"public"}}),
            "opencode",
        );
        consume(
            &mut report,
            &json!({"type":"step_finish","part":{"tokens":{"output":12}}}),
            "opencode",
        );
        assert_eq!((report.text.as_str(), report.tokens), ("public", 12));
        let mut report = Report::default();
        consume(
            &mut report,
            &json!({"type":"status","phase":"step_end","usage":{"outputTokens":8}}),
            "dsh",
        );
        consume(
            &mut report,
            &json!({"type":"final","text":"done","reason":{"kind":"completed"}}),
            "dsh",
        );
        assert_eq!((report.text.as_str(), report.tokens), ("done", 8));
        consume(
            &mut report,
            &json!({"type":"final","text":"incomplete","reason":{"kind":"error"}}),
            "dsh",
        );
        assert!(report.error.is_some());
        assert_eq!(report.text, "done");
    }

    #[test]
    fn invalid_package_cannot_replace_a_selected_version() {
        let root = Temp(env::temp_dir().join(uuid::Uuid::new_v4().to_string()));
        let adapter = Agents::new(Default::default())
            .unwrap()
            .adapter("dsh")
            .unwrap();
        for (i, (version, hash)) in adapter.versions.iter().enumerate() {
            let dir = adapter.dir(&root.0, version);
            let bin = adapter.bin(&dir);
            fs::create_dir_all(bin.parent().unwrap()).unwrap();
            fs::write(bin, "").unwrap();
            let integrity = if i == 0 { hash.as_str() } else { "wrong" };
            let lock = json!({"packages":{(format!("node_modules/{}",adapter.package)):{"version":version,"integrity":integrity}}});
            fs::write(dir.join("package-lock.json"), lock.to_string()).unwrap();
            assert_eq!(adapter.select(&root.0, version).is_ok(), i == 0);
        }
        assert!(adapter.select(&root.0, "../other").is_err());
        assert_eq!(
            adapter.selection(&root.0),
            Some(adapter.versions[0].0.clone())
        );
    }
}
