//! The web picker lists one level at a time below server-defined data locations.
//! No recursive discovery or model inspection until the user chooses an item.
use super::*;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Selection {
    id: String,
    parts: Vec<String>,
    #[serde(default)]
    create: bool,
}

// Server-issued identifiers only. No HTTP method accepts absolute paths.
fn places(storage: &Storage) -> BTreeMap<String, PathBuf> {
    let mut locations = storage.roots.clone();
    locations.remove(storage.default_id());
    let mut add = |id: &str, path: PathBuf| {
        if path.is_absolute() && !path.is_symlink() {
            let Ok(path) = canonical(&path) else { return };
            if path.parent().is_some()
                && path.is_dir()
                && !locations.values().any(|p| p == &path)
                && storage.roots.get(storage.default_id()) != Some(&path)
            {
                locations.insert(id.to_owned(), path);
            }
        }
    };
    if let Some(home) = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }) {
        let home = PathBuf::from(home);
        add("models", home.join("models"));
        add("downloads", home.join("Downloads"));
        add("documents", home.join("Documents").join("Models"));
        if home.is_absolute() && home != Path::new("/root") && !home.join(".fastllm-hub").exists() {
            add("user", home);
        }
    }
    #[cfg(unix)]
    for (id, path) in [
        ("data", "/data"),
        ("mnt", "/mnt"),
        ("media", "/media"),
        ("shared", "/models"),
        ("workspace-models", "/workspace/models"),
    ] {
        add(id, path.into());
    }
    #[cfg(windows)]
    for drive in 'C'..='Z' {
        for dir in ["Models", "Data"] {
            add(
                &format!("drive-{drive}-{dir}").to_ascii_lowercase(),
                PathBuf::from(format!(r"{drive}:\{dir}")),
            );
        }
    }
    locations
}

fn gguf(path: &Path) -> bool {
    path.extension().is_some_and(|ext| ext == "gguf")
}

fn visible(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('.')
        && !name.ends_with(".part")
        && !name.ends_with(['.', ' '])
        && !name.contains(['/', '\\', ':'])
        && !name.chars().any(char::is_control)
}

impl Selection {
    fn resolve(&self, storage: &Storage) -> Result<PathBuf> {
        let invalid = "文件夹不可用，请重新选择。";
        let roots = places(storage);
        let root = roots.get(&self.id).ok_or(invalid)?;
        if self.id == storage.default_id() || self.parts.len() > 32 {
            return Err(invalid.into());
        }
        let mut path = root.clone();
        for name in &self.parts {
            if !visible(name) || name.len() > 1024 {
                return Err(invalid.into());
            }
            path.push(name);
        }
        if !canonical(&path).is_ok_and(|p| p == path && p.starts_with(root))
            || (!path.is_dir() && !(gguf(&path) && path.is_file()))
        {
            return Err(invalid.into());
        }
        Ok(path)
    }
}

fn entries(path: &Path) -> Result<Value> {
    let mut folders = vec![];
    let mut files = vec![];
    for e in fs::read_dir(path)
        .map_err(|_| "无法打开这个文件夹。")?
        .flatten()
    {
        let Ok(name) = e.file_name().into_string() else {
            continue;
        };
        if !visible(&name) {
            continue;
        }
        let Ok(kind) = e.file_type() else { continue };
        if kind.is_dir() {
            folders.push(name);
        } else if kind.is_file() && gguf(&e.path()) {
            files.push(name);
        }
        if folders.len() + files.len() > 2048 {
            return Err("文件夹内容过多，请选择更具体的模型目录。".into());
        }
    }
    folders.sort_unstable();
    files.sort_unstable();
    Ok(json!({"folders":folders,"files":files}))
}

impl Studio {
    pub(super) fn pick_storage(&mut self, method: &str, params: Value) -> Result<Value> {
        if method == "storage.places" {
            if params != json!({}) {
                return Err("无效的目录请求".into());
            }
            let roots: Vec<_> = places(&self.storage)
                .into_iter()
                .filter(|(_,p)| p.is_dir() && !p.starts_with(&self.home))
                .map(|(id,path)| json!({"registered":self.storage.roots.contains_key(&id),"id":id,"path":path}))
                .collect();
            return Ok(json!({"roots":roots}));
        }
        let selection = parse::<Selection>(params)?;
        if selection.create && method != "storage.library" {
            return Err("无效的目录请求".into());
        }
        let path = selection.resolve(&self.storage)?;
        if path.starts_with(&self.home)
            || path.starts_with(self.storage.root(&self.dir, self.storage.default_id())?)
        {
            return Err("请选择模型库以外的文件夹。".into());
        }
        if method == "storage.browse" {
            return entries(&path);
        }
        if method == "storage.library" {
            if selection.create {
                let folder = path.join("FastLLM-Models");
                if !path.is_dir()
                    || path.join(".fastllm-hub").exists()
                    || path.join("config.json").exists()
                    || path.join("model_index.json").exists()
                    || self
                        .models
                        .iter()
                        .any(|m| path.starts_with(m.path(&self.dir)))
                {
                    return Err("请在模型目录外新建文件夹。".into());
                }
                fs::create_dir(&folder).map_err(|e| match e.kind() {
                    std::io::ErrorKind::AlreadyExists => "FastLLM-Models 已存在，请直接选择它。",
                    _ => "无法创建文件夹，请选择可写的位置。",
                })?;
                if canonical(&folder).ok().as_ref() != Some(&folder) {
                    return Err("目录已变更，请重新选择。".into());
                }
                return self.set_library(&folder).inspect_err(|_| {
                    // Only the empty folder created for this selection may be removed.
                    let _ = fs::remove_dir(&folder);
                });
            }
            if !path.is_dir() || self.home.starts_with(&path) || self.media.uses_root(&path) {
                return Err("请选择独立的模型库文件夹。".into());
            }
            // Never use an entire data mount for managed downloads.
            if selection.parts.is_empty() && !self.storage.roots.contains_key(&selection.id) {
                return Err("请打开一个子文件夹，或新建模型库文件夹。".into());
            }
            return self.set_library(&path);
        }
        self.open_selection(&path)
    }

    pub(super) fn selected_weights(&self, path: &Path) -> Result<Found> {
        let file = path.is_file();
        let dir = if file {
            if !gguf(path) || path.is_symlink() {
                return Err("请选择 GGUF 文件。".into());
            }
            path.parent().ok_or("请选择 GGUF 文件。")?
        } else {
            path
        };
        let dir = Self::folder(dir)?;
        if dir.starts_with(self.storage.root(&self.dir, self.storage.default_id())?)
            || dir.starts_with(&self.dir)
            || dir
                .file_name()
                .is_some_and(|n| n.to_string_lossy().ends_with(".part"))
        {
            return Err("请选择模型库以外的模型文件夹。".into());
        }
        if file {
            Found::gguf(&dir, path)
        } else {
            Found::inspect(&dir, None)
        }
    }

    /// Native paths come from the local system picker. Web paths are resolved above.
    pub fn import_selected(&mut self, path: &Path) -> Result<Value> {
        self.sync_storage()?;
        #[cfg(feature = "release-tools")]
        if self.updates.task.is_some() {
            return Err("请等待组件更新完成".into());
        }
        if self.setup.as_ref().is_some_and(|s| s.running()) {
            return Err("正在准备模型，请等待完成。".into());
        }
        self.open_selection(path)
    }

    fn open_selection(&mut self, path: &Path) -> Result<Value> {
        if path.is_dir()
            && (path.join("model_index.json").is_file()
                || path.join("base_model/model_index.json").is_file()
                || path.join("base/audio_latent_stats.safetensors").is_file()
                || path
                    .join("DiT/distilled/diffusion_pytorch_model_ema_0_995.safetensors")
                    .is_file())
        {
            return Ok(json!({"media":self.inspect_media(path)?}));
        }
        let selected = self.selected_weights(path)?;
        let model = &selected.model;
        let id = model.id.clone();
        let state = if self
            .models
            .iter()
            .any(|m| m.id == id && m.local == model.local && m.installed(&m.path(&self.dir)))
        {
            self.state()
        } else {
            if !self.can_import(model) {
                return Err(
                    "已有同款模型或下载任务。请从列表选择已有模型，或先取消原关联。".into(),
                );
            }
            self.change_storage("storage.import", &selected.key, Some(&selected))?
        };
        Ok(json!({"id":id,"state":state}))
    }
}

impl Found {
    // Launch v1 opens the complete Hy4.1 checkpoint directory, including sharded weights.
    // Never silently switch a selected GGUF to another format in the same folder.
    fn gguf(dir: &Path, file: &Path) -> Result<Self> {
        if let Ok(found) = Self::inspect(file, None) {
            return Ok(found);
        }
        let unsupported = "请选择模型库支持的 GGUF 首分片，并保留配套配置和分词器。";
        let name = file
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or(unsupported)?;
        if name.to_ascii_lowercase().contains("dfly") {
            return Err("这是草稿文件，请选择主模型的 GGUF 文件。".into());
        }
        let found = Self::inspect(dir, None).map_err(|_| unsupported)?;
        if found.model.quant != "GGUF" || !found.model.has_part(name) {
            return Err(unsupported.into());
        }
        Ok(found)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picker_lists_only_the_chosen_level_and_keeps_web_requests_in_bounds() {
        let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        fs::create_dir(&dir).unwrap();
        let root = canonical(&dir).unwrap();
        fs::create_dir(root.join("模型")).unwrap();
        fs::create_dir(root.join(".hidden")).unwrap();
        fs::write(root.join("model.gguf"), b"GGUF").unwrap();
        fs::write(root.join("模型/part.gguf"), b"GGUF").unwrap();
        fs::write(root.join("config.json"), b"{}").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(std::env::temp_dir(), root.join("outside")).unwrap();
        let mut storage = Storage::default();
        let id = storage.register(root.clone()).unwrap();
        let select = |name: &str| Selection {
            id: id.clone(),
            parts: vec![name.into()],
            create: false,
        };
        assert_eq!(
            entries(&root).unwrap(),
            json!({"folders":["模型"],"files":["model.gguf"]})
        );
        assert_eq!(select("模型").resolve(&storage).unwrap(), root.join("模型"));
        for name in [
            "..",
            "../x",
            r"..\x",
            "/x",
            "config.json",
            "outside",
            ".hidden",
            "模型/part.gguf",
        ] {
            assert!(select(name).resolve(&storage).is_err());
        }
        storage.default = Some(id.clone());
        assert!(select("model.gguf").resolve(&storage).is_err());
        fs::remove_dir_all(root).unwrap();
    }
}
