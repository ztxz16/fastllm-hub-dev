use super::*;

// The storage identity remains the snapshot directory. Only the launch
// boundary receives the selected GGUF file, never an arbitrary RPC path.
impl Model {
    pub(in crate::studio) fn check_activation(&self, precision: Option<&str>) -> Result<()> {
        if matches!(precision, Some("bf16" | "a8"))
            && !(self.kind() == "fastmuse" && self.format() == Some("gguf"))
        {
            return Err(
                "激活精度 BF16 / A8 仅适用于 FastMuse GGUF。其他模型请使用自动或支持的计算精度。".into(),
            );
        }
        Ok(())
    }

    pub(in crate::studio) fn entry(&self, dir: &Path) -> PathBuf {
        if self.kind() != "fasthy4flash" && self.category() == "text" {
            if let Some(f) = self.files.iter().find(|f| f.name.ends_with(".gguf")) {
                return dir.join(&f.name);
            }
        }
        dir.to_owned()
    }

    pub(in crate::studio) fn format(&self) -> Option<&'static str> {
        match (self.kind(), self.quant.as_str()) {
            ("fastq4", "BF16") if !self.is_draft() => Some("bf16-stacked"),
            ("fastmuse", "INT4") => Some("int4"),
            ("fastmuse", "NVFP4") => Some("nvfp4"),
            ("fastmuse", "W8A8") => Some("w8a8"),
            ("fastmuse" | "fastq4" | "fastdsv41", q) if q.starts_with("GGUF") => Some("gguf"),
            _ => None,
        }
    }

    pub(in crate::studio) fn check_format(&self, desc: &serde_json::Value) -> Result<()> {
        let Some(format) = self.format() else {
            return Ok(());
        };
        if !desc["formats"]
            .as_array()
            .is_some_and(|v| v.iter().any(|f| f == format))
        {
            return Err("当前引擎版本尚不支持该权重格式，请更新引擎。".into());
        }
        Ok(())
    }
    pub(in crate::studio) fn external_spec(&self) -> &'static str {
        if self.kind() == "fastdsv41" {
            "dspark"
        } else {
            "dflash2"
        }
    }

    pub(super) fn gguf_snapshot(path: &Path) -> Result<Option<Self>> {
        // Match a pinned layout, then let the engine inspect the actual
        // architecture, tensor shapes and quantization before launch.
        let catalog = Self::with_bundles(Vec::new())?;
        let file = path.is_file();
        let mut found = None;
        for mut m in catalog {
            if m.kind() == "fasthy4flash" || m.category() != "text" {
                continue;
            }
            let Some(first) = m.files.iter().find(|f| f.name.ends_with(".gguf")) else {
                continue;
            };
            let name = Path::new(&first.name);
            let single = file
                && m.kind() == "fastq4"
                && m.id.starts_with("qwen4-gguf-")
                && path.file_name().and_then(|s| s.to_str())
                    == first
                        .name
                        .split_once("-00001-of-")
                        .map(|(a, _)| format!("{a}.gguf"))
                        .as_deref();
            let base = if file {
                if !single && !path.ends_with(name) {
                    continue;
                }
                let mut root = path;
                for _ in name.components() {
                    root = root.parent().ok_or("模型路径无效")?;
                }
                root
            } else {
                if !path.join(name).is_file() {
                    continue;
                }
                path
            };
            // ISTA and Xylolabs use identical filenames for two different
            // quantizations, with distinct sizes and different draft files.
            if !single && bytes(&base.join(name)) != first.size {
                continue;
            }
            if found.is_some() {
                return Err("目录内有多种精度，请选择主模型的首个 GGUF 分片。".into());
            }
            let mut names = BTreeSet::new();
            if single {
                names.insert(path.file_name().unwrap().to_string_lossy().into_owned());
            } else {
                for f in &m.files {
                    if f.name.ends_with(".gguf") {
                        names.insert(f.name.clone());
                    }
                }
            }
            if !m.is_draft() {
                let required: &[&str] = match m.kind() {
                    "fastq4" => &["config.json", "tiktoken.model", "tokenizer_config.json"],
                    "fastdsv41" => &["config.json", "tokenizer.json", "tokenizer_config.json"],
                    _ => &[],
                };
                names.extend(required.iter().map(|n| n.to_string()));
            }
            for f in names.iter().filter(|s| s.ends_with(".gguf")) {
                let path = base.join(f);
                if !single
                    && !m
                        .files
                        .iter()
                        .any(|p| p.name == *f && p.size == bytes(&path))
                {
                    return Err(format!("缺少或未完整下载分片 {f}"));
                }
                let mut header = [0; 24];
                File::open(path)
                    .and_then(|mut h| h.read_exact(&mut header))
                    .map_err(|_| format!("缺少或无法读取分片 {f}"))?;
                let tensors = u64::from_le_bytes(header[8..16].try_into().unwrap());
                let metadata = u64::from_le_bytes(header[16..].try_into().unwrap());
                if !matches!(&header[..8], b"GGUF\x03\0\0\0" | b"GGUF\x02\0\0\0")
                    // A split can store all metadata in an empty first shard.
                    || (tensors == 0 && (metadata == 0 || !f.contains("-00001-of-")))
                    || tensors > 1_000_000
                    || metadata > 1_000_000
                {
                    return Err("GGUF 文件头无效".into());
                }
            }
            m.files =
                local_files(base, names).ok_or("缺少 GGUF 配套配置或分词器，请检查模型目录。")?;
            if !m.contained(base)
                || base.join(".invalid").exists()
                || base.join(".fastllm-hub").exists()
            {
                return Err("请选择独立且完整的外部 GGUF 模型目录。".into());
            }
            m.local = Some(base.to_owned());
            m.repo.clear();
            m.revision.clear();
            m.intro = "使用本地 GGUF 权重。".into();
            found = Some(m);
        }
        Ok(found)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_file_needs_its_own_config_and_valid_header() {
        let dir = env::temp_dir().join(format!("hub-gguf-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&dir).unwrap();
        let file = dir.join("Qwen4-35B-A3B-Q4_K_M.gguf");
        let mut header = [0; 24];
        header[..8].copy_from_slice(b"GGUF\x03\0\0\0");
        header[8] = 1;
        fs::write(&file, header).unwrap();
        assert!(Model::gguf_snapshot(&file).is_err());
        for name in ["config.json", "tiktoken.model", "tokenizer_config.json"] {
            fs::write(dir.join(name), b"{}").unwrap();
        }
        let m = Model::gguf_snapshot(&file).unwrap().unwrap();
        assert_eq!(m.entry(&dir), file);
        assert_eq!(m.id, "qwen4-gguf-q4_k_m");
        assert_eq!(m.draft_id(), Some("fastq4-dflash2"));
        fs::write(&file, b"GGUF").unwrap();
        assert!(Model::gguf_snapshot(&file).is_err());
        fs::remove_dir_all(dir).unwrap();
    }
}
