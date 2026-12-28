//! Hub-owned, read-only for the Studio runner. Each turn reads a complete
//! snapshot. The caller never receives endpoint credentials.
use super::*;
type Paths = [(&'static str, PathBuf); 3];

macro_rules! bundle {
    ($($file:literal),* $(,)?) => {
        &[$(($file,include_bytes!(concat!("../../vendor/fastplugin/",$file)) as &[u8])),*]
    }
}
const FILES: &[(&str, &[u8])] = bundle![
    "cli.mjs",
    "package.json",
    "profiles/audio.json",
    "profiles/image.json",
    "profiles/video.json",
    "profiles/world.json",
    "runtime/attachments.mjs",
    "runtime/images.mjs",
    "runtime/jobs.mjs",
    "runtime/mcp.mjs",
    "runtime/session.mjs",
    "runtime/videos.mjs",
    "tools/registry.mjs",
    "spec/engine.v1.schema.json",
];

fn private(path: &Path, mode: u32) -> Result<()> {
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::{chown, PermissionsExt};
        if unsafe { libc::geteuid() } == 0 {
            chown(path, None, Some(RUNNER)).map_err(err)?;
        }
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).map_err(err)?;
    }
    #[cfg(not(target_os = "linux"))]
    let _ = (path, mode);
    Ok(())
}
fn put(dir: &Path, name: &str, data: &[u8]) -> Result<()> {
    let tmp = dir.join(uuid::Uuid::new_v4().simple().to_string());
    let mut f = fs::File::create_new(&tmp).map_err(err)?;
    private(&tmp, 0o640)?;
    f.write_all(data).map_err(err)?;
    drop(f);
    fs::rename(tmp, dir.join(name)).map_err(err)
}

struct Bundle {
    dir: Temp,
    node: PathBuf,
}
impl Bundle {
    fn new(root: &Path) -> Result<Self> {
        let node = if let Some(custom) = env::var_os("FASTPLUGIN_NODE") {
            PathBuf::from(custom)
        } else {
            [
                root.join("node/bin/node"),
                PathBuf::from("/usr/bin/node"),
                PathBuf::from("/usr/local/bin/node"),
            ]
            .into_iter()
            .find(|p| p.is_file())
            .ok_or("请安装 Node.js 22.16 或更高版本后重新启动媒体模型。")?
        };
        if !node.is_absolute() || !node.is_file() {
            return Err("Node.js 路径无效。".into());
        }
        let path = root.join(format!(".hub-media-{}", uuid::Uuid::new_v4()));
        private_dir(&path, 0, 0o700)?;
        let dir = Temp(path);
        for folder in ["profiles", "runtime", "spec", "tools"] {
            let p = dir.0.join(folder);
            private_dir(&p, 0, 0o700)?;
            private(&p, 0o750)?;
        }
        for (name, bytes) in FILES {
            put(&dir.0, name, bytes)?
        }
        private(&dir.0, 0o750)?;
        Ok(Self { dir, node })
    }
    fn paths(&self) -> Paths {
        [
            ("FASTPLUGIN_CONFIG", self.dir.0.join("routes.json")),
            ("FASTPLUGIN_CLI", self.dir.0.join("cli.mjs")),
            ("FASTPLUGIN_NODE", self.node.clone()),
        ]
    }
    fn update(&self, routes: &[RouteEntry<'_>]) -> Result<()> {
        let mut engines = vec![];
        let mut allow = vec![];
        for &(engine, ops, port, key) in routes {
            let name = format!("{engine}.key");
            put(&self.dir.0, &name, key.as_bytes())?;
            engines.push(json!({"engine":engine,"endpoint":format!("http://127.0.0.1:{port}"),"tokenFile":self.dir.0.join(name)}));
            allow.extend_from_slice(ops);
        }
        put(
            &self.dir.0,
            "routes.json",
            &serde_json::to_vec(&json!({"engines":engines,"allow":allow})).map_err(err)?,
        )
    }
}
type RouteEntry<'a> = (&'static str, &'static [&'static str], u16, &'a str);
#[derive(Default)]
pub(super) struct Tools {
    bundle: Option<Bundle>,
    check: Option<JoinHandle<Result<Vec<String>>>>,
    names: Vec<String>,
    error: Option<String>,
    reconnect: bool,
    routes_digest: Option<[u8; 32]>,
}
impl Agents {
    pub(super) fn has_media(&self) -> bool {
        self.tools.bundle.is_some() || env::var_os("FASTPLUGIN_CONFIG").is_some()
    }
    pub(super) fn media_paths(&self, root: &Path) -> Result<Paths> {
        if let Some(bundle) = &self.tools.bundle {
            Ok(bundle.paths())
        } else {
            super::harness::fastplugin_paths(root)
        }
    }
    pub(in crate::studio) fn media_link(&self) -> Value {
        let status = if !self.enabled() {
            "no_host"
        } else if env::var_os("FASTPLUGIN_CONFIG").is_some() {
            "external"
        } else if self.tools.error.is_some() {
            "error"
        } else if self.tools.check.is_some() || self.tools.reconnect {
            "checking"
        } else if self.tools.bundle.is_none() {
            "idle"
        } else if let Some(a) = self.adapters.iter().find(|a| a.id == "fastagent") {
            let selected = self.root.as_ref().and_then(|p| a.selection(p));
            self.media_status(a, selected.as_deref())
        } else {
            "no_agent"
        };
        json!({"status":status,"error":self.tools.error,"tools":self.tools.names,"active": self.tools.bundle.is_some()})
    }
    pub(in crate::studio) fn publish_media(&mut self, routes: Vec<RouteEntry<'_>>) {
        // A preconfigured host can have a stricter allow-list. Never widen it.
        if env::var_os("FASTPLUGIN_CONFIG").is_some() {
            return;
        }
        let Some(root) = self.root.as_ref() else {
            return;
        };
        // Include the port and credentials so a restarted service always
        // refreshes the private route files, even with unchanged tool names.
        use sha2::{Digest, Sha256};
        let digest: [u8; 32] =
            Sha256::digest(serde_json::to_vec(&routes).expect("serializable routes")).into();
        if self.tools.routes_digest == Some(digest) && self.tools.error.is_none() {
            self.settle_media();
            return;
        }
        self.tools.routes_digest = Some(digest);
        let had = self.tools.bundle.is_some();
        self.tools.names.clear();
        self.tools.check = None;
        self.tools.error = None;
        if routes.is_empty() {
            self.tools.bundle = None;
        } else {
            let result = (|| -> Result<_> {
                let bundle = match self.tools.bundle.take() {
                    Some(b) => b,
                    None => Bundle::new(root)?,
                };
                bundle.update(&routes)?;
                let [(_, config), (_, cli), (_, node)] = bundle.paths();
                let mut cmd = command(root, RUNNER, root)?;
                cmd.current_dir(root)
                    .arg(node)
                    .arg(cli)
                    .arg("tools")
                    .arg("--config")
                    .arg(config);
                let mut expected = routes
                    .iter()
                    .flat_map(|r| r.1.iter())
                    .map(|op| op.replace('.', "_"))
                    .collect::<Vec<_>>();
                expected.sort();
                let check = thread::spawn(move || {
                    let output = crate::studio::planner::run(&mut cmd, None).map_err(|_| {
                        "FastAgent 无法加载媒体工具，请检查 Node.js 版本和 Agent 目录权限。"
                    })?;
                    let tools: Vec<Value> = serde_json::from_str(&output).map_err(err)?;
                    let mut actual = tools
                        .iter()
                        .filter_map(|t| t["name"].as_str().map(str::to_owned))
                        .collect::<Vec<_>>();
                    actual.sort();
                    if actual != expected {
                        return Err("未能发现全部媒体工具，请检查引擎状态。".into());
                    }
                    Ok(actual)
                });
                Ok((bundle, check))
            })();
            match result {
                Ok((b, c)) => {
                    self.tools.bundle = Some(b);
                    self.tools.check = Some(c);
                }
                Err(e) => self.tools.error = Some(e),
            }
        }
        // FastAgent reads the file anew per turn. Only a change in whether it
        // has the environment at all requires a new Studio process.
        if had != self.tools.bundle.is_some()
            && self.web.as_ref().is_some_and(|w| w.agent == "fastagent")
        {
            self.tools.reconnect = true;
        }
        self.settle_media()
    }
    pub(in crate::studio) fn settle_media(&mut self) {
        if self.tools.reconnect && !self.studio_busy() {
            if self.web.as_ref().is_some_and(|w| w.agent == "fastagent") {
                self.close_web()
            }
            self.tools.reconnect = false;
        }
        if self.tools.check.as_ref().is_some_and(|j| j.is_finished()) {
            match self
                .tools
                .check
                .take()
                .unwrap()
                .join()
                .unwrap_or_else(|_| Err("工具检查意外退出。".into()))
            {
                Ok(names) => self.tools.names = names,
                Err(e) => self.tools.error = Some(e),
            }
        }
    }
}
