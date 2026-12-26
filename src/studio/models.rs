use super::{err, hidden, ChildGuard};
use crate::catalog::Result;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    env,
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread,
    time::Duration,
};

pub(super) const ENGINES: [&str; 4] = ["fastq4", "fastnano", "fastdsv41", "fastmuse"];

#[derive(Clone, Deserialize)]
pub struct Model {
    pub family: String,
    pub id: String,
    pub name: String,
    pub file: String,
    pub repo: String,
    pub revision: String,
    pub quant: String,
    pub intro: String,
    pub files: Vec<Part>,
    #[serde(skip)]
    local: Option<PathBuf>,
}
#[derive(Clone, Deserialize, PartialEq, Eq)]
pub struct Part {
    name: String,
    sha256: String,
    size: u64,
}
impl Model {
    #[cfg(any(feature = "release-tools", test))]
    pub(super) fn same_snapshot(&self, other: &Self) -> bool {
        self.id == other.id
            && self.family == other.family
            && self.file == other.file
            && self.repo == other.repo
            && self.revision == other.revision
            && self.quant == other.quant
            && self.files == other.files
            && self.local == other.local
    }

    pub fn kind(&self) -> &'static str {
        match self.family.as_str() {
            "nemo_nano" => "fastnano",
            "deepseek_v41" => "fastdsv41",
            "muse_glimmer" => "fastmuse",
            "qwen4" => "fastq4",
            _ => "unsupported",
        }
    }
    pub fn local(&self) -> bool {
        self.local.is_some()
    }
    pub fn from_directory(dir: &Path) -> Result<Self> {
        let path = dir.canonicalize().map_err(err)?;
        let (id, family, quant, index, required) = if path.join("params.json").is_file()
            && path.join("consolidated.safetensors.index.json").is_file()
        {
            (
                "fastnano",
                "nemo_nano",
                "Safetensors",
                "consolidated.safetensors.index.json",
                &["params.json", "tekken.json"][..],
            )
        } else {
            let config = path.join("config.json");
            if !(1..=64 * 1024 * 1024).contains(&bytes(&config)) {
                return Err("请提供含模型配置和分片索引的目录".into());
            }
            let c: serde_json::Value =
                serde_json::from_reader(File::open(config).map_err(err)?).map_err(err)?;
            let index = "model.safetensors.index.json";
            match c["model_type"].as_str() {
                Some("qwen4_moe") => {
                    let packed = c["quantization_config"]["quant_method"] == "modelopt";
                    (
                        if packed { "fastq4" } else { "fastq4-fp8" },
                        "qwen4",
                        if packed { "NVFP4" } else { "FP8" },
                        index,
                        &["config.json", "tiktoken.model", "tokenizer_config.json"][..],
                    )
                }
                Some("muse_glimmer") => (
                    "fastmuse",
                    "muse_glimmer",
                    "FP8 Block",
                    index,
                    &["config.json", "tokenizer.json"][..],
                ),
                Some("deepseek_v41") => (
                    "fastdsv41",
                    "deepseek_v41",
                    "Safetensors",
                    index,
                    &["config.json", "tokenizer.json"][..],
                ),
                _ => return Err("不支持的模型架构".into()),
            }
        };
        let files = local_parts(&path, index, required).ok_or("模型分片或分词器不完整")?;
        Ok(Self {
            id: id.into(),
            family: family.into(),
            name: path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            file: id.into(),
            repo: String::new(),
            revision: String::new(),
            quant: quant.into(),
            intro: "命令行挂载的本地权重".into(),
            files,
            local: Some(path),
        })
    }
    pub fn catalog(_home: &Path) -> Result<Vec<Model>> {
        #[cfg(feature = "release-tools")]
        let custom = super::updates::active_binary(_home, "models")
            .map(fs::read)
            .transpose()
            .map_err(err)?;
        #[cfg(not(feature = "release-tools"))]
        let custom: Option<Vec<u8>> = None;
        let mut models =
            Self::parse_index(custom.as_deref().unwrap_or(include_bytes!("models.json")))?;
        for model in &mut models {
            let var = match model.id.as_str() {
                "fastq4" => "FASTLLM_HUB_QWEN4_DIR".into(),
                "fastq4-fp8" => "FASTLLM_HUB_QWEN4_FP8_DIR".into(),
                id => format!("FASTLLM_HUB_{}_DIR", id.to_ascii_uppercase()),
            };
            if let Some(dir) = env::var_os(var).map(PathBuf::from) {
                model.files = if dir.is_absolute() {
                    Self::from_directory(&dir)
                        .ok()
                        .filter(|m| m.id == model.id)
                        .map(|m| m.files)
                        .unwrap_or_default()
                } else {
                    Vec::new()
                };
                model.local = Some(dir);
                model.revision.clear();
                model.repo.clear();
                model.intro = "节点管理员提供的本地权重，Hub 不会修改原目录。".into();
            }
        }
        Ok(models)
    }
    pub(super) fn parse_index(bytes: &[u8]) -> Result<Vec<Model>> {
        if bytes.len() > 4 * 1024 * 1024 {
            return Err("模型清单过大".into());
        }
        let models: Vec<Model> = serde_json::from_slice(bytes).map_err(err)?;
        let safe = |s: &str| {
            !s.is_empty()
                && s.len() <= 160
                && s.as_bytes()[0].is_ascii_alphanumeric()
                && s.bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c))
                && !s.contains("..")
                && !s.ends_with('.')
        };
        let sha = |s: &str, n: usize| {
            s.len() == n
                && s.bytes()
                    .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
        };
        let mut ids = std::collections::BTreeSet::new();
        let mut dirs = std::collections::BTreeSet::new();
        if models.is_empty() || models.len() > 128 {
            return Err("模型清单数量无效".into());
        }
        for m in &models {
            if !crate::catalog::token(&m.id)
                || m.kind() == "unsupported"
                || !ids.insert(&m.id)
                || !safe(&m.file)
                || [".part", ".lock", ".invalid"]
                    .iter()
                    .any(|x| m.file.to_ascii_lowercase().ends_with(x))
                || !dirs.insert(m.file.to_ascii_lowercase())
                || m.repo.split('/').count() != 2
                || !m.repo.split('/').all(safe)
                || !sha(&m.revision, 40)
                || m.files.len() > 2048
                || m.name.len() > 160
                || m.intro.len() > 512
                || m.quant.len() > 80
            {
                return Err("模型清单标识、目录或 ModelScope 版本无效".into());
            }
            let mut files = std::collections::BTreeSet::new();
            for f in &m.files {
                if !safe(&f.name)
                    || !files.insert(f.name.to_ascii_lowercase())
                    || !sha(&f.sha256, 64)
                    || f.size == 0
                    || f.size > 1 << 40
                    || !(f.name.ends_with(".safetensors")
                        || f.name.ends_with(".json")
                        || matches!(
                            f.name.as_str(),
                            "LICENSE"
                                | "LICENSE.md"
                                | "USAGE_POLICY.md"
                                | "tiktoken.model"
                                | "chat_template.jinja"
                        ))
                {
                    return Err("无效模型文件名、大小或摘要".into());
                }
            }
            let required = match m.family.as_str() {
                "nemo_nano" => [
                    "params.json",
                    "consolidated.safetensors.index.json",
                    "tekken.json",
                ],
                "qwen4" => [
                    "config.json",
                    "model.safetensors.index.json",
                    "tiktoken.model",
                ],
                _ => [
                    "config.json",
                    "model.safetensors.index.json",
                    "tokenizer.json",
                ],
            };
            if !required.iter().all(|n| files.contains(*n))
                || !files.iter().any(|f| f.ends_with(".safetensors"))
            {
                return Err("权重或配置不完整".into());
            }
        }
        Ok(models)
    }
    pub fn size(&self) -> u64 {
        self.files.iter().map(|f| f.size).sum()
    }
    pub fn staged(&self, dir: &Path) -> PathBuf {
        dir.join(format!("{}.part", self.file))
    }
    pub fn progress(&self, dir: &Path) -> u64 {
        if self.local() {
            return 0;
        }
        let staging = self.staged(dir);
        if !staging.is_dir() {
            return 0;
        }
        self.files
            .iter()
            .map(|f| bytes(&staging.join(&f.name)).min(f.size))
            .sum()
    }
    pub fn installed(&self, path: &Path) -> bool {
        if self.local() {
            return self.complete(path);
        }
        !path.is_symlink()
            && self.complete(path)
            && !path.join(".invalid").try_exists().unwrap_or(true)
            && self.check_marker(path).is_ok()
    }
    pub fn complete(&self, path: &Path) -> bool {
        !self.files.is_empty()
            && path.is_dir()
            && self.files.iter().all(|f| {
                let p = path.join(&f.name);
                (self.local() || !p.is_symlink()) && bytes(&p) == f.size
            })
    }
    // Only preconfigured local directories and verified downloads are launchable.
    pub fn path(&self, dir: &Path) -> PathBuf {
        if let Some(p) = &self.local {
            return p.clone();
        }
        dir.join(&self.file)
    }
}
// Operator-provided directories are read-only. Inspect their index once, and
// recheck file sizes on launch. No user-supplied paths in the control API.
fn local_parts(path: &Path, index: &str, required: &[&str]) -> Option<Vec<Part>> {
    if !path.is_absolute() || bytes(&path.join(index)) > 64 * 1024 * 1024 {
        return None;
    }
    #[derive(Deserialize)]
    struct Index {
        weight_map: std::collections::HashMap<String, String>,
    }
    let manifest: Index =
        serde_json::from_reader(std::io::BufReader::new(File::open(path.join(index)).ok()?))
            .ok()?;
    let mut names = manifest
        .weight_map
        .into_values()
        .collect::<std::collections::BTreeSet<_>>();
    if names.is_empty()
        || names
            .iter()
            .any(|n| !n.ends_with(".safetensors") || n.contains(['/', '\\', ':']))
    {
        return None;
    }
    names.extend(required.iter().map(|s| s.to_string()));
    names.insert(index.to_string());
    names
        .into_iter()
        .map(|name| {
            let size = bytes(&path.join(&name));
            (size > 0).then_some(Part {
                name,
                size,
                sha256: String::new(),
            })
        })
        .collect()
}

#[cfg(target_os = "linux")]
pub(super) fn free_space(dir: &Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    let path = std::ffi::CString::new(dir.as_os_str().as_bytes()).ok()?;
    let mut st = std::mem::MaybeUninit::<libc::statvfs>::uninit();
    // statvfs initializes the output on success. The path outlives the call.
    unsafe {
        if libc::statvfs(path.as_ptr(), st.as_mut_ptr()) != 0 {
            return None;
        }
        let st = st.assume_init();
        Some(st.f_bavail.saturating_mul(st.f_frsize))
    }
}
#[cfg(windows)]
pub(super) fn free_space(dir: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    let path = dir.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>();
    let mut free = 0;
    // The UTF-16 buffer is NUL terminated and the other outputs are optional.
    let ok = unsafe {
        windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(
            path.as_ptr(),
            &mut free,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    (ok != 0).then_some(free)
}
#[cfg(not(any(windows, target_os = "linux")))]
pub(super) fn free_space(_: &Path) -> Option<u64> {
    None
}

impl Model {
    pub(super) fn lock(&self, dir: &Path, exclusive: bool) -> Result<File> {
        fs::create_dir_all(dir).map_err(err)?;
        let file = File::options()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(dir.join(format!("{}.lock", self.file)))
            .map_err(err)?;
        if exclusive {
            file.try_lock()
        } else {
            file.try_lock_shared()
        }
        .map_err(|_| "模型正在被另一个任务使用")?;
        Ok(file)
    }
    // A missing marker is valid for manually installed weights.
    fn check_marker(&self, path: &Path) -> Result<bool> {
        let marker = path.join(".fastllm-hub");
        let meta = match marker.symlink_metadata() {
            Ok(meta) => meta,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
            Err(e) => return Err(err(e)),
        };
        if !meta.is_file()
            || meta.len() != self.revision.len() as u64
            || fs::read_to_string(marker).map_err(err)? != self.revision
        {
            return Err("本地权重版本与当前模型清单不一致".into());
        }
        Ok(true)
    }
    pub(super) fn managed(&self, dir: &Path) -> bool {
        let path = self.path(dir);
        !self.local() && !path.is_symlink() && self.check_marker(&path).unwrap_or(false)
    }
    pub(super) fn verify(&self, dir: &Path, cancel: &AtomicBool) -> Result<()> {
        let _lock = self.lock(dir, true)?;
        if self.local() {
            return Err("本地挂载模型不在下载清单中".into());
        }
        let folder = self.path(dir);
        if folder.is_symlink() {
            return Err("检测到外部链接".into());
        }
        let managed = self.check_marker(&folder)?;
        let guard = folder.join(".invalid");
        if managed && !guard.try_exists().map_err(err)? {
            File::create_new(&guard).map_err(err)?;
        }
        for p in &self.files {
            let file = folder.join(&p.name);
            if file.is_symlink() {
                return Err("检测到外部链接".into());
            }
            p.check(&file, cancel)
                .map_err(|e| format!("{} · {e}", p.name))?;
        }
        if managed {
            fs::remove_file(guard).map_err(err)?;
        }
        Ok(())
    }
    pub(super) fn remove(&self, dir: &Path, partial: bool) -> Result<()> {
        let _lock = self.lock(dir, true)?;
        if self.local() || (!partial && !self.managed(dir)) {
            return Err("仅能移除由 Hub 下载的权重".into());
        }
        let path = if partial {
            self.staged(dir)
        } else {
            self.path(dir)
        };
        if path.is_symlink() {
            return Err("目录为外部链接".into());
        }
        for entry in fs::read_dir(&path).map_err(err)? {
            let e = entry.map_err(err)?;
            let name = e.file_name();
            if !e.file_type().map_err(err)?.is_file()
                || !(name == ".invalid"
                    || name == ".fastllm-hub"
                    || self.files.iter().any(|f| name == f.name.as_str()))
            {
                return Err("目录含其他文件，已保留全部内容".into());
            }
        }
        if path.join(".invalid").is_file() {
            fs::remove_file(path.join(".invalid")).map_err(err)?;
        }
        // The check above rejects directories and unknown names. Never recursively
        // delete an operator-owned folder, even if a file was added concurrently.
        for p in &self.files {
            let file = path.join(&p.name);
            if file.exists() {
                fs::remove_file(file).map_err(err)?
            }
        }
        let marker = path.join(".fastllm-hub");
        if marker.exists() {
            fs::remove_file(marker).map_err(err)?
        }
        fs::remove_dir(path).map_err(err)
    }
}

impl Part {
    pub fn check(&self, path: &Path, cancel: &AtomicBool) -> Result<()> {
        let mut f = File::open(path).map_err(err)?;
        if f.metadata().map_err(err)?.len() != self.size {
            return Err("文件大小与模型清单不一致".into());
        }
        let mut h = Sha256::new();
        let mut buf = vec![0; 1024 * 1024];
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err("已取消".into());
            }
            let n = f.read(&mut buf).map_err(err)?;
            if n == 0 {
                break;
            }
            h.update(&buf[..n]);
        }
        if format!("{:x}", h.finalize()) != self.sha256 {
            return Err("SHA-256 校验失败，拒绝加载该文件".into());
        }
        Ok(())
    }
}
pub fn data_home() -> Result<PathBuf> {
    if let Some(val) = env::var_os("FASTLLM_HUB_HOME") {
        return Ok(val.into());
    }
    if cfg!(windows) {
        return env::var_os("LOCALAPPDATA")
            .map(|p| PathBuf::from(p).join("FastLLM Hub"))
            .ok_or("未找到 LOCALAPPDATA".into());
    }
    if let Some(p) = env::var_os("XDG_DATA_HOME") {
        return Ok(PathBuf::from(p).join("fastllm-hub"));
    }
    env::var_os("HOME")
        .map(|p| PathBuf::from(p).join(".local/share/fastllm-hub"))
        .ok_or("未找到用户数据目录".into())
}
pub fn program(home: &Path, kind: &str) -> Option<PathBuf> {
    if let Some(p) = env::var_os(format!("FASTLLM_HUB_{}", kind.to_ascii_uppercase())) {
        return Some(PathBuf::from(p)).filter(|p| p.is_absolute() && p.is_file());
    }
    #[cfg(feature = "release-tools")]
    if let Some(exe) = super::updates::active_binary(home, kind) {
        return Some(exe);
    }
    let name = format!("{}{}", kind, env::consts::EXE_SUFFIX);
    let mut candidates = vec![home.join("engines").join(kind).join(&name)];
    if let Ok(p) = env::current_exe() {
        if let Some(d) = p.parent() {
            candidates.push(d.join("engines").join(kind).join(&name));
        }
    }
    candidates.into_iter().find(|p| p.is_file())
}
/// Isolate the loader search path to the selected engine process and its Launch probes.
pub(super) fn engine_command(path: &Path) -> Result<Command> {
    let mut cmd = Command::new(path);
    if let Some(parent) = path.parent().filter(|d| d.join(".hub-verified").is_file()) {
        let key = if cfg!(windows) {
            "PATH"
        } else {
            "LD_LIBRARY_PATH"
        };
        let existing = env::var_os(key).unwrap_or_default();
        let paths = std::iter::once(parent.to_path_buf())
            .chain(env::split_paths(&existing).filter(|d| d.is_absolute()));
        cmd.env(key, env::join_paths(paths).map_err(err)?);
    }
    Ok(cmd)
}
fn bytes(path: &Path) -> u64 {
    fs::metadata(path)
        .ok()
        .filter(|m| m.is_file())
        .map(|m| m.len())
        .unwrap_or(0)
}

pub fn download(
    model: &Model,
    dir: &Path,
    cancel: Arc<AtomicBool>,
    verifying: Arc<AtomicBool>,
) -> Result<()> {
    fs::create_dir_all(dir).map_err(err)?;
    let dest = dir.join(&model.file);
    let stage = model.staged(dir);
    let _lock = model.lock(dir, true)?;
    if dest.exists() {
        return Err("目标目录已存在，请先检查模型目录".into());
    }
    if stage.is_symlink() {
        return Err("临时目录不能是符号链接".into());
    }
    fs::create_dir_all(&stage).map_err(err)?;
    if let Some(free) = free_space(dir) {
        let need = model.size().saturating_sub(model.progress(dir));
        if free < need {
            return Err(format!(
                "剩余磁盘空间不足，需要 {:.1} GiB，可用 {:.1} GiB",
                need as f64 / 1073741824.,
                free as f64 / 1073741824.
            ));
        }
    }
    for part in &model.files {
        if cancel.load(Ordering::Relaxed) {
            return Err("已暂停".into());
        }
        let temp = stage.join(&part.name);
        if temp.is_symlink() {
            return Err("临时文件不能是符号链接".into());
        }
        if bytes(&temp) < part.size {
            let url = format!(
                "https://www.modelscope.cn/models/{}/resolve/{}/{}",
                model.repo, model.revision, part.name
            );
            fetch(&url, &temp, part.size, &cancel)?;
        }
        verifying.store(true, Ordering::Relaxed);
        if let Err(reason) = part.check(&temp, &cancel) {
            if !cancel.load(Ordering::Relaxed) && bytes(&temp) >= part.size {
                fs::rename(
                    &temp,
                    dir.join(format!("{}.invalid-{}", part.name, uuid::Uuid::new_v4())),
                )
                .map_err(err)?;
            }
            return Err(format!("{} · {reason}", part.name));
        }
        verifying.store(false, Ordering::Relaxed);
    }
    if cancel.load(Ordering::Relaxed) {
        return Err("已暂停".into());
    }
    if dest.exists() {
        return Err("目标目录已存在，已保留原文件".into());
    }
    let marker = stage.join(".fastllm-hub");
    if marker.exists() {
        fs::remove_file(&marker).map_err(err)?;
    }
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(marker)
        .and_then(|mut f| std::io::Write::write_all(&mut f, model.revision.as_bytes()))
        .map_err(err)?;
    fs::rename(stage, dest).map_err(err)
}

pub(super) fn curl() -> Result<PathBuf> {
    Ok(if cfg!(windows) {
        PathBuf::from(env::var_os("SystemRoot").ok_or("缺少 SystemRoot")?).join("System32/curl.exe")
    } else {
        PathBuf::from("curl")
    })
}
fn fetch(url: &str, temp: &Path, size: u64, cancel: &AtomicBool) -> Result<()> {
    let mut cmd = Command::new(curl()?);
    hidden(&mut cmd);
    cmd.args([
        "--disable",
        "--proto",
        "=https",
        "--proto-redir",
        "=https",
        "--fail",
        "--silent",
        "--location",
        "--max-redirs",
        "6",
        "--retry",
        "3",
        "--retry-delay",
        "2",
        "--retry-max-time",
        "300",
        "--connect-timeout",
        "25",
        "--speed-limit",
        "1024",
        "--speed-time",
        "120",
        "--continue-at",
        "-",
        "--max-filesize",
        &size.to_string(),
        "--output",
    ])
    .arg(temp)
    .arg(url)
    .stdin(Stdio::null())
    .stdout(Stdio::null())
    .stderr(Stdio::null());
    let mut worker = ChildGuard::launch(&mut cmd).map_err(|e| format!("不能启动系统 curl：{e}"))?;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err("已暂停".into());
        }
        if let Some(status) = worker.0.try_wait().map_err(err)? {
            if !status.success() {
                return Err(format!(
                    "下载中断，curl 退出码 {}。检查网络后可继续下载",
                    status.code().unwrap_or(-1)
                ));
            }
            break;
        }
        thread::sleep(Duration::from_millis(120));
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn corrupt_managed_weights_stay_blocked_until_verified() {
        let root = env::temp_dir().join(format!("fh-model-{}", uuid::Uuid::new_v4()));
        let mut m = Model::parse_index(include_bytes!("models.json"))
            .unwrap()
            .remove(0);
        m.files = vec![Part {
            name: "config.json".into(),
            size: 2,
            sha256: format!("{:x}", Sha256::digest(b"{}")),
        }];
        let path = m.path(&root);
        fs::create_dir_all(&path).unwrap();
        fs::write(path.join(".fastllm-hub"), &m.revision).unwrap();
        let file = path.join("config.json");
        fs::write(&file, b"[]").unwrap();
        let cancel = AtomicBool::new(false);
        let lock = m.lock(&root, false).unwrap();
        assert!(m.remove(&root, false).is_err());
        assert!(m.verify(&root, &cancel).is_err());
        drop(lock);
        assert!(m.verify(&root, &cancel).is_err());
        assert!(!m.installed(&path));
        fs::write(&file, b"{}").unwrap();
        assert!(!m.installed(&path));
        m.verify(&root, &cancel).unwrap();
        assert!(m.installed(&path));
        let mut other = m.clone();
        other.intro = "new description".into();
        assert!(other.same_snapshot(&m));
        other.revision = "f".repeat(40);
        assert!(!other.same_snapshot(&m));
        assert!(!other.installed(&path));
        assert!(other.verify(&root, &cancel).is_err());
        assert!(other.remove(&root, false).is_err());
        assert!(m.installed(&path));
        fs::write(path.join("keep"), b"mine").unwrap();
        assert!(m.remove(&root, false).is_err());
        assert!(file.is_file());
        fs::remove_file(path.join("keep")).unwrap();
        m.remove(&root, false).unwrap();
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn muse_requires_tokenizer_and_identifies_dense_weights() {
        let dir = env::temp_dir().join(format!("fh-muse-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("config.json"), r#"{"model_type":"muse_glimmer"}"#).unwrap();
        fs::write(
            dir.join("model.safetensors.index.json"),
            r#"{"weight_map":{"one":"part.safetensors"}}"#,
        )
        .unwrap();
        fs::write(dir.join("part.safetensors"), "data").unwrap();
        assert!(Model::from_directory(&dir).is_err());
        fs::write(dir.join("tokenizer.json"), "{}").unwrap();
        let m = Model::from_directory(&dir).unwrap();
        assert_eq!(m.kind(), "fastmuse");
        assert_eq!(m.id, "fastmuse");
        assert!(m.installed(&dir));
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn local_index_requires_files_and_rejects_paths_outside_model_dir() {
        let dir = env::temp_dir().join(format!("fh-model-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&dir).unwrap();
        let index = "weights.index.json";
        let read = || local_parts(&dir, index, &["config.json"]);
        let set = |part: &str| {
            fs::write(
                dir.join(index),
                serde_json::json!({"weight_map":{"one":part,"two":part}}).to_string(),
            )
            .unwrap()
        };
        set("part.safetensors");
        assert!(read().is_none());
        fs::write(dir.join("config.json"), "{}").unwrap();
        fs::write(dir.join("part.safetensors"), "data").unwrap();
        assert_eq!(read().unwrap().len(), 3);
        set("./part.safetensors");
        assert!(read().is_none());
        fs::remove_dir_all(dir).unwrap();
    }
}
