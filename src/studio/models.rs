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

#[derive(Clone, Deserialize)]
pub struct Model {
    pub family: String,
    pub id: String,
    pub name: String,
    pub file: String,
    pub repo: String,
    pub quant: String,
    pub intro: String,
    pub files: Vec<Part>,
    #[serde(skip)]
    local: Option<PathBuf>,
}
#[derive(Clone, Deserialize)]
pub struct Part {
    name: String,
    sha256: String,
    size: u64,
}
impl Model {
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
            quant: quant.into(),
            intro: "命令行挂载的本地权重".into(),
            files,
            local: Some(path),
        })
    }
    pub fn catalog() -> Result<Vec<Model>> {
        let mut models: Vec<Model> =
            serde_json::from_str(include_str!("models.json")).map_err(err)?;
        // A local snapshot may omit the license documents fetched by pull.
        if let Some(dir) = env::var_os("FASTLLM_HUB_FASTMUSE_DIR").map(PathBuf::from) {
            let model = models
                .iter_mut()
                .find(|m| m.id == "fastmuse")
                .ok_or("内置模型库缺少 Muse")?;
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
        }
        for (id, family, name, index, required) in [
            (
                "fastnano",
                "nemo_nano",
                "NemoChonk Nano 95B A7B Preview",
                "consolidated.safetensors.index.json",
                &["params.json", "tekken.json"][..],
            ),
            (
                "fastdsv41",
                "deepseek_v41",
                "DeepSeek V4.1 Flash",
                "model.safetensors.index.json",
                &["config.json", "tokenizer.json"][..],
            ),
        ] {
            let var = format!("FASTLLM_HUB_{}_DIR", id.to_ascii_uppercase());
            let Some(path) = env::var_os(&var).map(PathBuf::from) else {
                continue;
            };
            let files = local_parts(&path, index, required).unwrap_or_default();
            models.push(Model {
                family: family.into(),
                id: id.into(),
                name: name.into(),
                file: id.into(),
                repo: String::new(),
                quant: "Safetensors".into(),
                intro: format!("由 {id} 运行，使用节点上配置的本地权重。"),
                files,
                local: Some(path),
            });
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
        !self.files.is_empty()
            && path.is_dir()
            && self
                .files
                .iter()
                .all(|f| bytes(&path.join(&f.name)) == f.size)
    }
    // Only preconfigured local directories and verified downloads are launchable.
    pub fn path(&self, dir: &Path) -> PathBuf {
        if let Some(p) = &self.local {
            return p.clone();
        }
        let var = match self.id.as_str() {
            "fastq4" => "FASTLLM_HUB_QWEN4_DIR",
            "fastq4-fp8" => "FASTLLM_HUB_QWEN4_FP8_DIR",
            _ => return dir.join(&self.file),
        };
        env::var_os(var)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute() && p.exists())
            .unwrap_or_else(|| dir.join(&self.file))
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
    let mut candidates = vec![home.join("engines").join(kind).join(kind)];
    if let Ok(p) = env::current_exe() {
        if let Some(d) = p.parent() {
            candidates.push(d.join("engines").join(kind).join(kind));
        }
    }
    candidates.into_iter().find(|p| p.is_file())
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
    let lock = File::create(dir.join(format!("{}.lock", model.file))).map_err(err)?;
    lock.try_lock()
        .map_err(|_| "另一个 FastLLM Hub 实例正在下载此模型")?;
    if dest.exists() {
        return Err("目标目录已存在，请先检查模型目录".into());
    }
    fs::create_dir_all(&stage).map_err(err)?;
    for part in &model.files {
        if cancel.load(Ordering::Relaxed) {
            return Err("已暂停".into());
        }
        let temp = stage.join(&part.name);
        if bytes(&temp) < part.size {
            let url = format!(
                "https://huggingface.co/{}/resolve/main/{}",
                model.repo, part.name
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
    fs::rename(stage, dest).map_err(err)
}

fn fetch(url: &str, temp: &Path, size: u64, cancel: &AtomicBool) -> Result<()> {
    let curl = if cfg!(windows) {
        PathBuf::from(env::var_os("SystemRoot").ok_or("缺少 SystemRoot")?).join("System32/curl.exe")
    } else {
        PathBuf::from("curl")
    };
    let mut cmd = Command::new(curl);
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
