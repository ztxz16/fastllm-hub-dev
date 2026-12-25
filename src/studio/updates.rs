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
    process::{Command, Stdio},
    thread::{self, JoinHandle},
};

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
fn cfg(dir: &Path) -> Result<Config> {
    let c: Config = read_json(&dir.join("sources.json"))
        .map_err(|_| "请先用 update init 配置受信任的发布公钥")?;
    if !matches!(c.channel.as_str(), "preview" | "stable")
        || !safe_repo(&c.github)
        || c.modelscope.as_deref().is_some_and(|s| !safe_repo(s))
        || c.offline.as_ref().is_some_and(|d| !d.is_absolute())
    {
        return Err("发布源配置无效".into());
    }
    Ok(c)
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
    let bytes: [u8; 32] = hex::decode(&public_key)
        .map_err(err)?
        .try_into()
        .map_err(|_| "请提供十六进制 Ed25519 公钥")?;
    let pk = ed25519_dalek::VerifyingKey::from_bytes(&bytes).map_err(err)?;
    if pk.is_weak()
        || !matches!(channel, "preview" | "stable")
        || !safe_repo(github)
        || mirror.is_some_and(|s| !safe_repo(s))
    {
        return Err("发布公钥、频道或仓库名无效".into());
    }
    let c = Config {
        channel: channel.into(),
        public_key,
        github: github.into(),
        modelscope: mirror.map(Into::into),
        offline: offline.map(Path::canonicalize).transpose().map_err(err)?,
    };
    if c.offline.as_ref().is_some_and(|p| !p.is_dir()) {
        return Err("离线发布目录不存在".into());
    }
    atomic(&dir, "sources.json", &serde_json::to_vec(&c).map_err(err)?)
}

impl Config {
    fn origins(&self) -> Vec<String> {
        if self.offline.is_some() {
            return vec![String::new()];
        }
        let tag = if self.channel == "stable" {
            "latest/download"
        } else {
            "download/hub-preview"
        };
        let mut urls = vec![format!("https://github.com/{}/releases/{tag}", self.github)];
        if let Some(repo) = &self.modelscope {
            urls.push(format!(
                "https://www.modelscope.cn/models/{repo}/resolve/master/{}",
                self.channel
            ))
        }
        urls
    }
    fn get(&self, origin: &str, name: &str, max: u64, dir: &Path) -> Result<Vec<u8>> {
        if let Some(local) = &self.offline {
            let p = local.join(name);
            return read(
                &if p.exists() {
                    p
                } else {
                    local.join("objects").join(name)
                },
                max,
            );
        }
        let file = dir.join(format!(".fetch-{}", uuid::Uuid::new_v4()));
        let mut cmd = Command::new(models::curl()?);
        hidden(&mut cmd);
        let result = cmd
            .args([
                "-q",
                "-fsSL",
                "--proto",
                "=https",
                "--proto-redir",
                "=https",
                "--retry",
                "2",
                "--connect-timeout",
                "10",
                "--max-time",
                if max > LIMIT { "900" } else { "45" },
                "--max-filesize",
                &max.to_string(),
                "--output",
            ])
            .arg(&file)
            .arg(format!("{origin}/{name}"))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map_err(err)
            .and_then(|s| {
                if s.success() {
                    read(&file, max)
                } else {
                    Err(format!("下载 {name} 失败，请检查发布源和网络"))
                }
            });
        let _ = fs::remove_file(file);
        result
    }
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
    fn refresh(&self, dir: &Path, state: &mut Store) -> Result<Catalog> {
        let mut failures = vec![];
        for url in self.origins() {
            let fetch = || -> Result<(Catalog, Vec<u8>, Vec<u8>)> {
                let raw = self.get(&url, "catalog.json", LIMIT, dir)?;
                let sig = self.get(&url, "catalog.sig", 256, dir)?;
                Ok((self.verified(&raw, &sig, state)?, raw, sig))
            };
            match fetch() {
                Ok((cat, raw, sig)) => {
                    let digest = describe(&raw).sha256;
                    atomic(dir, &format!("{digest}.json"), &raw)?;
                    atomic(dir, &format!("{digest}.sig"), &sig)?;
                    state
                        .floors
                        .insert(self.channel.clone(), (cat.sequence, digest));
                    save(dir, state)?;
                    return Ok(cat);
                }
                Err(e) => failures.push(e),
            }
        }
        Err(failures.join(" · "))
    }
    fn object(&self, dir: &Path, b: &catalog::Blob) -> Result<u64> {
        let objects = dir.join("objects");
        fs::create_dir_all(&objects).map_err(err)?;
        if matches_blob(&objects.join(&b.sha256), b) {
            return Ok(0);
        }
        for url in self.origins() {
            if let Ok(data) = self.get(&url, &b.sha256, b.bytes, dir) {
                if describe(&data) == *b {
                    atomic(&objects, &b.sha256, &data)?;
                    return Ok(b.bytes);
                }
            }
        }
        Err(format!("找不到通过 SHA-256 校验的发布对象 {}", b.sha256))
    }
}

fn component(p: &Package) -> Result<(&str, String)> {
    let suffix = env::consts::EXE_SUFFIX;
    let name = match p.kind {
        Kind::Engine => ENGINES
            .into_iter()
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
    let mut out = vec![];
    hidden(&mut cmd);
    let Ok(rows) = planner::run(
        cmd.args([
            "--query-gpu=index,uuid,compute_cap,driver_version",
            "--format=csv,noheader,nounits",
        ]),
        None,
    ) else {
        return out;
    };
    for line in rows.lines() {
        let cols = line.split(',').map(str::trim).collect::<Vec<_>>();
        if let [id, uuid, sm, driver] = cols.as_slice() {
            if visible
                .as_ref()
                .is_some_and(|s| !s.split(',').any(|v| v.trim() == *id || v.trim() == *uuid))
            {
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
    } else if ENGINES.contains(&name) {
        if env::var_os(format!("FASTLLM_HUB_{}", name.to_ascii_uppercase())).is_some() {
            return Err("该引擎由节点管理员指定，无法切换".into());
        }
        let d = planner::probe(path, name, None)?;
        if d["sm"] != sm && d["sm"] != 0 {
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

fn install(dir: &Path, id: &str, c: &Config, state: &mut Store) -> Result<Value> {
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
    let space: u64 = required
        .iter()
        .map(|f| f.content.bytes + f.full.bytes)
        .sum();
    if models::free_space(dir).is_some_and(|free| free < space) {
        return Err("磁盘剩余空间不足以暂存并安装组件".into());
    }
    let versions = dir.join("versions");
    fs::create_dir_all(&versions).map_err(err)?;
    let folder = uuid::Uuid::new_v4().to_string();
    let stage = Staging(versions.join(format!(".stage-{folder}")));
    fs::create_dir(&stage.0).map_err(err)?;
    let mut files = BTreeMap::new();
    let mut bytes = 0;
    let prior_path = prior.and_then(|g| g.path(dir).ok());
    for f in required {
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
                c.object(dir, &d.patch)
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
                    bytes += c.object(dir, &f.full)?;
                    release::restore(f, &objects, None)?
                }
            };
            write_new(&output, &raw)?;
        }
        if !matches_blob(&output, &f.content) {
            return Err("最终文件校验失败".into());
        }
        #[cfg(unix)]
        if f.file == entry && p.kind != Kind::Models {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&output, fs::Permissions::from_mode(0o700)).map_err(err)?;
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
pub fn active_binary(home: &Path, name: &str) -> Option<PathBuf> {
    let dir = root(home);
    let state = store(&dir).ok()?;
    let current = state.slots.get(name)?.active.as_ref()?;
    current.verify(&dir).ok()
}
pub fn selected(name: &str) -> Result<PathBuf> {
    active_binary(&models::data_home()?, name).ok_or("未安装该组件或完整性校验失败".into())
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
    let _lock = lock(&dir)?;
    let mut state = store(&dir)?;
    match action {
        "check" => {
            let c = cfg(&dir)?;
            let cat = c.refresh(&dir, &mut state)?;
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
                let bytes: u64 = package_files(&cat, p)?.iter().map(|f| f.full.bytes).sum();
                available.push(json!({
                    "id": p.id, "name": name, "kind": p.kind, "sm": p.target.sm,
                    "version": p.version, "source": p.source, "bytes": bytes,
                    "installed": active.is_some_and(|v| v.version == p.version && v.id == p.id),
                }));
            }
            Ok(json!({
                "available": available, "sequence": cat.sequence, "expires": cat.expires,
                "channel": cat.channel, "count": cat.packages.len(),
            }))
        }
        "install" => install(&dir, id, &cfg(&dir)?, &mut state),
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
    let conf = cfg(dir).ok();
    let channel = conf.as_ref().map(|c| c.channel.as_str());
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
        "configured": conf.is_some(), "channel": channel,
        "sequence": channel.and_then(|ch| s.floors.get(ch).map(|v| v.0)),
        "offline": conf.as_ref().is_some_and(|c| c.offline.is_some()),
        "slots": slots, "hub": env!("CARGO_PKG_VERSION"),
    }))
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
    pub(super) fn refresh_installation(&mut self, component: &str) -> Result<()> {
        if component == "models" {
            let mut next = Model::catalog(&self.home)?;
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
            if self
                .download_error
                .as_ref()
                .is_some_and(|(id, _)| !unchanged(id))
            {
                self.download_error = None;
            }
            self.models = next;
        } else if let Some(kind) = ENGINES.into_iter().find(|&k| k == component) {
            self.programs.remove(kind);
            if let Some(path) = models::program(&self.home, kind) {
                self.programs.insert(kind, path);
            }
        } else {
            return Ok(());
        }
        self.planner.invalidate();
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
                if matches!(p.action.as_str(), "install" | "rollback")
                    && (self.download.is_some()
                        || self.loading.is_some()
                        || self.engine.is_some()
                        || self.agents.studio_busy())
                {
                    return Err("请先停止引擎并暂停下载，运行中的任务不会被打断".into());
                }
                let home = self.home.clone();
                self.updates.job = uuid::Uuid::new_v4().to_string();
                self.updates.result = Value::Null;
                self.updates.error = None;
                self.updates.task = Some(thread::spawn(move || {
                    execute(&home, &p.action, p.id.as_deref().unwrap_or(""))
                }))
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
