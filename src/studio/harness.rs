//! Supervise the official dsh Web frontend. Its private login never reaches
//! the renderer. Only a random, process-scoped mount is returned to FastLLM Hub.
use super::*;
use crate::studio::{
    engine::client,
    metrics::{Shared, Traffic},
    surface::{Mount, Target},
};
use std::process::Child;

// Only the node administrator can opt in. No paths, commands or tokens from
// the HTTP request, the model or an Agent workspace enter this configuration.
pub(super) fn fastplugin_paths(root: &Path) -> Result<[(&'static str, PathBuf); 3]> {
    let config = env::var_os("FASTPLUGIN_CONFIG").ok_or("未配置 FastPlugin")?;
    let cli = env::var_os("FASTPLUGIN_CLI").ok_or("FASTPLUGIN_CLI is required")?;
    let node = env::var_os("FASTPLUGIN_NODE")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("node/bin/node"));
    let paths = [
        ("FASTPLUGIN_CONFIG", PathBuf::from(config)),
        ("FASTPLUGIN_CLI", PathBuf::from(cli)),
        ("FASTPLUGIN_NODE", node),
    ];
    for (k, p) in &paths {
        if !p.is_absolute() || !p.is_file() {
            return Err(format!(
                "{k} must point to an installed file (absolute path)"
            ));
        }
    }
    Ok(paths)
}

impl Agents {
    pub(super) fn media_status(&self, agent: &Adapter, selected: Option<&str>) -> &'static str {
        if !self.has_media() {
            return "disabled";
        }
        let Some(root) = self.root.as_ref() else {
            return "no_host";
        };
        let Some(version) = selected else {
            return "no_agent";
        };
        if !agent.supports_media(version) {
            return "upgrade";
        }
        if self.media_paths(root).is_err() {
            return "invalid";
        }
        "configured"
    }

    // Probe only during explicit node diagnostics. Run as the same account as
    // Studio, never as the Hub service account, and expose only known tool names.
    pub(in crate::studio) fn media_probe(&self) -> Option<Result<(Command, Vec<String>)>> {
        if !self.has_media() {
            return None;
        }
        Some(self.media_command())
    }

    fn media_command(&self) -> Result<(Command, Vec<String>)> {
        let root = self
            .root
            .as_ref()
            .ok_or("请在 Linux 节点配置 Agent 运行目录")?;
        let agent = self.adapter("fastagent")?;
        let selected = agent.selection(root).ok_or("尚未安装 FastAgent")?;
        if !agent.supports_media(&selected) {
            return Err(
                "当前 FastAgent 安装包未声明媒体支持，请切换到支持 FastPlugin 的版本".into(),
            );
        }
        let [(_, config), (_, cli), (_, node)] = self.media_paths(root)?;
        let mut cmd = command(root, RUNNER, &root.join("fastagent"))?;
        cmd.current_dir(root)
            .arg(node)
            .arg(cli)
            .arg("tools")
            .arg("--config")
            .arg(config);
        let tools = self
            .media
            .as_array()
            .into_iter()
            .flatten()
            .flat_map(|m| m["capabilities"].as_array().into_iter().flatten())
            .filter_map(|v| v.as_str().map(|s| s.replace('.', "_")))
            .collect();
        Ok((cmd, tools))
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Open {
    agent: Option<String>,
    version: String,
    model: String,
}

pub(super) struct Web {
    pub agent: String,
    pub busy: Arc<AtomicBool>,
    pub id: String,
    pub(super) version: String,
    model: String,
    child: Child,
    route: Mount,
    started: Instant,
    active: Arc<AtomicBool>,
    _bridge: Bridge,
    _session: Option<Temp>,
}
impl Web {
    pub fn state(&self) -> Value {
        let path = self
            .route
            .lock()
            .unwrap()
            .as_ref()
            .map(|t| format!("{}/", t.prefix));
        json!({"id":self.id,"agent":self.agent,"busy":self.busy.load(Ordering::Acquire),"version":self.version,"model":self.model,"path":path})
    }
    fn alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
            && (self.started.elapsed().as_secs() < 60 || self.route.lock().unwrap().is_some())
    }
}
impl Drop for Web {
    fn drop(&mut self) {
        self.active.store(false, Ordering::Release);
        self.route.lock().unwrap().take();
        if matches!(self.child.try_wait(), Ok(None)) {
            #[cfg(target_os = "linux")]
            unsafe {
                libc::kill(-(self.child.id() as i32), libc::SIGTERM);
            }
            for _ in 0..20 {
                if !matches!(self.child.try_wait(), Ok(None)) {
                    return;
                }
                thread::sleep(Duration::from_millis(20))
            }
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}
fn login(line: &str, prefix: &str) -> Option<Target> {
    let url = line.strip_prefix("dsh web: ")?;
    let (port, token) = url
        .strip_prefix("http://127.0.0.1:")?
        .split_once("/?token=")?;
    let port = port.parse::<u16>().ok().filter(|p| *p > 0)?;
    if token.is_empty()
        || token.len() > 512
        || !token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.~%".contains(&b))
    {
        return None;
    }
    let reply = client(5)
        .get(url)
        .config()
        .http_status_as_error(false)
        .build()
        .call()
        .ok()?;
    if reply.status().as_u16() != 303 {
        return None;
    }
    let cookie = reply
        .headers()
        .get("set-cookie")?
        .to_str()
        .ok()?
        .split(';')
        .next()?
        .to_string();
    if !cookie.starts_with("dsh-auth-") {
        return None;
    }
    Some(Target {
        port,
        prefix: prefix.to_owned(),
        cookie,
        socket: None,
    })
}
pub(super) fn configure(
    cmd: &mut Command,
    root: &Path,
    home: &Path,
    bin: PathBuf,
    endpoint: &str,
    profile: &str,
    patch: &Path,
) {
    cmd.env("DSH_HOME", home.join(".dsh"))
        .env("DEEPSEEK_API_KEY", "local")
        .env("DEEPSEEK_BASE_URL", endpoint)
        .env("DSH_PERMISSION_MODE", "read-only")
        .arg(root.join("node/bin/node"))
        .arg(bin)
        .args(["--profile", profile, "--patch"])
        .arg(patch);
}
impl Agents {
    pub(super) fn check_web(&mut self) {
        self.webs.retain_mut(Web::alive);
    }
    pub(super) fn open_web(
        &mut self,
        p: Value,
        engine: Option<&Engine>,
        root: PathBuf,
        metrics: Shared,
    ) -> Result<Value> {
        let open = parse::<Open>(p)?;
        let agent = open.agent.as_deref().unwrap_or("dsh");
        if let Some(w) = self.webs.iter().find(|w| w.agent == agent) {
            if w.version == open.version && w.model == open.model {
                return Ok(w.state());
            }
            return Err("请先关闭当前 Agent 工作区".into());
        }
        if agent == "fastagent" {
            return self.open_fastagent(root, open.version, open.model, engine, metrics);
        }
        if agent != "dsh" {
            return Err("未知工作区类型".into());
        }
        let a = self.adapter("dsh")?;
        if !self.available(&a) {
            return Err("Harness 需要包内 Node.js".into());
        }
        if a.selection(&root).as_ref() != Some(&open.version) {
            return Err("请先安装并选择 Harness 版本".into());
        }
        let e = engine
            .filter(|e| e.launch.id == open.model)
            .ok_or("请先启动所选模型")?;
        if !e.supports("messages") || e.launch.context < 4096 {
            return Err("Harness 需要支持 Messages 且上下文至少为 4096 的模型".into());
        }
        let dir = a.dir(&root, &open.version);
        a.verify(&dir, &open.version)?;
        let id = uuid::Uuid::new_v4().to_string();
        let prefix = format!("/_dsh/{id}");
        let session = Temp(root.join("jobs").join(&id));
        private_dir(&session.0, 0, 0o711)?;
        let runtime = workspace::runtime(&root);
        let patch = runtime.as_ref().unwrap_or(&session.0).join("web.yml");
        write_policy(
            &patch,
            &format!(
                "{}\n{}\n{}",
                include_str!("agent-policy.yml"),
                include_str!("harness.yml"),
                if runtime.is_some() {
                    include_str!("workspace.yml")
                } else {
                    include_str!("harness-readonly.yml")
                }
            ),
        )?;
        let bridge = Bridge::launch(
            e.endpoint,
            vec![],
            None,
            Traffic {
                totals: None,
                history: metrics,
                context: e.launch.context,
                model: open.model.clone(),
                source: "dsh".into(),
            },
            Some(self.slot.clone()),
            BridgeOptions {
                files: runtime.is_some(),
                native: e.native_protocol("messages"),
                ..Default::default()
            },
        )?;
        let mut cmd = if let Some(dir) = runtime {
            let pkg = Path::new("agents/dsh").join(&open.version);
            if !a.bin(&dir.join(&pkg)).is_file() {
                return Err("请先为此 Harness 版本更新工作区运行环境".into());
            }
            let mut cmd = workspace::isolated(&dir, Path::new("/workspace"));
            cmd.env("DSH_HOME", "/home/.dsh")
                .env("DEEPSEEK_API_KEY", "local")
                .env("DEEPSEEK_BASE_URL", &bridge.endpoint)
                .env("DSH_PERMISSION_MODE", "workspace-write")
                .arg("/bin/node")
                .arg(a.bin(&Path::new("/").join(pkg)))
                .args(["--profile", "web", "--patch", "/web.yml"]);
            cmd
        } else {
            let home = root.join("harness");
            if !home.is_dir() {
                private_dir(&home, RUNNER, 0o700)?
            }
            let workspace = home.join("workspace");
            if !workspace.is_dir() {
                private_dir(&workspace, RUNNER, 0o700)?
            }
            let mut cmd = command(&root, RUNNER, &home)?;
            configure(
                &mut cmd,
                &root,
                &home,
                a.bin(&dir),
                &bridge.endpoint,
                "web",
                &patch,
            );
            cmd.current_dir(&workspace);
            cmd
        };
        let mut child = cmd
            .args(["--no-open", "--host", "127.0.0.1", "--port", "0"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(err)?;
        let out = child.stdout.take().unwrap();
        // Rotate the mount on every launch. A late readiness message cannot
        // accidentally attach an old process to its successor.
        let target = Arc::downgrade(&self.route.dsh);
        let active = Arc::new(AtomicBool::new(true));
        let live = active.clone();
        thread::spawn(move || {
            let mut announced = false;
            for line in BufReader::new(out)
                .lines()
                .map_while(std::result::Result::ok)
            {
                if !announced {
                    if let Some(t) = login(&line, &prefix) {
                        if let Some(route) = target.upgrade() {
                            let mut locked = route.lock().unwrap();
                            if live.load(Ordering::Acquire) {
                                *locked = Some(t)
                            }
                        }
                        announced = true;
                    }
                }
            }
        });
        let web = Web {
            agent: "dsh".into(),
            busy: Default::default(),
            id,
            child,
            version: open.version,
            model: open.model,
            started: Instant::now(),
            route: self.route.dsh.clone(),
            active,
            _bridge: bridge,
            _session: Some(session),
        };
        let result = web.state();
        self.webs.push(web);
        Ok(result)
    }
}

impl Agents {
    fn open_fastagent(
        &mut self,
        root: PathBuf,
        version: String,
        model: String,
        engine: Option<&Engine>,
        metrics: Shared,
    ) -> Result<Value> {
        let a = self.adapter("fastagent")?;
        if a.selection(&root).as_ref() != Some(&version) {
            return Err("请先安装并选择 FastAgent".into());
        }
        let e = engine
            .filter(|e| e.launch.id == model)
            .ok_or("请先启动所选模型")?;
        if !e.supports("messages") || e.launch.context < 4096 {
            return Err("模型需要支持 Messages 或 Chat 且上下文至少为 4096".into());
        }
        // Studio 0.1.2 gained its own isolated loopback fallback for minimal Linux images.
        let fallback = semver::Version::parse(&version)
            .is_ok_and(|v| v >= semver::Version::new(0, 1, 2))
            && Path::new("/usr/bin/python3").is_file();
        if !fallback
            && ![
                "/usr/sbin/ip",
                "/usr/bin/ip",
                "/usr/sbin/ifconfig",
                "/sbin/ip",
            ]
            .iter()
            .any(|p| Path::new(p).is_file())
        {
            return Err("FastAgent 沙箱需要 iproute2 或 net-tools。0.1.2 起也可使用节点已有的 /usr/bin/python3。".into());
        }
        for exe in [
            "/usr/bin/git",
            "/usr/bin/unshare",
            "/usr/bin/mount",
            "/usr/bin/findmnt",
            "/bin/bash",
            "/usr/sbin/chroot",
        ] {
            if !Path::new(exe).is_file() {
                return Err(format!("FastAgent 沙箱缺少 {exe}"));
            }
        }
        let dir = a.dir(&root, &version);
        a.verify(&dir, &version)?;
        let data = root.join("fastagent");
        if !data.exists() {
            private_dir(&data, RUNNER, 0o700)?
        }
        let id = uuid::Uuid::new_v4().to_string();
        let prefix = format!("/_fastagent/{id}");
        let bridge = Bridge::launch(
            e.endpoint,
            vec![],
            None,
            Traffic {
                totals: None,
                history: metrics,
                context: e.launch.context,
                model: model.clone(),
                source: "fastagent".into(),
            },
            Some(self.slot.clone()),
            BridgeOptions {
                files: true,
                native: e.native_protocol("messages"),
                ..Default::default()
            },
        )?;
        let mut cmd = command(&root, RUNNER, &data)?;
        if let Some(rt) = workspace::runtime(&root) {
            cmd.env("FASTAGENT_HUB_PROJECTS", rt.join("workspace"));
        }
        if self.has_media() && a.supports_media(&version) {
            cmd.envs(self.media_paths(&root)?);
        }
        let mut child = cmd
            .current_dir(&data)
            .arg(a.bin(&dir))
            .arg("--hub")
            .env("FASTAGENT_HUB_MODEL", &model)
            .env("FASTAGENT_HUB_INSTANCE", &id)
            .env("FASTAGENT_HUB_CONTEXT", e.launch.context.to_string())
            .env("FASTAGENT_HUB_ENDPOINT", &bridge.endpoint)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(err)?;
        let out = child.stdout.take().unwrap();
        let socket = data.join("runs/hub/http.sock");
        let route = Arc::downgrade(&self.route.fastagent);
        let active = Arc::new(AtomicBool::new(true));
        let live = active.clone();
        let busy = Arc::new(AtomicBool::new(false));
        let running = busy.clone();
        thread::spawn(move || {
            for line in BufReader::new(out)
                .lines()
                .map_while(std::result::Result::ok)
            {
                match line.as_str() {
                    "fastagent ready v1" => {
                        let Some(target) = route.upgrade() else { break };
                        let mut t = target.lock().unwrap();
                        if !live.load(Ordering::Acquire) {
                            break;
                        }
                        *t = Some(Target {
                            port: 0,
                            prefix: prefix.clone(),
                            socket: Some(socket.clone()),
                            cookie: String::new(),
                        });
                    }
                    "fastagent busy 1" => running.store(true, Ordering::Release),
                    "fastagent busy 0" => running.store(false, Ordering::Release),
                    _ => {}
                }
            }
            running.store(false, Ordering::Release);
        });
        let web = Web {
            agent: "fastagent".into(),
            busy,
            child,
            id,
            version,
            model,
            started: Instant::now(),
            route: self.route.fastagent.clone(),
            active,
            _bridge: bridge,
            _session: None,
        };
        let result = web.state();
        self.webs.push(web);
        Ok(result)
    }
}
