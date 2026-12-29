use super::*;

// Each path is relative to one snapshot. Refuse links at every directory
// boundary before writing, repairing, publishing or removing managed files.
fn safe_path(name: &str) -> bool {
    name.len() <= 320
        && name.split('/').count() <= 5
        && name.split('/').all(|p| {
            !p.is_empty()
                && p.len() <= 160
                && p.as_bytes()[0].is_ascii_alphanumeric()
                && p.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
                && !p.contains("..")
                && !p.ends_with('.')
        })
}

fn pinned(repo: &str, rev: &str) -> bool {
    repo.split('/').count() == 2
        && safe_path(repo)
        && rev.len() == 40
        && rev
            .bytes()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
}

impl Model {
    pub(super) fn validate_bundle(&self) -> Result<()> {
        let mut paths = BTreeSet::new();
        if !crate::catalog::token(&self.id)
            || self.kind() == "unsupported"
            || self.file.contains('/')
            || !safe_path(&self.file)
            || !pinned(&self.repo, &self.revision)
            || self.files.is_empty()
            || self.files.len() > 2048
            || self.files.iter().any(|p| {
                !safe_path(&p.name)
                    || !paths.insert(p.name.to_ascii_lowercase())
                    || p.size == 0
                    || p.size > 1 << 40
                    || p.sha256.len() != 64
                    || !p
                        .sha256
                        .bytes()
                        .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
                    || !(p.name.ends_with(".safetensors")
                        || p.name.ends_with(".gguf")
                        || p.name.ends_with(".json")
                        || p.name.ends_with(".jinja")
                        || p.name.ends_with(".txt")
                        || matches!(
                            p.name.as_str(),
                            "LICENSE" | "USAGE_POLICY.md" | "tiktoken.model" | "base_model/LICENSE"
                        ))
            })
            || self.bundle.sources.iter().any(|(name, s)| {
                !self.has_part(name) || !pinned(&s.repo, &s.revision) || !safe_path(&s.path)
            })
        {
            return Err(format!("内置模型清单无效：{}", self.id));
        }
        Ok(())
    }
    fn subdirs(&self) -> BTreeSet<&str> {
        self.files
            .iter()
            .flat_map(|p| p.name.match_indices('/').map(|(n, _)| &p.name[..n]))
            .collect()
    }
    pub(super) fn prepare_tree(&self, dir: &Path, create: bool) -> Result<()> {
        for name in self.subdirs() {
            let path = dir.join(name);
            match fs::symlink_metadata(&path) {
                Ok(m) if m.is_dir() && !m.is_symlink() => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    if create {
                        fs::create_dir(&path).map_err(err)?
                    }
                }
                _ => return Err("模型子目录无效或包含链接".into()),
            }
        }
        Ok(())
    }
    pub(super) fn clear_stage(&self, dir: &Path) -> Result<()> {
        reuse::clear_scratch(dir)?;
        for name in self.subdirs() {
            let path = dir.join(name);
            if path.is_dir() {
                reuse::clear_scratch(&path)?
            }
        }
        Ok(())
    }
    pub(super) fn check_tree(&self, root: &Path, partial: bool) -> Result<()> {
        self.prepare_tree(root, false)?;
        if partial {
            self.clear_stage(root)?;
        }
        let dirs = self.subdirs();
        let files = self
            .files
            .iter()
            .map(|p| p.name.as_str())
            .collect::<BTreeSet<_>>();
        for name in std::iter::once("").chain(dirs.iter().copied()) {
            let folder = root.join(name);
            if !folder.try_exists().map_err(err)? {
                continue;
            }
            for entry in fs::read_dir(folder).map_err(err)? {
                let e = entry.map_err(err)?;
                let child = e
                    .file_name()
                    .into_string()
                    .map_err(|_| "模型目录含未知文件")?;
                let key = if name.is_empty() {
                    child
                } else {
                    format!("{name}/{child}")
                };
                let t = e.file_type().map_err(err)?;
                if !(t.is_dir() && dirs.contains(key.as_str())
                    || t.is_file()
                        && (files.contains(key.as_str())
                            || matches!(key.as_str(), ".invalid" | ".fastllm-hub")))
                {
                    return Err("目录含其他文件，已保留全部内容".into());
                }
            }
        }
        Ok(())
    }
    pub(super) fn remove_empty_dirs(&self, root: &Path) -> Result<()> {
        for d in self.subdirs().into_iter().rev() {
            let p = root.join(d);
            if p.try_exists().map_err(err)? {
                fs::remove_dir(p).map_err(err)?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn builtins_and_layouts() {
        let root = env::temp_dir().join(format!("hub-catalog-{}", uuid::Uuid::new_v4()));
        let all = Model::published(&root).unwrap();
        assert!(all.iter().any(|m| m.id == "muse-1.5-fp8"));
        assert!(all.iter().any(|m| m.id == "muse-1.5-ista-iq3_s"));
        assert!(all
            .iter()
            .filter(|m| m.kind() == "fastmuse")
            .all(|m| m.id.starts_with("muse-1.5-")));
        assert!(!all.iter().any(|m| m.bundle.download_only));
        for d in all.iter().filter(|m| m.is_draft()) {
            assert!(
                all.iter().any(|m| m.draft_id() == Some(d.id.as_str())),
                "orphan draft {}",
                d.id
            );
        }
        for m in all.iter().filter(|m| m.format() == Some("gguf")) {
            let file = m.entry(&root);
            assert_eq!(file.extension().unwrap(), "gguf");
            assert!(!file.to_string_lossy().contains("-00002-of-"));
            assert!(m
                .check_format(&serde_json::json!({"formats":["fp8"]}))
                .is_err());
        }
        for m in &all {
            if let Some(d) = m.draft_id() {
                assert!(all.iter().any(|v| v.id == d
                    && v.is_draft()
                    && v.family == m.family
                    && !v.bundle.download_only))
            }
        }
        let mut m = all.into_iter().find(|m| m.id == "pika-h3-flex").unwrap();
        assert!(m
            .source(
                m.files
                    .iter()
                    .find(|p| p.name == "base_model/model_index.json")
                    .unwrap()
            )
            .contains("/MiniMax/MiniMax-H3/resolve/"));
        assert!(!m.is_text_target());
        assert!(!safe_path("x/../weights"));
        assert!(!safe_path("x\\weights"));
        for f in &mut m.files {
            f.size = 2;
            f.sha256 = format!("{:x}", Sha256::digest(b"{}"));
        }
        let cancel = AtomicBool::new(false);
        let get =
            |_: &str, p: &Path, _: u64, _: &dyn Fn() -> bool| fs::write(p, b"{}").map_err(err);
        m.transfer_with(&root, &cancel, &Progress::default(), &get)
            .unwrap();
        let path = m.path(&root);
        assert!(m.installed(&path));
        let extra = path.join("base_model/other");
        fs::write(&extra, b"x").unwrap();
        assert!(m.remove(&root, false).is_err());
        assert!(m.installed(&path));
        fs::remove_file(&extra).unwrap();
        fs::remove_file(path.join("base_model/model_index.json")).unwrap();
        m.verify_with(&root, &cancel, &Progress::default(), true, &get)
            .unwrap();
        assert!(m.installed(&path));
        m.remove(&root, false).unwrap();
        assert!(!path.exists());
        fs::remove_dir_all(root).unwrap();
    }
}
