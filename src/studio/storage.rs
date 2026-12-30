//! Only the active library receives new downloads. Imports remain read-only file references.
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

mod picker;
const FILE: &str = "storage-v1.json";
pub(super) const PRIMARY: &str = "default";
#[derive(Clone, Serialize, Deserialize, Default, PartialEq)]
pub(super) struct Storage {
    roots: BTreeMap<String, PathBuf>,
    default: Option<String>,
    pins: BTreeMap<String, String>,
    // Older records include the location used to discover the model.
    imports: BTreeMap<String, (Option<String>, PathBuf)>,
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
    pub(super) fn media_roots(&self) -> impl Iterator<Item = &PathBuf> {
        self.roots.values()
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
        if let Some(id) = self.pins.get(&m.id) {
            return id;
        }
        if m.path(dir).exists() || m.progress(dir) > 0 {
            return PRIMARY;
        }
        self.default_id()
    }
    fn register(&mut self, path: PathBuf) -> Result<String> {
        if self.roots.len() >= 32 || self.roots.values().any(|p| p == &path) {
            return Err("文件夹重复或已达 32 个授权位置。".into());
        }
        let id = uuid::Uuid::new_v4().simple().to_string();
        self.roots.insert(id.clone(), path);
        Ok(id)
    }
    fn library_allowed(&self, path: &Path, models: &[Model]) -> bool {
        !path.join("config.json").is_file()
            && !path.join("params.json").is_file()
            && !path.join("model_index.json").exists()
            && !path.join("base_model/model_index.json").exists()
            && !path.join(".fastllm-hub").exists()
            && !self
                .imports
                .values()
                .map(|(_, p)| p)
                .chain(models.iter().filter_map(|m| m.local.as_ref()))
                .any(|p| path.starts_with(p) || p.starts_with(path))
    }
    fn select_library(&mut self, dir: &Path, id: &str, models: &[Model]) -> Result<()> {
        let root = self.root(dir, id)?;
        if id == PRIMARY && !root.try_exists().map_err(err)? {
            fs::create_dir_all(root).map_err(err)?;
        }
        let path = canonical(root)?;
        if !path.is_dir() || (id != PRIMARY && path != root) {
            return Err("文件夹不可用，请检查路径。".into());
        }
        if !self.library_allowed(&path, models) {
            return Err("请选择专用的模型库文件夹。已有模型请使用「导入本地模型」。".into());
        }
        self.default = Some(id.to_owned());
        Ok(())
    }
    pub(super) fn pinned(&self, id: &str) -> bool {
        self.pins.contains_key(id)
    }
    pub(super) fn bind(&self, dir: &Path, models: &mut Vec<Model>) -> Result<()> {
        // Local-only weights have no downloadable snapshot. Preserve a
        // detachable record even when their mount is currently unavailable.
        if self.imports.contains_key(Model::LOCAL_QWEN)
            && !models.iter().any(|m| m.id == Model::LOCAL_QWEN)
        {
            models.push(Model {
                id: Model::LOCAL_QWEN.into(),
                family: "qwen4".into(),
                name: "Qwen4 35B A3B BF16".into(),
                quant: "BF16".into(),
                file: Model::LOCAL_QWEN.into(),
                ..Model::default()
            });
        }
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
                let allowed = id.as_deref().is_none_or(|id| {
                    self.root(dir, id)
                        .and_then(canonical)
                        .is_ok_and(|root| path.starts_with(root))
                });
                if allowed {
                    if let Ok(mut found) = detect(path, m.kind(), m.is_draft()) {
                        // Existing launch presets refer to the IDs used before variants were split.
                        if matches!(
                            (m.id.as_str(), found.id.as_str()),
                            ("fasthy4flash", "hy4.1-flash-nvfp4" | "hy4.1-flash-bf16")
                                | ("fastmuse", "muse-1.5-fp8")
                                | ("fastmuse-dflash2", "muse-1.5-dflash2")
                        ) {
                            found.id.clone_from(&m.id);
                        }
                        if found.id == m.id {
                            *m = found;
                            continue;
                        }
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
    root: Option<String>,
    model: Model,
}
impl Found {
    fn inspect(path: &Path, root: Option<String>) -> Result<Self> {
        use sha2::{Digest, Sha256};
        let model = if path.join("model.safetensors").is_file()
            && !path.join("model.safetensors.index.json").is_file()
        {
            detect(path, "fastq4", true).or_else(|_| detect(path, "fastmuse", true))?
        } else {
            detect(path, "", false)?
        };
        let key = format!(
            "{:x}",
            Sha256::digest(format!(
                "{}|{}|{}|{}",
                root.as_deref().unwrap_or_default(),
                path.display(),
                model.id,
                model.fingerprint()
            ))
        );
        Ok(Self { key, root, model })
    }
    fn view(&self, studio: &Studio) -> Value {
        let m = &self.model;
        json!({
            "key":self.key,"id":m.id,"name":m.name,"engine":m.kind(),
            "quant":m.quant,"path":m.local,"size":m.size(),
            "conflict":!studio.can_import(m),"draft":m.is_draft()
        })
    }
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
    if path.is_file() {
        let mut m = Model::scan_directory(path)?;
        if m.format() != Some("gguf") && !m.is_draft()
            || !kind.is_empty() && (m.kind() != kind || m.is_draft() != draft)
        {
            return Err("GGUF 文件与已选模型不匹配".into());
        }
        m.imported = true;
        return Ok(m);
    }
    let mut m = if draft {
        let (draft_id, files) = Model::external_draft(path, kind).ok_or("不匹配的草稿")?;
        let mut d = Model::with_bundles(Vec::new())?
            .into_iter()
            .find(|d| d.id == draft_id)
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
    m.intro = "只读导入，原文件由你管理。".into();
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
            if let Ok(found) = Found::inspect(&path, Some(id.clone())) {
                results.push(found);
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
            if self.storage.roots != next.roots {
                self.media.clear_candidates();
            }
            self.storage = next;
        }
        Ok(())
    }
    /// CLI and native desktop selection never register a new download location.
    pub fn inspect_import(&mut self, path: &Path) -> Result<Value> {
        self.sync_storage()?;
        let found = self.selected_weights(path)?;
        let item = found.view(self);
        self.scanner.results = vec![found];
        Ok(item)
    }
    // A native folder choice updates the library atomically, without scanning.
    pub fn set_library(&mut self, path: &Path) -> Result<Value> {
        self.sync_storage()?;
        let path = Self::folder(path)?;
        if path != self.dir
            && (path.starts_with(&self.home)
                || self.home.starts_with(&path)
                || self.media.uses_root(&path)
                || self.models.iter().any(|m| {
                    path.starts_with(m.path(&self.dir)) || path.starts_with(m.staged(&self.dir))
                }))
        {
            return Err("请选择独立的模型库文件夹。".into());
        }
        let mut next = self.storage.clone();
        let id = if canonical(&self.dir).is_ok_and(|p| p == path) {
            PRIMARY.to_owned()
        } else if let Some((id, _)) = next.roots.iter().find(|(_, p)| **p == path) {
            id.clone()
        } else {
            next.register(path)?
        };
        next.select_library(&self.dir, &id, &self.models)?;
        next.save(&self.dir, &self.storage)?;
        self.storage = next;
        Ok(self.state())
    }
    fn folder(path: &Path) -> Result<PathBuf> {
        if !path.is_absolute() || !path.is_dir() {
            return Err("请指定本机已存在的文件夹绝对路径。".into());
        }
        let path = canonical(path)?;
        if path.parent().is_none() || path.to_str().is_none() {
            return Err("请选择独立的文件夹。".into());
        }
        Ok(path)
    }
    // The server operator can authorize additional web choices through the CLI.
    pub fn register_storage(&mut self, path: &Path) -> Result<String> {
        self.sync_storage()?;
        let path = Self::folder(path)?;
        if canonical(&self.dir).is_ok_and(|p| p == path) {
            return Err("该文件夹已登记。".into());
        }
        let mut next = self.storage.clone();
        let id = next.register(path)?;
        next.save(&self.dir, &self.storage)?;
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
                "library_allowed": id == self.storage.default_id() || self.storage.library_allowed(path, &self.models),
                "free_bytes": if available { models::free_space(disk) } else { None },
                "reserved": reserved, "used": used
            }));
        }
        locations
    }
    fn can_import(&self, m: &Model) -> bool {
        let Some(path) = &m.local else { return false };
        if self
            .storage
            .root(&self.dir, self.storage.default_id())
            .is_ok_and(|root| path.starts_with(root) || root.starts_with(path))
            || path.starts_with(&self.dir)
            || self.models.iter().filter(|x| !x.local()).any(|x| {
                path.starts_with(x.staged(&self.dir)) || path.starts_with(x.path(&self.dir))
            })
        {
            return false;
        }
        let Some(current) = self.models.iter().find(|x| x.id == m.id) else {
            return m.id == Model::LOCAL_QWEN;
        };
        !current.local()
            && !self.downloads.pending(&m.id)
            && !self.in_use(&m.id)
            && current.progress(&self.dir) == 0
            && !current.path(&self.dir).exists()
    }
    pub(super) fn in_use(&self, id: &str) -> bool {
        if self.models.iter().any(|m| {
            m.id == id && m.category() != "text" && self.media.uses_model(&m.path(&self.dir))
        }) {
            return true;
        }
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
            if !self.downloads.pending(&d.id) && !self.failed_checks.contains_key(&d.id) {
                if (d.local() || d.managed(&self.dir)) && d.installed(&p) {
                    resolved.draft = Some(d.entry(&p));
                } else if !p.exists() {
                    resolved.draft = m.adjacent_draft(d);
                }
            }
        }
        resolved
    }
    pub(super) fn storage_call(&mut self, method: &str, p: Value) -> Result<Value> {
        if matches!(
            method,
            "storage.places" | "storage.library" | "storage.browse" | "storage.choose"
        ) {
            return self.pick_storage(method, p);
        }
        let id = parse::<Id>(p)?.id;
        if method == "storage.scan" || method == "storage.results" {
            let root = self.storage.root(&self.dir, &id)?.to_owned();
            let scanner = &mut self.scanner;
            if method == "storage.scan" {
                if id == PRIMARY || id == self.storage.default_id() {
                    return Err("请单独选择模型库之外的模型文件夹。".into());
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
                .filter(|e| e.root.as_deref() == Some(&id))
                .map(|e| e.view(self))
                .collect();
            return Ok(json!({"scanning":false,"items":entries}));
        }
        self.change_storage(method, &id, None)
    }

    fn change_storage(
        &mut self,
        method: &str,
        id: &str,
        selected: Option<&Found>,
    ) -> Result<Value> {
        let dir = &self.dir;
        self.downloads.own(dir, &self.models)?;
        let mut next = self.storage.clone();
        let mut changed = None;
        match method {
            "storage.default" => next.select_library(dir, id, &self.models)?,
            "storage.remove" => {
                if id == PRIMARY
                    || next.default_id() == id
                    || next.pins.values().any(|x| x == id)
                    || self.media.uses_root(next.root(dir, id)?)
                    || next.imports.values().any(|(x, _)| x.as_deref() == Some(id))
                {
                    return Err("请先切换默认位置并解除该目录中的模型关联".into());
                }
                next.roots.remove(id).ok_or("位置不存在")?;
            }
            "storage.import" => {
                let found = selected
                    .or_else(|| self.scanner.results.iter().find(|e| e.key == id))
                    .ok_or("模型信息已过期，请重新选择")?;
                let m = &found.model;
                let path = m.local.as_ref().ok_or("路径无效")?;
                if let Some(root) = &found.root {
                    if !path.starts_with(canonical(next.root(dir, root)?)?) {
                        return Err("导入路径已变化，请重新选择。".into());
                    }
                }
                if found.root.as_deref() == Some(next.default_id()) || !self.can_import(m) {
                    return Err("请选择模型库外的独立目录，并确认没有同款模型或下载任务。".into());
                }
                let entry = m.entry(path);
                let fresh = detect(&entry, m.kind(), m.is_draft())?;
                if fresh.id != m.id || fresh.fingerprint() != m.fingerprint() {
                    return Err("目录已变更，请重新选择".into());
                }
                self.downloads.forget(dir, &self.models, &m.id)?;
                next.pins.remove(&m.id);
                next.imports.insert(m.id.clone(), (None, entry));
                changed = Some(fresh);
            }
            "storage.detach" => {
                if self.in_use(id) || !self.models.iter().any(|m| m.id == id && m.imported) {
                    return Err("请先停止模型，仅可取消已导入的关联".into());
                }
                next.imports.remove(id).ok_or("找不到导入记录")?;
                if id != Model::LOCAL_QWEN {
                    changed = Some(
                        Model::catalog(&self.home)?
                            .into_iter()
                            .find(|m| m.id == id)
                            .ok_or("找不到对应的内置模型")?,
                    );
                }
            }
            _ => return Err("不支持的存储操作".into()),
        }
        next.save(dir, &self.storage)?;
        self.storage = next;
        if method == "storage.remove" {
            self.media.clear_candidates();
        }
        if changed.is_some() || method == "storage.detach" {
            let key = changed.as_ref().map_or(id, |m| m.id.as_str());
            self.verified.remove(key);
            self.failed_checks.remove(key);
            if let Some(i) = self.models.iter().position(|x| x.id == key) {
                if let Some(m) = changed {
                    self.models[i] = m;
                } else {
                    self.models.remove(i);
                }
            } else if let Some(m) = changed {
                self.models.push(m);
            }
            self.planner.invalidate();
            self.preflight = Default::default();
        }
        Ok(self.state())
    }
}
