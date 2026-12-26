//! Node-owned paths. RPC accepts only registered location IDs and scan result IDs.
use super::{err, models, parse, Id, Model, Studio};
use crate::catalog::Result;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
    thread,
};

const FILE: &str = "storage-v1.json";
pub(super) const PRIMARY: &str = "default";
#[derive(Clone, Serialize, Deserialize, Default, PartialEq)]
pub(super) struct Storage {
    roots: BTreeMap<String, PathBuf>,
    default: Option<String>,
    pins: BTreeMap<String, String>,
    imports: BTreeMap<String, (String, PathBuf)>,
}
pub(super) fn same_volume(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if let (Ok(a), Ok(b)) = (a.metadata(), b.metadata()) {
            return a.dev() == b.dev();
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        fn volume(p: &Path) -> Option<Vec<u16>> {
            use windows_sys::Win32::Storage::FileSystem::{
                GetVolumeNameForVolumeMountPointW, GetVolumePathNameW,
            };
            let s: Vec<_> = p.as_os_str().encode_wide().chain([0]).collect();
            let mut root = vec![0; 32768];
            let mut name = vec![0; 64];
            // NUL-terminated path and owned writable buffers in UTF-16 units.
            unsafe {
                if GetVolumePathNameW(s.as_ptr(), root.as_mut_ptr(), root.len() as u32) == 0
                    || GetVolumeNameForVolumeMountPointW(
                        root.as_ptr(),
                        name.as_mut_ptr(),
                        name.len() as u32,
                    ) == 0
                {
                    return None;
                }
            }
            Some(name)
        }
        if let (Some(a), Some(b)) = (volume(a), volume(b)) {
            return a == b;
        }
    }
    a == b
}
pub(super) fn canonical(path: &Path) -> Result<PathBuf> {
    let p = path.canonicalize().map_err(err)?;
    #[cfg(windows)]
    if let Some(t) = p.to_str().and_then(|s| s.strip_prefix(r"\\?\")) {
        if t.as_bytes().get(1) == Some(&b':') {
            return Ok(t.into());
        }
    }
    Ok(p)
}
impl Storage {
    pub(super) fn read(dir: &Path) -> Result<Self> {
        let f = dir.join(FILE);
        if !f.try_exists().map_err(err)? {
            return Ok(Self::default());
        }
        if f.is_symlink() || f.metadata().map_err(err)?.len() > 1024 * 1024 {
            return Err("存储配置无效".into());
        }
        let s: Self = serde_json::from_slice(&fs::read(f).map_err(err)?).map_err(err)?;
        if s.roots.len() > 32
            || s.roots.contains_key(PRIMARY)
            || s.roots.values().any(|p| !p.is_absolute())
        {
            return Err("存储位置无效".into());
        }
        s.root(dir, s.default_id())?;
        for id in s.pins.values() {
            s.root(dir, id)?;
        }
        Ok(s)
    }
    fn save(&self, dir: &Path, previous: &Self) -> Result<()> {
        fs::create_dir_all(dir).map_err(err)?;
        let lock = File::options()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(dir.join("storage-v1.lock"))
            .map_err(err)?;
        lock.try_lock().map_err(|_| "存储设置忙，请重试")?;
        if Self::read(dir)? != *previous {
            return Err("存储设置已改变，请刷新重试".into());
        }
        let temp = dir.join(format!(".storage-{}", uuid::Uuid::new_v4()));
        let write = || -> Result<()> {
            let mut f = File::create_new(&temp).map_err(err)?;
            f.write_all(&serde_json::to_vec(self).map_err(err)?)
                .map_err(err)?;
            f.sync_all().map_err(err)?;
            drop(f);
            fs::rename(&temp, dir.join(FILE)).map_err(err)?;
            #[cfg(unix)]
            File::open(dir).and_then(|x| x.sync_all()).map_err(err)?;
            Ok(())
        };
        let result = write();
        if result.is_err() {
            let _ = fs::remove_file(temp);
        }
        result
    }
    pub(super) fn default_id(&self) -> &str {
        self.default.as_deref().unwrap_or(PRIMARY)
    }
    pub(super) fn root<'a>(&'a self, dir: &'a Path, id: &str) -> Result<&'a Path> {
        if id == PRIMARY {
            Ok(dir)
        } else {
            self.roots
                .get(id)
                .map(PathBuf::as_path)
                .ok_or_else(|| "存储位置不存在".into())
        }
    }
    pub(super) fn location<'a>(&'a self, m: &Model, dir: &Path) -> &'a str {
        if let Some((id, _)) = self.imports.get(&m.id) {
            return id;
        }
        if let Some(id) = self.pins.get(&m.id) {
            return id;
        }
        if m.path(dir).exists() || m.progress(dir) > 0 {
            return PRIMARY;
        }
        self.default_id()
    }
    pub(super) fn pinned(&self, id: &str) -> bool {
        self.pins.contains_key(id)
    }
    pub(super) fn bind(&self, dir: &Path, models: &mut [Model]) -> Result<()> {
        for m in models {
            if m.local() {
                continue;
            }
            if let Some(root) = self.pins.get(&m.id) {
                m.root = (root != PRIMARY)
                    .then(|| self.root(dir, root).map(Path::to_owned))
                    .transpose()?;
            }
            if let Some((id, path)) = self.imports.get(&m.id) {
                let root = self.root(dir, id)?;
                if let Ok(found) = canonical(root).and_then(|base| {
                    if !path.starts_with(base) {
                        return Err("导入路径超出存储目录".into());
                    }
                    detect(path, m.kind(), m.is_draft())
                }) {
                    if found.id == m.id {
                        *m = found;
                        continue;
                    }
                }
                m.local = Some(path.clone());
                m.imported = true;
                m.files.clear();
                m.repo.clear();
                m.revision.clear();
                m.intro = "已导入的目录不可用，请检查挂载或取消关联。".into();
            }
        }
        Ok(())
    }
    pub(super) fn pin(
        &mut self,
        dir: &Path,
        models: &mut [Model],
        choices: &[(String, String)],
    ) -> Result<()> {
        let mut next = self.clone();
        for (id, root) in choices {
            next.pins.insert(id.clone(), root.clone());
        }
        if next != *self {
            next.save(dir, self)?;
            *self = next;
        }
        for (id, root) in choices {
            if let Some(m) = models.iter_mut().find(|m| m.id == *id) {
                m.root = if root == PRIMARY {
                    None
                } else {
                    Some(self.root(dir, root)?.to_owned())
                }
            }
        }
        Ok(())
    }
    pub(super) fn unpin(&mut self, dir: &Path, id: &str) -> Result<()> {
        let mut next = self.clone();
        if next.pins.remove(id).is_some() {
            next.save(dir, self)?;
            *self = next;
        }
        Ok(())
    }
}
#[derive(Default)]
pub(super) struct Scanner {
    running: Option<(String, thread::JoinHandle<Result<Vec<Found>>>)>,
    results: Vec<Found>,
}
struct Found {
    key: String,
    root: String,
    model: Model,
}
fn detect(path: &Path, kind: &str, draft: bool) -> Result<Model> {
    if [
        "params.json",
        "config.json",
        "model.safetensors.index.json",
        "consolidated.safetensors.index.json",
    ]
    .iter()
    .any(|name| path.join(name).is_symlink())
    {
        return Err("模型配置与索引必须在模型目录内".into());
    }
    if path.is_symlink()
        || path.join(".invalid").exists()
        || path.join(".fastllm-hub").exists()
        || canonical(path)? != path
    {
        return Err("不是外部模型目录".into());
    }
    let mut m = if draft {
        let files = Model::external_draft(path, kind).ok_or("不匹配的草稿")?;
        let mut d = serde_json::from_slice::<Vec<Model>>(include_bytes!("drafts.json"))
            .map_err(err)?
            .into_iter()
            .find(|d| d.kind() == kind)
            .ok_or("未知草稿")?;
        d.files = files;
        d.repo.clear();
        d.revision.clear();
        d
    } else {
        Model::scan_directory(path)?
    };
    if !m.contained(path) {
        return Err("权重文件越出模型目录".into());
    }
    m.local = Some(path.to_owned());
    m.imported = true;
    m.intro = "从存储目录导入 · 只读，原文件由用户管理。".into();
    Ok(m)
}
fn scan(id: String, root: PathBuf) -> Result<Vec<Found>> {
    let base = canonical(&root)?;
    if id != PRIMARY && base != root {
        return Err("目录已改变，请重新登记".into());
    }
    let mut paths = vec![(base.clone(), 0)];
    let mut results = vec![];
    let mut checked = 0;
    while let Some((path, depth)) = paths.pop() {
        if results.len() >= 128 || checked >= 4096 {
            break;
        }
        checked += 1;
        if !canonical(&path).is_ok_and(|p| p == path && p.starts_with(&base)) {
            continue;
        }
        if path
            .file_name()
            .is_some_and(|p| p.to_string_lossy().ends_with(".part"))
            || path.join(".invalid").exists()
            || path.join(".fastllm-hub").exists()
        {
            continue;
        }
        if path.join("config.json").is_file() || path.join("params.json").is_file() {
            let draft = path.join("model.safetensors").is_file()
                && !path.join("model.safetensors.index.json").is_file();
            let model = if draft {
                detect(&path, "fastq4", true).or_else(|_| detect(&path, "fastmuse", true))
            } else {
                detect(&path, "", false)
            };
            if let Ok(model) = model {
                use sha2::{Digest, Sha256};
                let key = format!(
                    "{:x}",
                    Sha256::digest(format!(
                        "{}|{}|{}|{}",
                        id,
                        path.display(),
                        model.id,
                        model.fingerprint()
                    ))
                );
                results.push(Found {
                    key,
                    root: id.clone(),
                    model,
                });
                continue;
            }
        }
        if depth < 2 {
            if let Ok(entries) = fs::read_dir(path) {
                for e in entries.take(4096).flatten() {
                    if paths.len() + checked >= 4096 {
                        break;
                    }
                    if e.file_type()
                        .is_ok_and(|ty| ty.is_dir() && !ty.is_symlink())
                        && !e.file_name().to_string_lossy().starts_with('.')
                    {
                        paths.push((e.path(), depth + 1))
                    }
                }
            }
        }
    }
    results.sort_by(|a, b| a.model.local.cmp(&b.model.local));
    Ok(results)
}
impl Studio {
    pub(super) fn sync_storage(&mut self) -> Result<()> {
        let next = Storage::read(&self.dir)?;
        if next != self.storage {
            // Another local CLI may register a directory while this service owns the queue.
            if next.pins != self.storage.pins || next.imports != self.storage.imports {
                if self.downloads.busy() || self.engine.is_some() || self.loading.is_some() {
                    return Err("节点存储设置已变更，请在空闲时重新加载".into());
                }
                let mut models = Model::catalog(&self.home)?;
                next.bind(&self.dir, &mut models)?;
                self.models = models;
                self.planner.invalidate();
                self.preflight = Default::default();
                self.verified.clear();
                self.failed_checks.clear();
            }
            self.storage = next;
        }
        Ok(())
    }
    // Only local CLI or embedded Tauri may authorize a new directory.
    pub fn register_storage(&mut self, path: &Path) -> Result<String> {
        if !path.is_absolute() || !path.is_dir() {
            return Err("请指定节点上已存在的绝对目录".into());
        }
        let path = canonical(path)?;
        if path.parent().is_none()
            || path.to_str().is_none()
            || path == canonical(&self.dir).unwrap_or_default()
        {
            return Err("请选择独立的模型目录".into());
        }
        let mut next = Storage::read(&self.dir)?;
        if next.roots.len() >= 32 || next.roots.values().any(|p| p == &path) {
            return Err("目录重复或已达 32 个存储位置".into());
        }
        let old = next.clone();
        let id = uuid::Uuid::new_v4().simple().to_string();
        next.roots.insert(id.clone(), path);
        next.save(&self.dir, &old)?;
        self.storage = next;
        Ok(id)
    }
    pub(super) fn storage_view(&self, reuse: &models::Reuse) -> Vec<Value> {
        let mut volumes: Vec<&Path> = vec![];
        let mut locations = vec![];
        let mut seen = std::collections::BTreeSet::new();
        for id in std::iter::once(PRIMARY).chain(self.storage.roots.keys().map(String::as_str)) {
            let path = self.storage.root(&self.dir, id).unwrap();
            let disk = if id == PRIMARY {
                path.ancestors().find(|p| p.is_dir()).unwrap_or(path)
            } else {
                path
            };
            let available =
                disk.is_dir() && (id == PRIMARY || canonical(path).is_ok_and(|p| p == path));
            let volume = volumes
                .iter()
                .position(|p| same_volume(p, disk))
                .unwrap_or_else(|| {
                    volumes.push(disk);
                    volumes.len() - 1
                });
            let reserved = self
                .downloads
                .reserved(&self.dir, &self.models, "", disk, reuse);
            let used: u64 = self
                .models
                .iter()
                .filter(|m| !m.local() && m.base(&self.dir) == path)
                .map(|m| m.disk_bytes(&self.dir, &mut seen, reuse))
                .sum();
            locations.push(json!({
                "id": id, "path": path, "default": id == self.storage.default_id(),
                "online": available, "volume": volume,
                "free_bytes": if available { models::free_space(disk) } else { None },
                "reserved": reserved, "used": used
            }));
        }
        locations
    }
    fn can_import(&self, m: &Model) -> bool {
        let Some(current) = self.models.iter().find(|x| x.id == m.id) else {
            return false;
        };
        let current_path = current.path(&self.dir);
        !current.local()
            && !self.downloads.pending(&m.id)
            && !self.in_use(&m.id)
            && current.progress(&self.dir) == 0
            && (!current_path.exists()
                || (!current.managed(&self.dir) && canonical(&current_path).ok() == m.local))
    }
    pub(super) fn in_use(&self, id: &str) -> bool {
        let active = self.engine.as_ref().map(|e| e.launch.id.as_str());
        let loading = self.loading.as_ref().map(|t| t.id.as_str());
        [active, loading].into_iter().flatten().any(|v| {
            v == id
                || self
                    .models
                    .iter()
                    .any(|m| m.id == v && m.draft_id() == Some(id))
        })
    }
    pub(super) fn with_draft(&self, m: &Model) -> Model {
        let mut resolved = m.clone();
        if let Some(d) = self
            .models
            .iter()
            .find(|d| Some(d.id.as_str()) == m.draft_id())
        {
            let p = d.path(&self.dir);
            if !self.downloads.pending(&d.id)
                && !self.failed_checks.contains_key(&d.id)
                && (d.local() || d.managed(&self.dir))
                && d.installed(&p)
            {
                resolved.draft = Some(p);
            }
        }
        resolved
    }
    pub(super) fn storage_call(&mut self, method: &str, p: Value) -> Result<Value> {
        let id = parse::<Id>(p)?.id;
        if method == "storage.scan" || method == "storage.results" {
            let root = self.storage.root(&self.dir, &id)?.to_owned();
            let scanner = &mut self.scanner;
            if method == "storage.scan" {
                if id == PRIMARY && !root.try_exists().map_err(err)? {
                    fs::create_dir_all(&root).map_err(err)?;
                }
                if scanner
                    .running
                    .as_ref()
                    .is_some_and(|(_, j)| !j.is_finished())
                {
                    return Err("已有扫描任务，请稍后再试".into());
                }
                scanner.results.clear();
                let key = id.clone();
                scanner.running = Some((id, thread::spawn(move || scan(key, root))));
                return Ok(json!({"scanning":true}));
            }
            if let Some((key, handle)) = &scanner.running {
                if key != &id {
                    return Err("请重新扫描该位置".into());
                }
                if !handle.is_finished() {
                    return Ok(json!({"scanning":true}));
                }
                scanner.results = scanner
                    .running
                    .take()
                    .unwrap()
                    .1
                    .join()
                    .map_err(|_| "扫描异常结束")??;
            }
            let entries: Vec<_> = self
                .scanner
                .results
                .iter()
                .filter(|e| e.root == id)
                .map(|e| {
                    let m = &e.model;
                    json!({
                        "key": e.key, "id": m.id, "name": m.name, "engine": m.kind(),
                        "quant": m.quant, "path": m.local, "size": m.size(),
                        "conflict": !self.can_import(m), "draft": m.is_draft()
                    })
                })
                .collect();
            return Ok(json!({"scanning":false,"items":entries}));
        }
        let dir = &self.dir;
        self.downloads.own(dir, &self.models)?;
        let mut next = self.storage.clone();
        let mut changed = None;
        match method {
            "storage.default" => {
                let root = next.root(dir, &id)?;
                if !root.is_dir() || (id != PRIMARY && canonical(root)? != root) {
                    return Err("目录不可用".into());
                }
                next.default = Some(id);
            }
            "storage.remove" => {
                if id == PRIMARY
                    || next.default_id() == id
                    || next.pins.values().any(|x| *x == id)
                    || next.imports.values().any(|(x, _)| *x == id)
                {
                    return Err("请先切换默认位置并解除该目录中的模型关联".into());
                }
                next.roots.remove(&id).ok_or("位置不存在")?;
            }
            "storage.import" => {
                let found = self
                    .scanner
                    .results
                    .iter()
                    .find(|e| e.key == id)
                    .ok_or("扫描结果已过期")?;
                let m = &found.model;
                let path = m.local.as_ref().ok_or("路径无效")?;
                if !path.starts_with(canonical(next.root(dir, &found.root)?)?)
                    || !self.can_import(m)
                {
                    return Err("该模型已有权重或任务，未替换现有目录".into());
                }
                let fresh = detect(path, m.kind(), m.is_draft())?;
                if fresh.id != m.id || fresh.fingerprint() != m.fingerprint() {
                    return Err("目录已变更，请重新扫描".into());
                }
                self.downloads.forget(dir, &self.models, &m.id)?;
                next.pins.remove(&m.id);
                next.imports
                    .insert(m.id.clone(), (found.root.clone(), path.clone()));
                changed = Some(fresh);
            }
            "storage.detach" => {
                if self.in_use(&id) || !self.models.iter().any(|m| m.id == id && m.imported) {
                    return Err("请先停止模型，仅可取消已导入的关联".into());
                }
                next.imports.remove(&id).ok_or("找不到导入记录")?;
                changed = Some(
                    Model::catalog(&self.home)?
                        .into_iter()
                        .find(|m| m.id == id)
                        .ok_or("找不到对应的内置模型")?,
                );
            }
            _ => return Err("不支持的存储操作".into()),
        }
        next.save(dir, &self.storage)?;
        self.storage = next;
        if let Some(m) = changed {
            self.verified.remove(&m.id);
            self.failed_checks.remove(&m.id);
            let index = self.models.iter().position(|x| x.id == m.id).unwrap();
            self.models[index] = m;
            self.planner.invalidate();
            self.preflight = Default::default();
        }
        Ok(self.state())
    }
}
