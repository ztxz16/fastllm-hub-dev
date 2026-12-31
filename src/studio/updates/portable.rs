//! Read-only baseline. Installed files never replace the portable distribution.
use super::*;

pub(super) const STUDIO: &str = "fastagent-studio";

pub(super) fn slot_id(name: &str, p: &Package) -> String {
    if p.kind == Kind::Engine && p.target.sm != 0 && models::portable_root().is_some() {
        format!("{name}-sm{}", p.target.sm)
    } else {
        name.into()
    }
}
pub(super) fn base_name(id: &str) -> &str {
    id.rsplit_once("-sm")
        .filter(|(_, n)| n.parse::<u16>().is_ok())
        .map_or(id, |(n, _)| n)
}
fn manifest(sm: u16) -> Option<Value> {
    let mut dir = models::portable_root()?.join("engines");
    if sm != 0 {
        dir.push(format!("sm{sm}"));
    }
    read_json(&dir.join(".portable")).ok()
}

pub(super) fn bundled(id: &str) -> Option<Value> {
    let name = base_name(id);
    if name != id {
        let sm = id.rsplit_once("-sm")?.1.parse().ok()?;
        let m = manifest(sm)?;
        let build = &m["builds"][name];
        let version = Version::parse(build["version"].as_str()?).ok()?;
        let file = models::variant(&models::portable_root()?.join("engines"), name, sm.into())?;
        if !file.is_file() {
            return None;
        }
        return Some(
            json!({"id":build["package"],"version":version,"source":build["source"],"bundled":true}),
        );
    }
    let m = manifest(0)?;
    let v = match name {
        "fastllm-hub" => m["hub"]
            .as_str()
            .unwrap_or(env!("CARGO_PKG_VERSION"))
            .to_owned(),
        "models" => m["models"]
            .as_str()
            .unwrap_or(env!("CARGO_PKG_VERSION"))
            .to_owned(),
        STUDIO => {
            let agent: Value = serde_json::from_str(include_str!("../agents.json")).ok()?;
            let default = agent.as_array()?.iter().find(|a| a["id"] == "fastagent")?;
            let ver = m["fastagent"]
                .as_str()
                .or_else(|| default["versions"][0][0].as_str())?;
            let dir = super::super::agents::agent_root()?
                .join("packages/fastagent")
                .join(ver);
            if !dir.join("bin/studio").is_file() || !dir.join("bin/studio-box.sh").is_file() {
                return None;
            }
            ver.to_owned()
        }
        _ => return None,
    };
    Some(json!({"id":name,"version": Version::parse(&v).ok()?,"source":"","bundled":true}))
}

pub(super) fn baseline_version(id: &str) -> Option<Version> {
    Version::parse(bundled(id)?["version"].as_str()?).ok()
}

// Manifest and length are only a download estimate. Always verify the actual copy before use.
pub(super) fn baseline_files(
    p: &Package,
    files: &[&Artifact],
    sources: &mut BTreeMap<String, PathBuf>,
) {
    if p.kind != Kind::Engine {
        return;
    }
    let Some(root) = models::portable_root() else {
        return;
    };
    let Some(m) = manifest(p.target.sm) else {
        return;
    };
    let Ok((name, _)) = component(p) else { return };
    let dir = root.join("engines").join(format!("sm{}", p.target.sm));
    for (i, f) in files.iter().enumerate() {
        if sources.contains_key(&f.file) || !safe_name(&f.file) {
            continue;
        }
        let runtime = i < files.len() - p.files.len();
        let info = if runtime {
            &m["runtimes"]
        } else {
            &m["builds"][name]["files"]
        };
        let file = dir.join(if runtime { "lib" } else { name }).join(&f.file);
        if (info[&f.file] == json!(f.content) || (runtime && info.is_null()))
            && fs::symlink_metadata(&file).is_ok_and(|s| s.is_file() && s.len() == f.content.bytes)
        {
            sources.insert(f.file.clone(), file);
        }
    }
}

// Studio runs under a separate user. Stage only its verified payload in the Agent tree.
pub(super) fn expose_studio(dir: &Path, g: &Generation) -> Result<()> {
    let root = super::super::agents::agent_root().ok_or("未找到 FastAgent 工作目录")?;
    let base = root.join("packages/fastagent");
    let dest = base.join(format!(".hub-{}", g.folder));
    let stage = Staging(base.join(format!(".stage-{}", uuid::Uuid::new_v4())));
    fs::create_dir(&stage.0).map_err(err)?;
    let bin = stage.0.join("bin");
    fs::create_dir(&bin).map_err(err)?;
    let path = g.verify(dir)?;
    for name in ["studio", "studio-box.sh"] {
        let out = bin.join(name);
        fs::copy(path.with_file_name(name), &out).map_err(err)?;
        if !matches_blob(&out, g.files.get(name).ok_or("FastAgent 文件不完整")?) {
            return Err("FastAgent 校验失败".into());
        }
    }
    #[cfg(unix)]
    for file in [
        stage.0.clone(),
        bin.clone(),
        bin.join("studio"),
        bin.join("studio-box.sh"),
    ] {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(file, fs::Permissions::from_mode(0o755)).map_err(err)?;
    }
    fs::rename(&stage.0, dest).map_err(err)
}

pub(super) fn studio_files_valid(g: &Generation) -> bool {
    let Some(root) = super::super::agents::agent_root() else {
        return false;
    };
    let bin = root
        .join("packages/fastagent")
        .join(format!(".hub-{}", g.folder))
        .join("bin");
    ["studio", "studio-box.sh"].iter().all(|name| {
        g.files
            .get(*name)
            .is_some_and(|blob| matches_blob(&bin.join(name), blob))
    })
}

pub(in crate::studio) struct StudioPayload {
    pub version: String,
    pub folder: String,
    pub pins: [String; 2],
    pub installer: PathBuf,
}
pub(in crate::studio) fn studio_payload() -> Option<StudioPayload> {
    let dir = root(&models::data_home().ok()?);
    let state = store(&dir).ok()?;
    let g = state.slots.get(STUDIO)?.active.as_ref()?;
    let path = g.verify(&dir).ok()?;
    if !studio_files_valid(g) {
        return None;
    }
    let folder = format!(".hub-{}", g.folder);
    Some(StudioPayload {
        version: g.version.to_string(),
        folder,
        pins: [
            g.files["studio"].sha256.clone(),
            g.files["studio-box.sh"].sha256.clone(),
        ],
        installer: path.with_file_name("install-browser.sh"),
    })
}
