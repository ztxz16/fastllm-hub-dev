//! Signed component updates. Only a local administrator can set trust anchors and sources.
//! An install writes a complete generation before atomically moving the selection.
use super::{err, hidden, models, models::ENGINES, planner, Model, Studio};
use crate::{
    catalog::{self, Artifact, Catalog, Kind, Package, Result, Target},
    control::timestamp,
    release::{self, describe, read, read_json, write_new},
};
use semver::Version;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    env,
    fs::{self, File},
    path::{Path, PathBuf},
    process::Command,
    thread::{self, JoinHandle},
};

mod sources;
use sources::Origin;

pub const GITHUB_RELEASES: &str = "ztxz16/fastllm-hub";
pub const MODELSCOPE_MIRROR: &str = "huangyuyang/fastllm-hub";
const LIMIT: u64 = 4 * 1024 * 1024;
fn root(home: &Path) -> PathBuf {
    home.join("releases-v1")
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
struct Config {
    channel: String,
    public_key: String,
    github: String,
    modelscope: Option<String>,
    offline: Option<PathBuf>,
}
#[derive(Default, Serialize, Deserialize)]
struct Store {
    floors: BTreeMap<String, (u64, String)>,
    #[serde(default)]
    expires: BTreeMap<String, u64>,
    slots: BTreeMap<String, Slot>,
    pinned: BTreeSet<String>,
}
#[derive(Default, Serialize, Deserialize)]
struct Slot {
    active: Option<Generation>,
    previous: Option<Generation>,
    pending: bool,
}
#[derive(Serialize, Deserialize)]
struct Generation {
    id: String,
    version: Version,
    source: String,
    channel: String,
    sequence: u64,
    folder: String,
    entry: String,
    files: BTreeMap<String, catalog::Blob>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    dependencies: Option<BTreeMap<String, Version>>,
}
impl Generation {
    fn path(&self, dir: &Path) -> Result<PathBuf> {
        if uuid::Uuid::parse_str(&self.folder).is_err()
            || !self.files.contains_key(&self.entry)
            || !safe_name(&self.entry)
        {
            return Err("invalid installed generation".into());
        }
        Ok(dir.join("versions").join(&self.folder).join(&self.entry))
    }
    fn verify(&self, dir: &Path) -> Result<PathBuf> {
        let bin = self.path(dir)?;
        let folder = bin.parent().unwrap();
        for (file, b) in &self.files {
            if !safe_name(file)
                || !matches!(b.bytes, 1..=catalog::LIMIT)
                || !matches_blob(&folder.join(file), b)
            {
                return Err(format!("组件校验失败 · {file}"));
            }
        }
        Ok(bin)
    }
    fn summary(&self) -> Value {
        json!({
            "id": self.id, "version": self.version, "source": self.source,
            "channel": self.channel, "sequence": self.sequence,
        })
    }
}
fn safe_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 160
        && !s.contains("..")
        && !s.ends_with('.')
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
}
fn safe_repo(s: &str) -> bool {
    s.split('/').count() == 2 && s.split('/').all(safe_name)
}
fn matches_blob(p: &Path, b: &catalog::Blob) -> bool {
    use sha2::{Digest, Sha256};
    if p.is_symlink() || !fs::metadata(p).is_ok_and(|m| m.is_file() && m.len() == b.bytes) {
        return false;
    }
    let Ok(mut file) = File::open(p) else {
        return false;
    };
    let mut hash = Sha256::new();
    std::io::copy(&mut file, &mut hash).is_ok() && hex::encode(hash.finalize()) == b.sha256
}
fn lock(dir: &Path) -> Result<File> {
    fs::create_dir_all(dir).map_err(err)?;
    let f = File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(dir.join("writer.lock"))
        .map_err(err)?;
    f.try_lock().map_err(|_| "另一进程正在更新组件")?;
    Ok(f)
}
fn atomic(dir: &Path, name: &str, bytes: &[u8]) -> Result<()> {
    let tmp = dir.join(format!(".part-{}", uuid::Uuid::new_v4()));
    if let Err(e) =
        write_new(&tmp, bytes).and_then(|_| fs::rename(&tmp, dir.join(name)).map_err(err))
    {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    #[cfg(unix)]
    File::open(dir).and_then(|f| f.sync_all()).map_err(err)?;
    Ok(())
}
fn store(dir: &Path) -> Result<Store> {
    let f = dir.join("state.json");
    if !f.try_exists().map_err(err)? {
        return Ok(Store::default());
    }
    read_json(&f)
}
fn save(dir: &Path, state: &Store) -> Result<()> {
    let data = serde_json::to_vec(state).map_err(err)?;
    if data.len() > LIMIT as usize {
        return Err("安装记录超过上限".into());
    }
    atomic(dir, "state.json", &data)
}
// Set only by the release build. Never trust a key from a download or a runtime variable.
const BUILTIN: Option<&str> = option_env!("FASTLLM_RELEASE_TRUST");

// A standalone distribution only displays version and checksum information.
// This path never records a component catalog or stages executable files.
const PORTABLE: Option<&str> = option_env!("FASTLLM_PORTABLE_CHANNEL");
fn portable_channel(dir: &Path) -> Option<&'static str> {
    if BUILTIN.is_some()
        || !matches!(dir.join("sources.json").try_exists(), Ok(false))
        || dir.join("sources.json").is_symlink()
    {
        return None;
    }
    let channel = PORTABLE?.strip_prefix("fastllm-portable-v1:")?;
    matches!(channel, "stable" | "preview").then_some(channel)
}

fn portable_info(raw: &[u8], channel: &str, name: &str) -> Result<Value> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Distribution {
        schema: u32,
        channel: String,
        version: Version,
        downloads: BTreeMap<String, catalog::Blob>,
    }
    let data: Distribution = serde_json::from_slice(raw).map_err(err)?;
    if data.schema != 1
        || data.channel != channel
        || (channel == "stable" && !data.version.pre.is_empty())
    {
        return Err("绿色包版本信息与频道不符".into());
    }
    let file = data.downloads.get(name).ok_or("此版本没有匹配的绿色包")?;
    if !catalog::digest(&file.sha256, 64) || !(1..2 * catalog::LIMIT).contains(&file.bytes) {
        return Err("绿色包校验信息无效".into());
    }
    Ok(json!({"portable": {"version": data.version, "name":name,
        "newer": data.version > Version::parse(env!("CARGO_PKG_VERSION")).map_err(err)?,
        "sha256":file.sha256, "bytes":file.bytes}}))
}

fn check_portable(dir: &Path, channel: &str) -> Result<Value> {
    let name = if cfg!(windows) {
        "fastllm-hub-windows-x64.zip".to_owned()
    } else {
        models::portable_root().ok_or("请从绿色包目录运行 Hub")?;
        catalog::LINUX_BUNDLE.to_owned()
    };
    let folder = format!("portable-{channel}");
    for origin in [
        Origin::GitHub(GITHUB_RELEASES, channel, Default::default()),
        Origin::ModelScope(MODELSCOPE_MIRROR, &folder),
    ] {
        if let Ok(mut result) = origin
            .get(dir, "portable.json", 64 * 1024)
            .and_then(|raw| portable_info(&raw, channel, &name))
        {
            result["origin"] = json!(origin.label());
            return Ok(result);
        }
    }
    Err("未找到匹配的绿色包，请检查发布页面、访问权限和网络。".into())
}

fn cfg(dir: &Path) -> Result<Config> {
    config(dir, BUILTIN)
}
fn config(dir: &Path, builtin: Option<&str>) -> Result<Config> {
    let path = dir.join("sources.json");
    let c: Config = if path.try_exists().map_err(err)? || path.is_symlink() {
        read_json(&path).map_err(|_| "发布源配置损坏，请在节点上重新执行 update init")?
    } else {
        let (channel, key) = builtin
            .and_then(|s| s.split_once(':'))
            .ok_or("请先用 update init 配置受信任的发布公钥")?;
        Config {
            channel: channel.into(),
            public_key: key.into(),
            github: GITHUB_RELEASES.into(),
            modelscope: Some(MODELSCOPE_MIRROR.into()),
            offline: None,
        }
    };
    validate_config(&c)?;
    Ok(c)
}
fn validate_config(c: &Config) -> Result<()> {
    let bytes: [u8; 32] = hex::decode(&c.public_key)
        .map_err(err)?
        .try_into()
        .map_err(|_| "请提供十六进制 Ed25519 公钥")?;
    if ed25519_dalek::VerifyingKey::from_bytes(&bytes)
        .map_err(err)?
        .is_weak()
        || !matches!(c.channel.as_str(), "preview" | "stable")
        || !safe_repo(&c.github)
        || c.modelscope.as_deref().is_some_and(|s| !safe_repo(s))
        || c.offline.as_ref().is_some_and(|d| !d.is_absolute())
    {
        return Err("发布源配置无效".into());
    }
    Ok(())
}
pub fn init(
    channel: &str,
    key: &Path,
    github: &str,
    mirror: Option<&str>,
    offline: Option<&Path>,
) -> Result<()> {
    let dir = root(&models::data_home()?);
    let _lock = lock(&dir)?;
    let public_key = String::from_utf8(read(key, 256)?)
        .map_err(err)?
        .trim()
        .to_string();
    let c = Config {
        channel: channel.into(),
        public_key,
        github: github.into(),
        modelscope: mirror.map(Into::into),
        offline: offline.map(Path::canonicalize).transpose().map_err(err)?,
    };
    validate_config(&c)?;
    if c.offline.as_ref().is_some_and(|p| !p.is_dir()) {
        return Err("离线发布目录不存在".into());
    }
    atomic(&dir, "sources.json", &serde_json::to_vec(&c).map_err(err)?)
}

impl Config {
    fn verified(&self, raw: &[u8], sig: &[u8], state: &Store) -> Result<Catalog> {
        let prior = state.floors.get(&self.channel);
        let cat = release::verify(
            raw,
            self.public_key.as_bytes(),
            sig,
            &self.channel,
            timestamp(),
            prior.map_or(1, |f| f.0),
        )?;
        if let Some((n, d)) = prior {
            if *n == cat.sequence && describe(raw).sha256 != *d {
                return Err("同一序号的发布清单发生改变".into());
            }
        }
        Ok(cat)
    }
    fn cached(&self, dir: &Path, state: &Store) -> Result<Catalog> {
        let (_, digest) = state.floors.get(&self.channel).ok_or("请先检查更新")?;
        if !safe_name(digest) {
            return Err("invalid catalog receipt".into());
        }
        self.verified(
            &read(&dir.join(format!("{digest}.json")), LIMIT)?,
            &read(&dir.join(format!("{digest}.sig")), 256)?,
            state,
        )
    }
    fn refresh(&self, dir: &Path, state: &mut Store) -> Result<(Catalog, &'static str)> {
        self.refresh_with(dir, state, |origin, name, limit| {
            origin.get(dir, name, limit)
        })
    }
    fn refresh_with(
        &self,
        dir: &Path,
        state: &mut Store,
        mut get: impl FnMut(&Origin<'_>, &str, u64) -> Result<Vec<u8>>,
    ) -> Result<(Catalog, &'static str)> {
        let mut failures = vec![];
        for origin in self.origins() {
            let mut fetch = || -> Result<(Vec<u8>, Vec<u8>)> {
                let raw = get(&origin, "catalog.json", LIMIT)?;
                let sig = get(&origin, "catalog.sig", 256)?;
                Ok((raw, sig))
            };
            match fetch() {
                Ok((raw, sig)) => {
                    // Re-read the sequence floor under the writer lock. A slow
                    // mirror must not delay recording the health of a new engine.
                    let _lock = lock(dir)?;
                    *state = store(dir)?;
                    let cat = match self.verified(&raw, &sig, state) {
                        Ok(cat) => cat,
                        Err(e) => {
                            failures.push(format!("{} · {e}", origin.label()));
                            continue;
                        }
                    };
                    let digest = describe(&raw).sha256;
                    atomic(dir, &format!("{digest}.json"), &raw)?;
                    atomic(dir, &format!("{digest}.sig"), &sig)?;
                    state
                        .floors
                        .insert(self.channel.clone(), (cat.sequence, digest));
                    state.expires.insert(self.channel.clone(), cat.expires);
                    save(dir, state)?;
                    return Ok((cat, origin.label()));
                }
                Err(e) => failures.push(format!("{} · {e}", origin.label())),
            }
        }
        Err(failures.join(" · "))
    }
    fn object(origins: &[Origin<'_>], dir: &Path, b: &catalog::Blob) -> Result<u64> {
        let objects = dir.join("objects");
        fs::create_dir_all(&objects).map_err(err)?;
        if matches_blob(&objects.join(&b.sha256), b) {
            return Ok(0);
        }
        for origin in origins {
            if let Ok(data) = origin.get(dir, &b.sha256, b.bytes) {
                if describe(&data) == *b {
                    atomic(&objects, &b.sha256, &data)?;
                    return Ok(b.bytes);
                }
            }
        }
        Err(format!("找不到通过 SHA-256 校验的发布对象 {}", b.sha256))
    }
}

/// Only server-pinned FastAgent versions can be requested. The installation
/// sandbox never receives Hub credentials or a client-supplied URL.
pub(super) fn agent_archive(
    version: &str,
    pin: &str,
    stop: &std::sync::atomic::AtomicBool,
) -> Result<Vec<u8>> {
    let dir = root(&models::data_home()?);
    let name = format!("fastagent-{version}-linux-x86_64.tar.gz");
    let c = cfg(&dir)?;
    let state = store(&dir)?;
    let cat = c
        .cached(&dir, &state)
        .ok()
        .filter(|v| v.downloads.contains_key(&name));
    let cat = match cat {
        Some(cat) => cat,
        None => {
            fs::create_dir_all(&dir).map_err(err)?;
            c.refresh_with(&dir, &mut Store::default(), |origin, file, max| {
                if stop.load(std::sync::atomic::Ordering::Relaxed) {
                    return Err("已停止".into());
                }
                origin.get_archive(&dir, file, max, stop)
            })?
            .0
        }
    };
    let blob = cat
        .downloads
        .get(&name)
        .ok_or("该频道未提供此版本的 FastAgent 集成包")?;
    if blob.sha256 != pin || blob.bytes > 64 * 1024 * 1024 {
        return Err("FastAgent 版本摘要或大小不符".into());
    }
    for origin in c.origins() {
        if stop.load(std::sync::atomic::Ordering::Relaxed) {
            return Err("已停止".into());
        }
        if let Ok(data) = origin.get_archive(&dir, &name, blob.bytes, stop) {
            if describe(&data) == *blob {
                return Ok(data);
            }
        }
    }
    Err(format!(
        "未找到通过校验的 {name}，也可将原包放入 Agent 的 cache 目录"
    ))
}

fn component(p: &Package) -> Result<(&str, String)> {
    let suffix = env::consts::EXE_SUFFIX;
    let name = match p.kind {
        Kind::Engine => ENGINES
            .into_iter()
            .chain(models::MEDIA_ENGINES)
            .find(|s| p.id == *s || p.id.starts_with(&format!("{s}-")))
            .ok_or("未注册的引擎组件")?,
        Kind::Application => [
            "fastllm-hub-desktop",
            "fastllm-gateway",
            "fastllm-hub",
            "fastagent",
        ]
        .into_iter()
        .find(|s| p.id == *s || p.id.starts_with(&format!("{s}-")))
        .ok_or("未注册的程序组件")?,
        Kind::Models => "models",
        Kind::Runtime => return Err("运行库随引擎安装".into()),
    };
    let binary = if name == "models" {
        "models.json".into()
    } else {
        format!("{name}{suffix}")
    };
    if !p.files.iter().any(|f| f.file == binary) {
        return Err(format!("发布包缺少 {binary}"));
    }
    Ok((name, binary))
}

fn devices() -> Vec<(u16, u32)> {
    let mut cmd = Command::new("nvidia-smi");
    let visible = env::var("CUDA_VISIBLE_DEVICES").ok();
    hidden(&mut cmd);
    let Ok(rows) = planner::run(
        cmd.args([
            "--query-gpu=index,uuid,compute_cap,driver_version",
            "--format=csv,noheader,nounits",
        ]),
        None,
    ) else {
        return vec![];
    };
    visible_devices(&rows, visible.as_deref())
}
fn visible_devices(rows: &str, visible: Option<&str>) -> Vec<(u16, u32)> {
    let mut out = vec![];
    let rows: Vec<_> = rows.lines().collect();
    for line in &rows {
        let cols = line.split(',').map(str::trim).collect::<Vec<_>>();
        if let [id, uuid, sm, driver] = cols.as_slice() {
            if visible.is_some_and(|s| {
                !s.split(',').map(str::trim).any(|v| {
                    v == *id
                        || (v.starts_with("GPU-")
                            && uuid.starts_with(v)
                            && rows
                                .iter()
                                .filter(|r| {
                                    r.split(',').nth(1).is_some_and(|u| u.trim().starts_with(v))
                                })
                                .count()
                                == 1)
                })
            }) {
                continue;
            }
            if let (Ok(sm), Ok(d)) = (
                sm.replace('.', "").parse(),
                driver.split('.').next().unwrap_or("").parse(),
            ) {
                out.push((sm, d))
            }
        }
    }
    out
}
fn compatible(p: &Package, gpus: &[(u16, u32)]) -> bool {
    let t = &p.target;
    if !(p.protocol.min..=p.protocol.max).contains(&crate::PROTOCOL) {
        return false;
    }
    if p.kind == Kind::Models {
        return true;
    }
    let host = |sm, driver| Target {
        os: env::consts::OS.into(),
        arch: env::consts::ARCH.into(),
        cpu: "baseline".into(),
        backend: t.backend.clone(),
        sm,
        driver,
    };
    if t.backend == "cuda" {
        gpus.iter().any(|&(sm, d)| t.fits(&host(sm, d)))
    } else {
        t.backend == "cpu" && t.fits(&host(0, 0))
    }
}
fn check_bin(path: &Path, name: &str, version: &Version, sm: u16) -> Result<()> {
    if name == "models" {
        let entries = Model::parse_index(&read(path, LIMIT)?)?;
        let old = Model::parse_index(include_bytes!("models.json"))?;
        for m in &old {
            if !entries.iter().any(|v| v.same_snapshot(m)) {
                return Err("清单需保留内置快照，新权重请使用新 ID 与目录".into());
            }
        }
        Model::with_bundles(entries)?;
    } else if ENGINES.contains(&name) || models::MEDIA_ENGINES.contains(&name) {
        if env::var_os(format!("FASTLLM_HUB_{}", name.to_ascii_uppercase())).is_some() {
            return Err("该引擎由节点管理员指定，无法切换".into());
        }
        if models::MEDIA_ENGINES.contains(&name) {
            let help = planner::run(models::engine_command(path)?.arg("--help"), None)?;
            if !help.contains(&format!("{name} --model")) {
                return Err("媒体引擎与清单不匹配".into());
            }
            return Ok(());
        }
        let d = planner::probe(path, name, None)?;
        if !planner::supports_sm(&d, u32::from(sm)) {
            return Err("实际引擎 SM 与清单不匹配".into());
        }
    } else if name != "fastllm-hub-desktop" {
        let raw = planner::run(models::engine_command(path)?.arg("--version"), None)?;
        if raw.split_whitespace().last() != Some(version.to_string().as_str()) {
            return Err("程序版本与清单不符".into());
        }
    }
    Ok(())
}
struct Staging(PathBuf);
impl Drop for Staging {
    fn drop(&mut self) {
        if !self.0.as_os_str().is_empty() {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
}

// The estimate, conflict check and installer must see exactly the same files.
fn package_files<'a>(cat: &'a Catalog, p: &'a Package) -> Result<Vec<&'a Artifact>> {
    let mut files = Vec::new();
    let mut names = BTreeSet::new();
    for part in p.requires.iter().map(|id| cat.package(id)).chain([Ok(p)]) {
        for file in &part?.files {
            if !names.insert(file.file.to_ascii_lowercase()) {
                return Err("组件与运行库有同名文件".into());
            }
            files.push(file);
        }
    }
    Ok(files)
}

// Only share immutable dependencies. Each generation owns its directory entry,
// so uninstall and rollback cannot remove another engine's libraries.
fn runtime_sources(
    dir: &Path,
    state: &Store,
    p: &Package,
    files: &[&Artifact],
) -> BTreeMap<String, PathBuf> {
    let mut sources = BTreeMap::new();
    if !cfg!(unix) || p.requires.is_empty() {
        return sources;
    }
    for f in &files[..files.len() - p.files.len()] {
        let candidates = state
            .slots
            .values()
            .flat_map(|slot| slot.active.iter().chain(&slot.previous));
        for g in candidates {
            if g.entry == f.file || g.files.get(&f.file) != Some(&f.content) {
                continue;
            }
            let Ok(bin) = g.path(dir) else { continue };
            let path = bin.with_file_name(&f.file);
            if !path.parent().unwrap().is_symlink()
                && fs::symlink_metadata(&path).is_ok_and(|m| {
                    m.is_file() && m.permissions().readonly() && m.len() == f.content.bytes
                })
            {
                sources.insert(f.file.clone(), path);
                break;
            }
        }
    }
    sources
}

fn link_runtime(source: &Path, output: &Path, content: &catalog::Blob) -> Result<bool> {
    if fs::hard_link(source, output).is_err() {
        return Ok(false);
    }
    if matches_blob(output, content) {
        return Ok(true);
    }
    fs::remove_file(output).map_err(err)?;
    Ok(false)
}

// Size hints never authorize reuse. The installer verifies linked files and
// cached objects, and rechecks free space if a link cannot be made.
fn install_estimate(
    dir: &Path,
    files: &[&Artifact],
    shared: &BTreeMap<String, PathBuf>,
) -> (u64, u64) {
    let mut bytes = 0;
    let mut space = 0;
    for f in files {
        if shared.contains_key(&f.file) {
            continue;
        }
        let cached = dir.join("objects").join(&f.full.sha256);
        if !fs::symlink_metadata(cached).is_ok_and(|m| m.is_file() && m.len() == f.full.bytes) {
            bytes += f.full.bytes;
        }
        space += f.content.bytes;
    }
    (bytes, space + bytes)
}

fn install(
    dir: &Path,
    id: &str,
    c: &Config,
    state: &mut Store,
    expected: Option<&str>,
) -> Result<Value> {
    if expected.is_some_and(|digest| state.floors.get(&c.channel).is_none_or(|v| v.1 != digest)) {
        return Err("发布清单已变化，请重新确认安装方案".into());
    }
    let cat = c.cached(dir, state)?;
    let p = cat.package(id)?;
    let (name, entry) = component(p)?;
    let gpus = if p.target.backend == "cuda" {
        devices()
    } else {
        vec![]
    };
    if !compatible(p, &gpus) {
        return Err("操作系统、架构、SM、驱动或协议不兼容".into());
    }
    if state.pinned.contains(name) {
        return Err("组件已锁定，请先解除版本锁定".into());
    }
    let required = package_files(&cat, p)?;
    let mut shared = runtime_sources(dir, state, p, &required);
    let slot = state.slots.entry(name.into()).or_default();
    let prior = slot.active.as_ref();
    let mut repair = false;
    if let Some(old) = prior {
        if p.version < old.version {
            return Err("拒绝降级，请使用 rollback".into());
        }
        if p.version == old.version && old.id == p.id {
            if old.source != p.source
                || old.files.len() != required.len()
                || required
                    .iter()
                    .any(|f| old.files.get(&f.file) != Some(&f.content))
            {
                return Err("同版本包内容冲突".into());
            }
            if old.verify(dir).is_ok() {
                return Ok(json!({"component":name,"current":true,"bytes":0}));
            }
            repair = true;
        }
    }
    let versions = dir.join("versions");
    fs::create_dir_all(&versions).map_err(err)?;
    let folder = uuid::Uuid::new_v4().to_string();
    let stage = Staging(versions.join(format!(".stage-{folder}")));
    fs::create_dir(&stage.0).map_err(err)?;
    for f in &required {
        if let Some(source) = shared.get(&f.file) {
            if !link_runtime(source, &stage.0.join(&f.file), &f.content)? {
                shared.remove(&f.file);
            }
        }
    }
    let (_, space) = install_estimate(dir, &required, &shared);
    if models::free_space(dir).is_some_and(|free| free < space) {
        return Err("磁盘剩余空间不足以暂存并安装组件".into());
    }
    let mut files = BTreeMap::new();
    let mut bytes = 0;
    let prior_path = prior.and_then(|g| g.path(dir).ok());
    let origins = c.origins();
    #[cfg(unix)]
    let runtime_count = required.len() - p.files.len();
    for (_index, f) in required.into_iter().enumerate() {
        if shared.contains_key(&f.file) {
            files.insert(f.file.clone(), f.content.clone());
            continue;
        }
        let output = stage.0.join(&f.file);
        let base = prior_path.as_ref().map(|v| v.with_file_name(&f.file));
        if let Some(path) = base.as_ref().filter(|path| matches_blob(path, &f.content)) {
            fs::copy(path, &output).map_err(err)?;
        } else {
            let old = base.as_ref().filter(|p| p.is_file() && !p.is_symlink());
            let patch = old
                .and_then(|path| prior?.files.get(&f.file).filter(|b| matches_blob(path, b)))
                .and_then(|b| {
                    f.deltas.iter().find(|d| {
                        d.from_sha256 == b.sha256 && d.patch.bytes * 10 < f.full.bytes * 7
                    })
                });
            let objects = dir.join("objects");
            let restored = if let Some(d) = patch {
                Config::object(&origins, dir, &d.patch)
                    .and_then(|n| {
                        bytes += n;
                        release::restore(f, &objects, old.map(PathBuf::as_path))
                    })
                    .ok()
            } else {
                None
            };
            let (raw, _) = match restored {
                Some(result) => result,
                None => {
                    bytes += Config::object(&origins, dir, &f.full)?;
                    release::restore(f, &objects, None)?
                }
            };
            write_new(&output, &raw)?;
        }
        if !matches_blob(&output, &f.content) {
            return Err("最终文件校验失败".into());
        }
        #[cfg(unix)]
        if _index < runtime_count || (f.file == entry && p.kind != Kind::Models) {
            use std::os::unix::fs::PermissionsExt;
            let mode = if _index < runtime_count { 0o400 } else { 0o700 };
            fs::set_permissions(&output, fs::Permissions::from_mode(mode)).map_err(err)?;
        }
        files.insert(f.file.clone(), f.content.clone());
    }
    write_new(&stage.0.join(".hub-verified"), id.as_bytes())?;
    check_bin(&stage.0.join(&entry), name, &p.version, p.target.sm)?;
    let generation = Generation {
        id: id.into(),
        version: p.version.clone(),
        channel: c.channel.clone(),
        source: p.source.clone(),
        sequence: cat.sequence,
        dependencies: Some(
            p.requires
                .iter()
                .map(|id| Ok((id.clone(), cat.package(id)?.version.clone())))
                .collect::<Result<_>>()?,
        ),
        folder,
        entry,
        files,
    };
    let dest = versions.join(&generation.folder);
    fs::rename(&stage.0, &dest).map_err(err)?;
    let mut pending = Staging(dest);
    let installed = generation.verify(dir)?;
    // Repairing a damaged copy, or superseding an untried engine, must not
    // discard the last working rollback target.
    if !repair && !slot.pending {
        slot.previous = slot.active.take();
    }
    slot.active = Some(generation);
    slot.pending = p.kind == Kind::Engine;
    save(dir, state)?;
    pending.0.clear();
    Ok(
        json!({"component":name,"version":p.version,"bytes":bytes,"path":installed,"restart":p.kind==Kind::Application}),
    )
}
// Capture the installed generation once, before launch. A later upgrade must
// never change the identity of a benchmark already in progress.
pub(super) fn engine_build(home: &Path, name: &str, program: &Path) -> Option<Value> {
    let dir = root(home);
    if let Some(meta) = store(&dir)
        .ok()
        .and_then(|state| build_metadata(&dir, state.slots.get(name)?.active.as_ref()?, program))
    {
        return Some(meta);
    }
    let root = models::portable_root()?.join("engines");
    let dir = program.parent()?.parent()?;
    if dir != root && models::variant_root(program).as_deref() != Some(root.as_path()) {
        return None;
    }
    portable_build(dir, name, program)
}
// A portable manifest describes only the executables shipped alongside it.
// Never attribute its version to an override or a replaced engine library.
fn portable_build(root: &Path, name: &str, program: &Path) -> Option<Value> {
    let entry = format!("{name}{}", env::consts::EXE_SUFFIX);
    if !ENGINES.contains(&name) || root.join(name).join(&entry) != program {
        return None;
    }
    let manifest: Value = read_json(&root.join(".portable")).ok()?;
    let b = &manifest["builds"][name];
    let package = b["package"].as_str()?;
    let source = b["source"].as_str()?;
    let version = Version::parse(b["version"].as_str()?).ok()?;
    if !catalog::token(package) || !catalog::digest(source, 40) || !version.build.is_empty() {
        return None;
    }
    let files: BTreeMap<String, catalog::Blob> = serde_json::from_value(b["files"].clone()).ok()?;
    let digest = &files.get(&entry)?.sha256;
    for (file, blob) in &files {
        if !safe_name(file) || !matches_blob(&program.with_file_name(file), blob) {
            return None;
        }
    }
    Some(json!({"package":package, "version":version,"source":source,
        "entry_sha256":digest,"dependencies":null}))
}
fn build_metadata(dir: &Path, g: &Generation, program: &Path) -> Option<Value> {
    let digest = &g.files.get(&g.entry)?.sha256;
    if g.path(dir).ok()? != program
        || !catalog::token(&g.id)
        || !catalog::digest(&g.source, 40)
        || !catalog::digest(digest, 64)
        || g.dependencies
            .as_ref()
            .is_some_and(|deps| deps.keys().any(|key| !catalog::token(key)))
    {
        return None;
    }
    Some(json!({"package":g.id,"version":g.version,"source":g.source,
        "entry_sha256":digest,"dependencies":g.dependencies}))
}
pub fn active_binary(home: &Path, name: &str) -> Option<PathBuf> {
    let dir = root(home);
    let state = store(&dir).ok()?;
    let current = state.slots.get(name)?.active.as_ref()?;
    current.verify(&dir).ok()
}
pub fn selected(name: &str) -> Result<PathBuf> {
    active_binary(&models::data_home()?, name).ok_or("未安装该组件或完整性校验失败".into())
}

/// The portable executable stays at its original path. Managed generations and
/// staging probes run directly, including when testing a downgrade or repair.
pub fn launch_selected(name: &str) -> Result<()> {
    if BUILTIN.is_none() || !matches!(name, "fastllm-hub" | "fastllm-hub-desktop") {
        return Ok(());
    }
    let exe = env::current_exe().map_err(err)?;
    if exe.with_file_name(".hub-verified").is_file() {
        return Ok(());
    }
    let home = models::data_home()?;
    let dir = root(&home);
    let state = store(&dir)?;
    let Some(current) = state.slots.get(name).and_then(|s| s.active.as_ref()) else {
        return Ok(());
    };
    let path = current.verify(&dir)?;
    if path == exe {
        return Ok(());
    }
    if current.entry != format!("{name}{}", env::consts::EXE_SUFFIX)
        || !path.with_file_name(".hub-verified").is_file()
    {
        return Err("应用安装记录无效，请在更新中心修复或回滚".into());
    }
    let mut cmd = Command::new(path);
    if let Some(root) = models::portable_root() {
        cmd.env("FASTLLM_HUB_PORTABLE_ROOT", root);
    }
    cmd.args(env::args_os().skip(1));
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        Err(err(cmd.exec()))
    }
    #[cfg(not(unix))]
    std::process::exit(cmd.status().map_err(err)?.code().unwrap_or(1))
}
fn rollback(dir: &Path, state: &mut Store, name: &str) -> Result<()> {
    let slot = state.slots.get_mut(name).ok_or("未安装该组件")?;
    slot.previous.as_ref().ok_or("没有上一版本")?.verify(dir)?;
    std::mem::swap(&mut slot.active, &mut slot.previous);
    slot.pending = false;
    save(dir, state)
}
pub(super) fn health(home: &Path, name: &str, program: &Path, success: bool) -> Result<bool> {
    let dir = root(home);
    if !dir.join("state.json").exists() {
        return Ok(false);
    }
    let _lock = lock(&dir)?;
    let mut state = store(&dir)?;
    let Some(s) = state.slots.get_mut(name).filter(|s| s.pending) else {
        return Ok(false);
    };
    if s.active.as_ref().and_then(|g| g.path(&dir).ok()).as_deref() != Some(program) {
        return Ok(false);
    }
    if !success && s.previous.is_some() {
        rollback(&dir, &mut state, name)?;
        return Ok(true);
    }
    if success {
        s.pending = false;
        save(&dir, &state)?
    }
    Ok(false)
}

fn execute(home: &Path, action: &str, id: &str) -> Result<Value> {
    let dir = root(home);
    fs::create_dir_all(&dir).map_err(err)?;
    let _lock = (action != "check").then(|| lock(&dir)).transpose()?;
    let mut state = store(&dir)?;
    match action {
        "check" => {
            if let Some(channel) = portable_channel(&dir) {
                return check_portable(&dir, channel);
            }
            let c = cfg(&dir)?;
            let (cat, origin) = c.refresh(&dir, &mut state)?;
            let gpus = devices();
            let mut available = Vec::new();
            for p in &cat.packages {
                let Ok((name, _)) = component(p) else {
                    continue;
                };
                if !compatible(p, &gpus) {
                    continue;
                }
                let active = state.slots.get(name).and_then(|s| s.active.as_ref());
                let files = package_files(&cat, p)?;
                let shared = runtime_sources(&dir, &state, p, &files);
                let (bytes, _) = install_estimate(&dir, &files, &shared);
                let libraries: BTreeSet<_> = p
                    .requires
                    .iter()
                    .filter_map(|id| cat.package(id).ok())
                    .chain([p])
                    .flat_map(|pkg| &pkg.system_libraries)
                    .collect();
                available.push(json!({
                    "id": p.id, "name": name, "kind": p.kind, "sm": p.target.sm,
                    "libraries": libraries, "runtime":p.requires,
                    "version": p.version, "source": p.source, "bytes": bytes,
                    "installed": active.is_some_and(|v| v.version == p.version && v.id == p.id),
                }));
            }
            Ok(json!({
                "available": available, "sequence": cat.sequence, "expires": cat.expires,
                "channel": cat.channel, "count": cat.packages.len(), "origin": origin,
            }))
        }
        "install" => install(&dir, id, &cfg(&dir)?, &mut state, None),
        "rollback" => {
            if state.pinned.contains(id) {
                return Err("组件已锁定，请先解除版本锁定".into());
            }
            rollback(&dir, &mut state, id)?;
            Ok(json!({"component":id,"rolled_back":true}))
        }
        "pin" | "unpin" => {
            if !state.slots.contains_key(id) {
                return Err("未安装该组件".into());
            }
            if action == "pin" {
                state.pinned.insert(id.to_owned());
            } else {
                state.pinned.remove(id);
            }
            save(&dir, &state)?;
            Ok(json!({"component":id,"pinned":action=="pin"}))
        }
        _ => Err("unknown update action".into()),
    }
}
fn summary(dir: &Path) -> Result<Value> {
    let s = store(dir)?;
    let conf = if BUILTIN.is_some() || dir.join("sources.json").try_exists().map_err(err)? {
        Some(cfg(dir)?)
    } else {
        None
    };
    let channel = conf.as_ref().map(|c| c.channel.as_str());
    let expires = channel.and_then(|ch| s.expires.get(ch));
    let online = conf.as_ref().filter(|c| c.offline.is_none());
    let slots: Vec<_> = s
        .slots
        .iter()
        .map(|(name, slot)| {
            json!({
                "name": name,
                "active": slot.active.as_ref().map(Generation::summary),
                "previous": slot.previous.as_ref().map(Generation::summary),
                "pending": slot.pending, "pinned": s.pinned.contains(name),
            })
        })
        .collect();
    Ok(json!({
        "configured": conf.is_some(), "channel": channel, "expires": expires,
        "distribution": PORTABLE, "portable": portable_channel(dir),
        "sequence": channel.and_then(|ch| s.floors.get(ch).map(|v| v.0)),
        "offline": conf.as_ref().is_some_and(|c| c.offline.is_some()),
        "github": online.map(|c| &c.github), "modelscope": online.and_then(|c| c.modelscope.as_ref()),
        "slots": slots, "hub": env!("CARGO_PKG_VERSION"),
    }))
}

// Advisory reads use the same verified receipt, dependencies and target checks
// as the installer. Only fetch a signed index if there is no valid receipt.
pub(super) struct Offers {
    dir: PathBuf,
    catalog: Catalog,
    state: Store,
    digest: String,
    hardware: Vec<(u16, u32)>,
}
impl Offers {
    pub(super) fn read(home: &Path) -> Result<Self> {
        let dir = root(home);
        if BUILTIN.is_none() && !dir.join("sources.json").exists() {
            return Err("请在更新中心下载包含该引擎的完整绿色包。".into());
        }
        let config = cfg(&dir)?;
        let mut state = store(&dir)?;
        let catalog = match config.cached(&dir, &state) {
            Ok(cat) => cat,
            Err(_) => {
                fs::create_dir_all(&dir).map_err(err)?;
                config.refresh(&dir, &mut state)?.0
            }
        };
        let digest = state.floors[&config.channel].1.clone();
        Ok(Self {
            dir,
            catalog,
            state,
            digest,
            hardware: devices(),
        })
    }
    pub(super) fn engine(&self, kind: &str, sms: &[u32]) -> Result<Value> {
        if self.state.pinned.contains(kind) {
            return Err("引擎版本已锁定，请在更新中心检查。".into());
        }
        if env::var_os(format!("FASTLLM_HUB_{}", kind.to_ascii_uppercase())).is_some() {
            return Err("管理员指定的引擎路径不可用，请检查节点设置。".into());
        }
        let active = self.state.slots.get(kind).and_then(|s| s.active.as_ref());
        let p = self
            .catalog
            .packages
            .iter()
            .filter(|p| {
                p.kind == Kind::Engine
                    && p.target.backend == "cuda"
                    && component(p).is_ok_and(|(name, _)| name == kind)
                    && active.is_none_or(|a| a.version <= p.version)
                    && compatible(p, &self.hardware)
            })
            .filter_map(|p| {
                sms.iter()
                    .position(|&sm| sm == p.target.sm as u32)
                    .map(|i| (i, p))
            })
            .min_by(|(i, a), (j, b)| i.cmp(j).then_with(|| b.version.cmp(&a.version)))
            .map(|(_, p)| p)
            .ok_or_else(|| {
                format!(
                    "当前发布清单没有适配 {}、可见 GPU 和驱动的 {kind} 包。",
                    env::consts::OS
                )
            })?;
        let files = package_files(&self.catalog, p)?;
        let shared = runtime_sources(&self.dir, &self.state, p, &files);
        let (bytes, space) = install_estimate(&self.dir, &files, &shared);
        let libraries: BTreeSet<_> = p
            .requires
            .iter()
            .filter_map(|id| self.catalog.package(id).ok())
            .chain([p])
            .flat_map(|pkg| &pkg.system_libraries)
            .collect();
        Ok(
            json!({"id":p.id,"version":p.version,"source":p.source,"sm":p.target.sm,"runtime":p.requires,
            "bytes":bytes,"space":space,"libraries":libraries,"digest":self.digest}),
        )
    }
}

#[derive(Default)]
pub(super) struct Manager {
    pub(super) task: Option<JoinHandle<Result<Value>>>,
    job: String,
    result: Value,
    error: Option<String>,
}
pub(super) const METHODS: [&str; 2] = ["release.state", "release.run"];
impl Studio {
    fn release_job(&mut self, run: impl FnOnce() -> Result<Value> + Send + 'static) {
        self.updates.job = uuid::Uuid::new_v4().to_string();
        self.updates.error = None;
        self.updates.result = Value::Null;
        self.updates.task = Some(thread::spawn(run));
    }
    pub(super) fn install_for_setup(&mut self, id: String, digest: String) -> Result<()> {
        if self.updates.task.is_some()
            || self.engine.is_some()
            || self.media.active()
            || self.loading.is_some()
            || self.downloads.busy()
            || self.agents.studio_busy()
        {
            return Err("请先停止引擎并暂停下载，运行中的任务不会被打断".into());
        }
        let dir = root(&self.home);
        self.release_job(move || {
            let _lock = lock(&dir)?;
            install(&dir, &id, &cfg(&dir)?, &mut store(&dir)?, Some(&digest))
        });
        Ok(())
    }
    pub(super) fn setup_install_done(&self) -> Result<bool> {
        if let Some(e) = &self.updates.error {
            return Err(e.clone());
        }
        Ok(self.updates.task.is_none())
    }

    pub(super) fn refresh_installation(&mut self, component: &str) -> Result<()> {
        if component == "models" {
            let mut next = Model::catalog(&self.home)?;
            self.storage.bind(&self.dir, &mut next)?;
            for local in self.models.iter().filter(|model| model.local()) {
                next.retain(|m| m.id != local.id);
                next.push(local.clone());
            }
            let unchanged = |id: &str| {
                self.models
                    .iter()
                    .find(|m| m.id == id)
                    .is_some_and(|old| next.iter().any(|m| m.same_snapshot(old)))
            };
            self.verified.retain(|id| unchanged(id));
            self.failed_checks.retain(|id, _| unchanged(id));
            self.downloads.refresh(&self.dir, &next)?;
            self.models = next;
        } else if models::MEDIA_ENGINES.contains(&component) {
            self.media.refresh(&self.home);
        } else if let Some(kind) = ENGINES.into_iter().find(|&k| k == component) {
            self.programs.remove(kind);
            if let Some(path) = models::program(&self.home, kind) {
                self.programs.insert(kind, path);
            }
        } else {
            return Ok(());
        }
        self.planner.invalidate();
        self.advisor = Default::default();
        self.preflight = Default::default();
        Ok(())
    }
    pub(super) fn poll_update(&mut self) {
        if self.updates.task.as_ref().is_some_and(|t| t.is_finished()) {
            let outcome = self
                .updates
                .task
                .take()
                .unwrap()
                .join()
                .map_err(|_| "更新任务异常退出".to_string())
                .and_then(|r| r);
            match outcome {
                Ok(v) => {
                    if let Some(component) = v["component"]
                        .as_str()
                        .filter(|_| v.get("pinned").is_none())
                    {
                        if let Err(e) = self.refresh_installation(component) {
                            self.updates.error = Some(e)
                        }
                    }
                    if v["available"].is_array() || v.get("pinned").is_some() {
                        self.advisor = Default::default();
                    }
                    self.updates.result = v
                }
                Err(e) => self.updates.error = Some(e),
            }
        }
    }
    pub(super) fn update(&mut self, method: &str, params: Value) -> Result<Value> {
        match method {
            "release.run" => {
                #[derive(Deserialize)]
                #[serde(deny_unknown_fields)]
                struct Job {
                    action: String,
                    id: Option<String>,
                }
                let p: Job = super::parse(params)?;
                if !matches!(
                    p.action.as_str(),
                    "check" | "install" | "rollback" | "pin" | "unpin"
                ) || if p.action == "check" {
                    p.id.is_some()
                } else {
                    !p.id.as_deref().is_some_and(catalog::token)
                } {
                    return Err("请指定发布操作与组件 ID".into());
                }
                if self.updates.task.is_some() {
                    return Err("已有更新任务".into());
                }
                if self.loading.is_some() && p.action != "check" {
                    return Err("请等待模型启动完成再更改组件".into());
                }
                if matches!(p.action.as_str(), "install" | "rollback")
                    && (self.downloads.busy()
                        || self.engine.is_some()
                        || self.media.active()
                        || self.agents.studio_busy())
                {
                    return Err("请先停止引擎并暂停下载，运行中的任务不会被打断".into());
                }
                let home = self.home.clone();
                self.release_job(move || execute(&home, &p.action, p.id.as_deref().unwrap_or("")))
            }
            "release.state" if params == json!({}) => {}
            _ => return Err("invalid release request".into()),
        }
        let mut view = summary(&root(&self.home))?;
        view["busy"] = json!(self.updates.task.is_some());
        view["job"] = json!(self.updates.job);
        view["error"] = json!(self.updates.error);
        view["result"] = self.updates.result.clone();
        Ok(view)
    }
}
impl Drop for Manager {
    fn drop(&mut self) {
        if let Some(task) = self.task.take() {
            let _ = task.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn portable_version_requires_the_shipped_files() {
        let dir = Staging(env::temp_dir().join(uuid::Uuid::new_v4().to_string()));
        let entry = format!("fastq4{}", env::consts::EXE_SUFFIX);
        let path = dir.0.join("fastq4").join(&entry);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let lib = path.with_file_name("libfastq4core.so");
        fs::write(&path, b"bin").unwrap();
        fs::write(&lib, b"lib").unwrap();
        let meta = json!({"builds":{"fastq4":{"package":"fastq4-linux-x86_64-sm120",
            "version":"0.1.1","source":"a".repeat(40),
            "files":{(entry):describe(b"bin"),"libfastq4core.so":describe(b"lib")}}}});
        fs::write(dir.0.join(".portable"), meta.to_string()).unwrap();
        assert_eq!(
            portable_build(&dir.0, "fastq4", &path).unwrap()["version"],
            "0.1.1"
        );
        assert!(portable_build(&dir.0, "fastq4", &lib).is_none());
        fs::write(&lib, b"old").unwrap();
        assert!(portable_build(&dir.0, "fastq4", &path).is_none());
    }
    #[test]
    fn portable_metadata_is_advisory_and_bound_to_platform_and_channel() {
        let name = catalog::LINUX_BUNDLE;
        let mut data = json!({"schema":1,"version":"99.0.0","channel":"stable",
            "downloads":{(name):{"bytes":2 * catalog::LIMIT - 1,"sha256":"a".repeat(64)}}});
        let raw = data.to_string();
        let info = portable_info(raw.as_bytes(), "stable", name).unwrap();
        assert_eq!(info["portable"]["newer"], true);
        assert!(info.get("available").is_none());
        assert!(portable_info(raw.as_bytes(), "preview", name).is_err());
        assert!(portable_info(raw.as_bytes(), "stable", "../other").is_err());
        data["downloads"][name]["sha256"] = json!("broken");
        assert!(portable_info(data.to_string().as_bytes(), "stable", name).is_err());
        assert!(portable_info(
            include_bytes!("../../examples/catalog.json"),
            "stable",
            name
        )
        .is_err());
    }
    #[test]
    fn runtime_links_are_verified_and_survive_generation_removal() {
        let dir = Staging(env::temp_dir().join(uuid::Uuid::new_v4().to_string()));
        fs::create_dir(&dir.0).unwrap();
        let source = dir.0.join("source");
        let linked = dir.0.join("linked");
        let content = describe(b"good");
        fs::write(&source, b"oops").unwrap();
        assert!(!link_runtime(&source, &linked, &content).unwrap());
        assert!(!linked.exists());
        fs::write(&source, b"good").unwrap();
        assert!(link_runtime(&source, &linked, &content).unwrap());
        fs::remove_file(source).unwrap();
        assert!(matches_blob(&linked, &content));
    }
    #[test]
    fn bundled_engines_are_updatable_and_archive_limits_are_separate() {
        let mut packages = vec![];
        for name in ENGINES.into_iter().chain(models::MEDIA_ENGINES) {
            let exe = format!("{name}{}", env::consts::EXE_SUFFIX);
            let blob = json!({"sha256":"a".repeat(64),"bytes":1});
            let p: Package = serde_json::from_value(json!({
                "id":format!("{name}-linux-x86_64-sm120"),"kind":"engine","version":"1.0.0",
                "source":"b".repeat(40),"target":{"os":"linux","arch":"x86_64","backend":"cuda",
                "cpu":"baseline","driver":580,"sm":120},"protocol":{"min":1,"max":1},"requires":[],
                "files":[{"file":exe,"content":blob,"full":blob,"deltas":[]}]
            }))
            .unwrap();
            assert_eq!(component(&p).unwrap(), (name, exe));
            packages.push(p);
        }
        let mut feed = Catalog::compose(None, "preview", 1, packages).unwrap();
        let key = "fastllm-hub-linux-x86_64.tar.gz";
        let large = catalog::Blob {
            sha256: "c".repeat(64),
            bytes: 2 * catalog::LIMIT - 1,
        };
        feed.downloads.insert(key.into(), large.clone());
        feed.validate().unwrap();
        feed.downloads
            .insert("fastllm-hub-linux-x86_64-sm70.tar.gz".into(), large.clone());
        feed.downloads.insert(
            "fastllm-hub-linux-x86_64-sm120.tar.gz".into(),
            large.clone(),
        );
        feed.validate().unwrap();
        let mut universal = large.clone();
        universal.bytes = 2 * catalog::LIMIT - 1;
        feed.downloads
            .insert(catalog::LINUX_BUNDLE.into(), universal);
        feed.validate().unwrap();
        feed.downloads.get_mut(catalog::LINUX_BUNDLE).unwrap().bytes += 1;
        assert!(feed.validate().is_err());
        feed.downloads.remove(catalog::LINUX_BUNDLE);
        feed.downloads.get_mut(key).unwrap().bytes += 1;
        assert!(feed.validate().is_err());
        feed.downloads.clear();
        feed.downloads.insert(
            "fastllm-hub-linux-x86_64-sm070.tar.gz".into(),
            large.clone(),
        );
        assert!(feed.validate().is_err());
        feed.downloads.clear();
        feed.downloads.insert("agent.tar.gz".into(), large);
        assert!(feed.validate().is_err());
    }
    #[test]
    fn build_metadata_requires_matching_generation() {
        let folder = uuid::Uuid::new_v4().to_string();
        let dir = Path::new("releases-v1");
        let mut generation: Generation = serde_json::from_value(json!({
            "id":"fastq4-linux-x86_64-sm86","source":"f".repeat(40),"sequence":1,
            "channel":"stable","version":"0.1.0","folder":folder,"entry":"fastq4",
            "files":{"fastq4":{"sha256":"a".repeat(64),"bytes":1}}
        }))
        .unwrap();
        let program = generation.path(dir).unwrap();
        assert!(build_metadata(dir, &generation, Path::new("fastq4")).is_none());
        let old = build_metadata(dir, &generation, &program).unwrap();
        assert!(old["dependencies"].is_null());
        assert!(!old.to_string().contains(&folder));
        generation.dependencies = Some(BTreeMap::from([("cuda".into(), Version::new(13, 0, 0))]));
        let new = build_metadata(dir, &generation, &program).unwrap();
        assert_eq!(new["dependencies"]["cuda"], "13.0.0");
        generation.source = "unexpected".into();
        assert!(build_metadata(dir, &generation, &program).is_none());
    }
    #[test]
    fn builtin_only_when_unconfigured() {
        let dir = env::temp_dir().join(format!("hub-config-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&dir).unwrap();
        let pk = ed25519_dalek::SigningKey::from_bytes(&[32; 32]).verifying_key();
        let builtin = format!("stable:{}", hex::encode(pk.as_bytes()));
        assert!(config(&dir, None).is_err());
        assert!(config(&dir, Some("stable:abc")).is_err());
        let mut c = config(&dir, Some(&builtin)).unwrap();
        assert_eq!(c.channel, "stable");
        c.channel = "preview".into();
        c.offline = Some(dir.clone());
        let file = dir.join("sources.json");
        fs::write(&file, serde_json::to_vec(&c).unwrap()).unwrap();
        assert_eq!(config(&dir, Some(&builtin)).unwrap().offline, c.offline);
        fs::write(&file, "broken").unwrap();
        assert!(config(&dir, Some(&builtin)).is_err());
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn gpu_index_or_unique_uuid() {
        let rows = "0, GPU-aa1, 8.6, 570.1\n1, GPU-aa2, 12.0, 580.5";
        assert_eq!(visible_devices(rows, Some("GPU-aa2")), vec![(120, 580)]);
        assert_eq!(visible_devices(rows, Some("0")), vec![(86, 570)]);
        assert!(visible_devices(rows, Some("GPU-aa")).is_empty());
    }
}
