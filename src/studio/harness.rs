//! Supervise the official dsh Web frontend. Its private login never reaches
//! the renderer. Only a random, process-scoped mount is returned to FastLLM Hub.
use super::*;
use crate::studio::{
    engine::client,
    metrics::{Shared, Traffic},
    surface::{Route, Target},
};
use std::process::Child;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Open {
    version: String,
    model: String,
}

pub(super) struct Web {
    pub id: String,
    pub(super) version: String,
    model: String,
    child: Child,
    route: Route,
    started: Instant,
    active: Arc<AtomicBool>,
    _bridge: Bridge,
    _session: Temp,
}
impl Web {
    pub fn state(&self) -> Value {
        let path = self
            .route
            .0
            .lock()
            .unwrap()
            .as_ref()
            .map(|t| format!("{}/", t.prefix));
        json!({"id":self.id,"version":self.version,"model":self.model,"path":path})
    }
    fn alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
            && (self.started.elapsed().as_secs() < 60 || self.route.0.lock().unwrap().is_some())
    }
}
impl Drop for Web {
    fn drop(&mut self) {
        self.active.store(false, Ordering::Release);
        self.route.0.lock().unwrap().take();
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
        if self.web.as_mut().is_some_and(|w| !w.alive()) {
            self.close_web()
        }
    }
    pub(super) fn open_web(
        &mut self,
        p: Value,
        engine: Option<&Engine>,
        root: PathBuf,
        metrics: Shared,
    ) -> Result<Value> {
        let open = parse::<Open>(p)?;
        let a = self.adapter("dsh")?;
        if a.selection(&root).as_ref() != Some(&open.version) {
            return Err("请先安装并选择 Harness 版本".into());
        }
        let e = engine
            .filter(|e| e.launch.id == open.model)
            .ok_or("请先启动所选模型")?;
        if !e.supports("messages") || e.launch.context < 4096 {
            return Err("Harness 需要支持 Messages 且上下文至少为 4096 的模型".into());
        }
        if let Some(w) = &self.web {
            if w.version == open.version && w.model == open.model {
                return Ok(w.state());
            }
            return Err("请先停止原有 Harness 工作区".into());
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
            e.port,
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
            runtime.is_some(),
            e.native_protocol("messages"),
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
        let target = Arc::downgrade(&self.route.0);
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
            id,
            child,
            version: open.version,
            model: open.model,
            started: Instant::now(),
            route: self.route.clone(),
            active,
            _bridge: bridge,
            _session: session,
        };
        let result = web.state();
        self.web = Some(web);
        Ok(result)
    }
}
