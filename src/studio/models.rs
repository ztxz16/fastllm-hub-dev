use super::{err, hidden, ChildGuard};
use crate::catalog::Result;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    env,
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
        Mutex,
    },
    thread,
    time::Duration,
};

pub(super) const ENGINES: [&str; 5] = [
    "fastq4",
    "fastnano",
    "fastdsv41",
    "fastmuse",
    "fasthy4flash",
];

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
    pub(super) local: Option<PathBuf>,
    #[serde(skip)]
    pub(super) root: Option<PathBuf>,
    #[serde(skip)]
    pub(super) draft: Option<PathBuf>,
    #[serde(skip)]
    pub(super) imported: bool,
}
#[derive(Clone, Deserialize, PartialEq, Eq)]
pub struct Part {
    name: String,
    sha256: String,
    size: u64,
}
#[path = "reuse.rs"]
mod reuse;
pub(super) use reuse::Reuse;
use reuse::{detach_partial, identity};
impl Model {
    pub(super) fn contained(&self, dir: &Path) -> bool {
        dir.canonicalize().is_ok_and(|base| {
            self.files.iter().all(|p| {
                dir.join(&p.name)
                    .canonicalize()
                    .is_ok_and(|file| file.starts_with(&base))
            })
        })
    }
    pub(super) fn disk_bytes(
        &self,
        dir: &Path,
        seen: &mut BTreeSet<(u64, u64)>,
        reuse: &Reuse,
    ) -> u64 {
        [self.path(dir), self.staged(dir)]
            .iter()
            .filter(|d| d.is_dir())
            .map(|base| {
                self.files
                    .iter()
                    .map(|p| {
                        let file = base.join(&p.name);
                        let n = bytes(&file);
                        if n == p.size
                            && reuse.duplicate(p)
                            && identity(&file).is_some_and(|(key, _)| !seen.insert(key))
                        {
                            return 0;
                        }
                        n
                    })
                    .sum::<u64>()
            })
            .sum()
    }
    pub(super) fn base<'a>(&'a self, dir: &'a Path) -> &'a Path {
        self.root.as_deref().unwrap_or(dir)
    }
    pub(super) fn is_draft(&self) -> bool {
        matches!(self.id.as_str(), "fastq4-dflash2" | "fastmuse-dflash2")
    }
    pub(super) fn draft_id(&self) -> Option<&'static str> {
        match self.id.as_str() {
            "fastq4" | "fastq4-fp8" => Some("fastq4-dflash2"),
            "fastmuse" => Some("fastmuse-dflash2"),
            _ => None,
        }
    }
    pub(super) fn draft_key(kind: &str) -> Option<&'static str> {
        match kind {
            "fastq4" => Some("FASTLLM_HUB_FASTQ4_DFLASH_DIR"),
            "fastmuse" => Some("FASTLLM_HUB_FASTMUSE_DFLASH_DIR"),
            _ => None,
        }
    }
    pub(super) fn set_draft(cmd: &mut Command, kind: &str, path: Option<&Path>) {
        if let Some(key) = Self::draft_key(kind) {
            cmd.env_remove(key);
            if let Some(p) = path {
                cmd.env(key, p);
            }
        }
    }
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
            && self.root == other.root
    }

    pub fn kind(&self) -> &'static str {
        match self.family.as_str() {
            "nemo_nano" => "fastnano",
            "deepseek_v41" => "fastdsv41",
            "hy_v4_flash" => "fasthy4flash",
            "muse_glimmer" => "fastmuse",
            "qwen4" => "fastq4",
            _ => "unsupported",
        }
    }
    pub fn local(&self) -> bool {
        self.local.is_some()
    }
    pub fn from_directory(dir: &Path) -> Result<Self> {
        Self::recognize(dir, false)
    }
    pub(super) fn scan_directory(dir: &Path) -> Result<Self> {
        Self::recognize(dir, true)
    }
    fn recognize(dir: &Path, scan: bool) -> Result<Self> {
        let path = super::storage::canonical(dir)?;
        let invalid = "模型规格与当前支持的变体不符";
        let (id, family, quant, index, required) = if path.join("params.json").is_file()
            && path.join("consolidated.safetensors.index.json").is_file()
        {
            if scan {
                let p = path.join("params.json");
                if !(1..=64 * 1024 * 1024).contains(&bytes(&p)) {
                    return Err(invalid.into());
                }
                let c: serde_json::Value =
                    serde_json::from_reader(File::open(p).map_err(err)?).map_err(err)?;
                if c["dim"] != 3072 || c["n_layers"] != 72 || c["vocab_size"] != 262144 {
                    return Err(invalid.into());
                }
            }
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
            let hy = c["model_type"] == "hy_v4_flash";
            if scan || hy {
                let (hidden, vocab, layers) = match c["model_type"].as_str() {
                    Some("qwen4_moe")
                        if matches!(
                            c["quantization_config"]["quant_method"].as_str(),
                            Some("modelopt" | "fp8")
                        ) =>
                    {
                        (2048, 248320, 40)
                    }
                    Some("muse_glimmer") => (6656, 202048, 52),
                    Some("deepseek_v41") => (5120, 129280, 40),
                    Some("hy_v4_flash") if c["text_config"]["n_routed_experts"] == 512 => {
                        (3072, 120832, 42)
                    }
                    _ => return Err(invalid.into()),
                };
                let text = c.get("text_config").unwrap_or(&c);
                if text["hidden_size"] != hidden
                    || text["vocab_size"] != vocab
                    || text["num_hidden_layers"] != layers
                {
                    return Err(invalid.into());
                }
            }
            match c["model_type"].as_str() {
                Some("hy_v4_flash") => {
                    let q = &c["quantization_config"];
                    let quant = if !path.join(index).exists() {
                        "GGUF"
                    } else {
                        match q["quant_method"].as_str() {
                            Some("compressed-tensors")
                                if q["config_groups"]["moe_int4"]["weights"]["num_bits"] == 4 =>
                            {
                                "INT4"
                            }
                            Some("modelopt")
                                if q["quant_algo"] == "NVFP4" && q["group_size"] == 16 =>
                            {
                                "NVFP4"
                            }
                            None if q.is_null() => "BF16",
                            _ => return Err(
                                "不支持该混元量化格式，请使用官方 INT4、BF16 或 ModelOpt NVFP4。"
                                    .into(),
                            ),
                        }
                    };
                    let required = if quant == "NVFP4" {
                        &["config.json", "tokenizer.json", "hf_quant_config.json"][..]
                    } else {
                        &["config.json", "tokenizer.json"][..]
                    };
                    ("fasthy4flash", "hy_v4_flash", quant, index, required)
                }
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
        let files = if quant == "GGUF" {
            hy_gguf(&path, required)
        } else {
            local_parts(&path, index, required)
        }
        .ok_or("模型分片或分词器不完整")?;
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
            intro: "节点已有权重，仅读取文件，不会修改原目录。".into(),
            files,
            local: Some(path),
            root: None,
            draft: None,
            imported: false,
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
                        .map(|m| {
                            if model.kind() == "fasthy4flash" {
                                model.quant = m.quant;
                                model.name = format!("Tencent Hy4.1 Flash {}", model.quant);
                            }
                            m.files
                        })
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
        // Separate, embedded allowlist. A model catalog update cannot inject a draft.
        let drafts: Vec<Self> =
            serde_json::from_slice(include_bytes!("drafts.json")).map_err(err)?;
        for mut d in drafts {
            if models
                .iter()
                .any(|m| m.id == d.id || m.file.eq_ignore_ascii_case(&d.file))
            {
                return Err("模型与内置草稿目录冲突".into());
            }
            if let Some(path) = Self::draft_key(d.kind())
                .and_then(env::var_os)
                .map(PathBuf::from)
            {
                d.files = if path.is_absolute() {
                    Self::external_draft(&path, d.kind()).unwrap_or_default()
                } else {
                    vec![]
                };
                d.local = Some(path);
                d.repo.clear();
                d.revision.clear();
            }
            models.push(d);
        }
        Ok(models)
    }
    pub(super) fn external_draft(path: &Path, kind: &str) -> Option<Vec<Part>> {
        let cfg = path.join("config.json");
        if !(1..=1024 * 1024).contains(&bytes(&cfg)) {
            return None;
        }
        let v: serde_json::Value = serde_json::from_slice(&fs::read(cfg).ok()?).ok()?;
        let (width, vocab, block, layers) = match kind {
            "fastq4" => (2048, 248320, 8, [19, 23, 27, 31, 35]),
            "fastmuse" => (6656, 202048, 16, [1, 13, 25, 37, 49]),
            _ => return None,
        };
        if v["architectures"][0] != "DFlash2DraftModel"
            || v["hidden_size"] != width
            || v["vocab_size"] != vocab
            || v["dflash_config"]["block_size"] != block
            || v["dflash_config"]["target_layer_ids"] != serde_json::json!(layers)
        {
            return None;
        }
        ["config.json", "model.safetensors"]
            .into_iter()
            .map(|name| {
                let size = bytes(&path.join(name));
                (size > 0).then_some(Part {
                    name: name.into(),
                    size,
                    sha256: String::new(),
                })
            })
            .collect()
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
                || m.is_draft()
                || ["Qwen4-35B-A3B-Dflash2", "Muse-Glimmer-30B-DFlash2"]
                    .iter()
                    .any(|n| m.file.eq_ignore_ascii_case(n))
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
        self.base(dir).join(format!("{}.part", self.file))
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
            && self
                .check_marker(path)
                .is_ok_and(|managed| managed || !self.is_draft())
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
        self.base(dir).join(&self.file)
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
        || names.len() > 2048
        || names
            .iter()
            .any(|n| !n.ends_with(".safetensors") || n.contains(['/', '\\', ':']))
    {
        return None;
    }
    names.extend(required.iter().map(|s| s.to_string()));
    names.insert(index.to_string());
    local_files(path, names)
}

// Hy4.1 Flash accepts a set of GGUF v3 shards, optional Engram scales and
// one companion in dfly/. Keep every file in the import containment check.
fn hy_gguf(path: &Path, required: &[&str]) -> Option<Vec<Part>> {
    let mut names = BTreeSet::new();
    let mut shards = 0;
    let mut scales = false;
    for (folder, limit) in [("", 128), ("dfly", 1)] {
        let dir = path.join(folder);
        if !folder.is_empty() && !dir.is_dir() {
            continue;
        }
        if dir.is_symlink() {
            return None;
        }
        let mut count = 0;
        for entry in fs::read_dir(dir).ok()? {
            let entry = entry.ok()?;
            let file = entry.file_name();
            let name = file.to_str()?;
            if name.ends_with(".gguf") {
                count += 1;
                if count > limit || !entry.path().is_file() {
                    return None;
                }
                let mut header = [0u8; 8];
                File::open(entry.path())
                    .ok()?
                    .read_exact(&mut header)
                    .ok()?;
                if header != *b"GGUF\x03\0\0\0" {
                    return None;
                }
                if folder.is_empty() {
                    shards += 1;
                }
            } else if folder.is_empty() && name.ends_with(".engram-scales.bf16") {
                if scales {
                    return None;
                }
                scales = true;
            } else {
                continue;
            }
            names.insert(if folder.is_empty() {
                name.to_owned()
            } else {
                format!("{folder}/{name}")
            });
        }
    }
    if shards == 0 {
        return None;
    }
    names.extend(required.iter().map(|s| s.to_string()));
    local_files(path, names)
}

fn local_files(path: &Path, names: BTreeSet<String>) -> Option<Vec<Part>> {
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
        let dir = self.base(dir);
        if self.root.is_some() && (!dir.is_dir() || super::storage::canonical(dir)? != dir) {
            return Err("存储位置不可用，请检查挂载".into());
        }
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
    pub(super) fn verify(
        &self,
        dir: &Path,
        cancel: &AtomicBool,
        progress: &Progress,
        repair: bool,
    ) -> Result<()> {
        self.verify_with(dir, cancel, progress, repair, &fetch)
    }
    fn verify_with(
        &self,
        dir: &Path,
        cancel: &AtomicBool,
        progress: &Progress,
        repair: bool,
        get: &Transfer<'_>,
    ) -> Result<()> {
        if self.local() {
            return Err("外部模型只读".into());
        }
        let _lock = self.lock(dir, true)?;
        let folder = self.path(dir);
        if folder.is_symlink() {
            return Err("检测到外部链接".into());
        }
        let managed = self.check_marker(&folder)?;
        if repair && !managed {
            return Err("只能修复 Hub 管理的模型".into());
        }
        let stage = self.staged(dir);
        if repair && stage.is_dir() && !stage.is_symlink() {
            reuse::clear_scratch(&stage)?;
        }
        let guard = folder.join(".invalid");
        if managed && !guard.try_exists().map_err(err)? {
            File::create_new(&guard).map_err(err)?;
        }
        for p in &self.files {
            if cancel.load(Ordering::Relaxed) {
                return Err("已暂停".into());
            }
            let file = folder.join(&p.name);
            if file.is_symlink() {
                return Err("检测到外部链接".into());
            }
            if file.try_exists().map_err(err)? && p.check(&file, cancel, progress)? {
                continue;
            }
            if !repair {
                return Err(format!("{} · 缺失、大小或 SHA-256 与清单不符", p.name));
            }
            // Never overwrite the installed copy until the replacement has passed verification.
            if stage.is_symlink() {
                return Err("临时目录不能是符号链接".into());
            }
            fs::create_dir_all(&stage).map_err(err)?;
            let temp = stage.join(&p.name);
            if temp.is_symlink() {
                return Err("临时文件不能是符号链接".into());
            }
            if progress.reuse.restore(p, &temp, cancel, progress)? {
                fs::rename(&temp, &file).map_err(err)?;
                let _ = fs::remove_dir(&stage);
                continue;
            }
            if free_space(self.base(dir)).is_some_and(|n| n < p.size.saturating_sub(bytes(&temp))) {
                return Err(format!("{} · 修复空间不足", p.name));
            }
            if bytes(&temp) < p.size {
                detach_partial(&temp)?;
                progress.transferring.store(1, Ordering::Relaxed);
                *progress.current.lock().unwrap() = p.name.clone();
                let result = get(&self.source(p), &temp, p.size, &|| {
                    cancel.load(Ordering::Relaxed)
                });
                progress.transferring.store(0, Ordering::Relaxed);
                result.map_err(|e| format!("{} · {e}", p.name))?;
            }
            p.confirm(&temp, cancel, progress)?;
            fs::rename(&temp, &file).map_err(err)?;
            let _ = fs::remove_dir(&stage);
        }
        if managed {
            fs::remove_file(guard).map_err(err)?;
        }
        Ok(())
    }
    pub(super) fn remove(&self, dir: &Path, partial: bool) -> Result<()> {
        if self.local() {
            return Err("仅能移除由 Hub 下载的权重".into());
        }
        let _lock = self.lock(dir, true)?;
        if !partial && !self.managed(dir) {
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
        if partial {
            reuse::clear_scratch(&path)?;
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
    fn check(&self, path: &Path, cancel: &AtomicBool, progress: &Progress) -> Result<bool> {
        *progress.current.lock().unwrap() = self.name.clone();
        let mut f = File::open(path).map_err(err)?;
        if f.metadata().map_err(err)?.len() != self.size {
            return Ok(false);
        }
        let mut h = Sha256::new();
        let mut buf = vec![0; 1024 * 1024];
        let start = progress.checked.load(Ordering::Relaxed);
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err("已暂停".into());
            }
            let n = f.read(&mut buf).map_err(err)?;
            if n == 0 {
                break;
            }
            h.update(&buf[..n]);
            progress.checked.fetch_add(n as u64, Ordering::Relaxed);
        }
        if format!("{:x}", h.finalize()) != self.sha256 {
            progress.checked.store(start, Ordering::Relaxed);
            return Ok(false);
        }
        progress.files.fetch_add(1, Ordering::Relaxed);
        Ok(true)
    }
    fn confirm(&self, path: &Path, cancel: &AtomicBool, progress: &Progress) -> Result<()> {
        if path.is_symlink() {
            return Err("临时文件不能是符号链接".into());
        }
        if self.check(path, cancel, progress)? {
            return Ok(());
        }
        if bytes(path) >= self.size {
            fs::remove_file(path).map_err(err)?;
        }
        Err(format!(
            "{} · 分片大小或 SHA-256 校验失败，请重试",
            self.name
        ))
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

type Transfer<'a> = dyn Fn(&str, &Path, u64, &dyn Fn() -> bool) -> Result<()> + Sync + 'a;
// Two bounded transfers feed one verifier. The staging directory is never launchable.
#[derive(Default)]
pub(super) struct Progress {
    pub reuse: Reuse,
    pub reused: AtomicU64,
    pub checked: AtomicU64,
    pub files: AtomicUsize,
    pub current: Mutex<String>,
    pub transferring: AtomicUsize,
}

impl Model {
    pub(super) fn pending(&self, dir: &Path) -> u64 {
        self.size().saturating_sub(self.progress(dir))
    }
    pub(super) fn fingerprint(&self) -> String {
        let mut h = Sha256::new();
        for s in [
            &self.id,
            &self.repo,
            &self.revision,
            &self.file,
            &self.family,
            &self.quant,
        ] {
            h.update(s.as_bytes());
            h.update([0]);
        }
        if let Some(path) = &self.local {
            h.update(path.as_os_str().as_encoded_bytes());
        }
        for p in &self.files {
            h.update(p.name.as_bytes());
            h.update(p.size.to_le_bytes());
            h.update(p.sha256.as_bytes());
        }
        // A recovered task must never be redirected when its storage record disappears.
        if let Some(root) = &self.root {
            h.update(root.as_os_str().as_encoded_bytes());
        }
        format!("{:x}", h.finalize())
    }
    fn source(&self, p: &Part) -> String {
        format!(
            "https://www.modelscope.cn/models/{}/resolve/{}/{}",
            self.repo, self.revision, p.name
        )
    }
    pub(super) fn transfer(
        &self,
        dir: &Path,
        cancel: &AtomicBool,
        progress: &Progress,
    ) -> Result<()> {
        self.transfer_with(dir, cancel, progress, &fetch)
    }
    fn transfer_with(
        &self,
        dir: &Path,
        cancel: &AtomicBool,
        progress: &Progress,
        get: &Transfer<'_>,
    ) -> Result<()> {
        if self.local() {
            return Err("外部模型只读".into());
        }
        let _lock = self.lock(dir, true)?;
        let dest = self.path(dir);
        let stage = self.staged(dir);
        if dest.try_exists().map_err(err)? || dest.is_symlink() {
            return Err("目标目录已存在，已保留原文件".into());
        }
        if stage.is_symlink() {
            return Err("临时目录不能是符号链接".into());
        }
        fs::create_dir_all(&stage).map_err(err)?;
        reuse::clear_scratch(&stage)?;
        // Verify reused files once, before the space check and any remote I/O.
        let mut restored = BTreeSet::new();
        for part in &self.files {
            if progress
                .reuse
                .restore(part, &stage.join(&part.name), cancel, progress)?
            {
                restored.insert(&part.name);
            }
        }
        if free_space(self.base(dir)).is_some_and(|free| free < self.pending(dir)) {
            return Err("磁盘空间不足，请释放空间后重试".into());
        }
        // A bounded channel stops workers from filling the disk far ahead of verification.
        let next = AtomicUsize::new(0);
        let stopped = AtomicBool::new(false);
        thread::scope(|scope| -> Result<()> {
            let (tx, rx) = std::sync::mpsc::sync_channel::<Result<&Part>>(1);
            for _ in 0..2 {
                let (tx, next, stage, stopped, restored) =
                    (tx.clone(), &next, &stage, &stopped, &restored);
                scope.spawn(move || {
                    while !cancel.load(Ordering::Relaxed) && !stopped.load(Ordering::Relaxed) {
                        let Some(part) = self.files.get(next.fetch_add(1, Ordering::Relaxed))
                        else {
                            break;
                        };
                        if restored.contains(&part.name) {
                            continue;
                        }
                        let temp = stage.join(&part.name);
                        let result = (|| {
                            if temp.is_symlink() {
                                return Err("临时文件不能是符号链接".to_owned());
                            }
                            if bytes(&temp) < part.size {
                                detach_partial(&temp)?;
                                progress.transferring.fetch_add(1, Ordering::Relaxed);
                                let r = get(&self.source(part), &temp, part.size, &|| {
                                    cancel.load(Ordering::Relaxed)
                                        || stopped.load(Ordering::Relaxed)
                                });
                                progress.transferring.fetch_sub(1, Ordering::Relaxed);
                                r?;
                            }
                            Ok(part)
                        })()
                        .map_err(|e| format!("{} · {e}", part.name));
                        let failed = result.is_err();
                        if failed && stopped.swap(true, Ordering::Relaxed) {
                            // Preserve the first error when another transfer has been interrupted.
                            break;
                        }
                        if tx.send(result).is_err() || failed {
                            break;
                        }
                    }
                });
            }
            drop(tx);
            for item in rx {
                let part = item?;
                let temp = stage.join(&part.name);
                if let Err(e) = part.confirm(&temp, cancel, progress) {
                    stopped.store(true, Ordering::Relaxed);
                    return Err(e);
                }
            }
            Ok(())
        })?;
        if cancel.load(Ordering::Relaxed) {
            return Err("已暂停".into());
        }
        if progress.files.load(Ordering::Relaxed) != self.files.len() {
            return Err("分片未全部通过校验".into());
        }
        let marker = stage.join(".fastllm-hub");
        if marker.exists() {
            fs::remove_file(&marker).map_err(err)?
        }
        use std::io::Write;
        File::create_new(marker)
            .and_then(|mut f| f.write_all(self.revision.as_bytes()))
            .map_err(err)?;
        if dest.try_exists().map_err(err)? {
            return Err("目标已存在".into());
        }
        fs::rename(stage, dest).map_err(err)
    }
}
pub(super) fn curl() -> Result<PathBuf> {
    Ok(if cfg!(windows) {
        PathBuf::from(env::var_os("SystemRoot").ok_or("缺少 SystemRoot")?).join("System32/curl.exe")
    } else {
        PathBuf::from("curl")
    })
}
fn fetch(url: &str, temp: &Path, size: u64, cancel: &dyn Fn() -> bool) -> Result<()> {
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
        if cancel() {
            return Err("已暂停".into());
        }
        if let Some(status) = worker.0.try_wait().map_err(err)? {
            if !status.success() {
                let code = status.code().unwrap_or(-1);
                let reason = match code {
                    6 | 7 | 28 | 52 | 55 | 56 => "网络连接异常，检查网络后重试",
                    18 | 33 | 36 => "连接中断或续传失败，请重试",
                    22 => "ModelScope 拒绝请求，请核对版本和访问权限",
                    23 => "写入失败，请检查磁盘空间和目录权限",
                    60 => "证书校验失败，请检查系统时间与证书",
                    _ => "下载中断，重试可继续下载",
                };
                return Err(format!("{reason}（curl {code}）"));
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
    fn hy_flash_formats_and_draft() {
        let dir = env::temp_dir().join(format!("fh-hy-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&dir).unwrap();
        let index = dir.join("model.safetensors.index.json");
        fs::write(&index, r#"{"weight_map":{"w":"part.safetensors"}}"#).unwrap();
        fs::write(dir.join("part.safetensors"), "data").unwrap();
        let detect = |q: serde_json::Value| {
            let c = serde_json::json!({"model_type":"hy_v4_flash","text_config":{
                "n_routed_experts":512,"num_hidden_layers":42,"hidden_size":3072,"vocab_size":120832},
                "quantization_config":q});
            fs::write(dir.join("config.json"), c.to_string()).unwrap();
            Model::scan_directory(&dir)
        };
        assert!(detect(serde_json::Value::Null).is_err());
        fs::write(dir.join("tokenizer.json"), "{}").unwrap();
        assert_eq!(detect(serde_json::Value::Null).unwrap().quant, "BF16");
        let int4 = serde_json::json!({"quant_method":"compressed-tensors","config_groups":{"moe_int4":{"weights":{"num_bits":4}}}});
        let m = detect(int4).unwrap();
        assert_eq!((m.kind(), m.quant.as_str()), ("fasthy4flash", "INT4"));
        assert!(detect(serde_json::json!({"quant_method":"awq"})).is_err());
        let nv =
            serde_json::json!({"quant_method":"modelopt","quant_algo":"NVFP4","group_size":16});
        assert!(detect(nv.clone()).is_err());
        fs::write(dir.join("hf_quant_config.json"), "{}").unwrap();
        assert_eq!(detect(nv).unwrap().quant, "NVFP4");
        fs::remove_file(index).unwrap();
        fs::write(dir.join("model.gguf"), b"GGUF").unwrap();
        assert!(detect(serde_json::Value::Null).is_err());
        fs::create_dir(dir.join("dfly")).unwrap();
        for file in ["model.gguf", "dfly/companion.gguf"] {
            fs::write(dir.join(file), b"GGUF\x03\0\0\0").unwrap();
        }
        let gguf = detect(serde_json::Value::Null).unwrap();
        assert_eq!(gguf.quant, "GGUF");
        assert!(gguf.contained(&dir) && gguf.complete(&dir));
        fs::remove_file(dir.join("dfly/companion.gguf")).unwrap();
        assert!(!gguf.complete(&dir));
        fs::remove_dir_all(dir).unwrap();
    }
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
        assert!(m
            .verify(&root, &cancel, &Progress::default(), false)
            .is_err());
        drop(lock);
        assert!(m
            .verify(&root, &cancel, &Progress::default(), false)
            .is_err());
        assert!(!m.installed(&path));
        fs::write(&file, b"{}").unwrap();
        assert!(!m.installed(&path));
        m.verify(&root, &cancel, &Progress::default(), false)
            .unwrap();
        assert!(m.installed(&path));
        let mut other = m.clone();
        other.intro = "new description".into();
        assert!(other.same_snapshot(&m));
        other.revision = "f".repeat(40);
        assert!(!other.same_snapshot(&m));
        assert!(!other.installed(&path));
        assert!(other
            .verify(&root, &cancel, &Progress::default(), false)
            .is_err());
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
