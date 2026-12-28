//! DeepSeek V4.1 Flash 1214 on ModelScope ships the tokenizer and tables but
//! omits the derived map. Only use it for the exact inputs it was built from.
use super::err;
use crate::catalog::Result;
use sha2::{Digest, Sha256};
use std::{fs, io::Write, path::Path, process::Command};

const CONFIG: &str = "8be45ce0476004a3f529fd896115a4a2e800a129ad2d3ec05b16050f52e21879";
const TOKENIZER: &str = "c90dfa01249db1be4245780a052ede752e1361c612ac6d08e2bdada7d599476b";
const MAP: &[u8] = include_bytes!("engram/dsv41-1214.json");

fn matches(path: &Path, size: u64, digest: &str) -> Result<bool> {
    let mut file = fs::File::open(path).map_err(err)?;
    if file.metadata().map_err(err)?.len() != size {
        return Ok(false);
    }
    let mut h = Sha256::new();
    std::io::copy(&mut file, &mut h).map_err(err)?;
    Ok(format!("{:x}", h.finalize()) == digest)
}

pub(super) fn prepare(cmd: &mut Command, model: &Path, home: &Path) -> Result<()> {
    let weights = if model.is_file() {
        model.parent().ok_or("无效的 GGUF 路径")?
    } else {
        model
    };
    let model = if weights.join("config.json").is_file() {
        weights
    } else {
        weights.parent().ok_or("缺少 DeepSeek 基础配置")?
    };
    let local = weights.join("engram_meta.json");
    let known = matches(&model.join("config.json"), 3311, CONFIG)?
        && matches(&model.join("tokenizer.json"), 6367257, TOKENIZER)?;
    if local.try_exists().map_err(err)? {
        if known {
            let info = fs::metadata(&local).map_err(err)?;
            if !info.is_file()
                || info.len() > 2 * 1024 * 1024
                || serde_json::from_slice::<serde_json::Value>(&fs::read(local).map_err(err)?)
                    .map_err(err)?
                    != serde_json::from_slice::<serde_json::Value>(MAP).map_err(err)?
            {
                return Err("engram_meta.json 与 DeepSeek V4.1 Flash 1214 不匹配".into());
            }
        }
        return Ok(());
    }
    if !known {
        return Err("缺少 engram_meta.json，当前配置或词表与内置 1214 版本不匹配".into());
    }
    // FastDSV41 checks the model directory first, then the process-local
    // cache. Leave read-only weights and the user's own cache untouched.
    let name = weights.file_name().ok_or("模型目录无效")?;
    let root = home.join("dsv41-1214");
    let cache = root.join(".cache/fastllm/engram");
    fs::create_dir_all(&cache).map_err(err)?;
    let mut file = name.to_owned();
    file.push("_engram_meta.json");
    install(&cache.join(file))?;
    cmd.env(if cfg!(windows) { "USERPROFILE" } else { "HOME" }, root);
    Ok(())
}

fn install(dest: &Path) -> Result<()> {
    if dest.try_exists().map_err(err)? {
        if dest.is_symlink()
            || !dest.is_file()
            || fs::metadata(dest).map_err(err)?.len() != MAP.len() as u64
            || fs::read(dest).map_err(err)? != MAP
        {
            return Err(format!("Engram 缓存校验失败，请检查 {}", dest.display()));
        }
        return Ok(());
    }
    let tmp = dest.with_file_name(format!(".{}.tmp", uuid::Uuid::new_v4()));
    let mut f = fs::File::create_new(&tmp).map_err(err)?;
    let result = (|| {
        f.write_all(MAP).map_err(err)?;
        drop(f);
        match fs::hard_link(&tmp, dest) {
            Ok(()) => Ok(()),
            Err(e)
                if e.kind() == std::io::ErrorKind::AlreadyExists
                    && fs::read(dest).map_err(err)? == MAP =>
            {
                Ok(())
            }
            Err(e) => Err(err(e)),
        }
    })();
    let _ = fs::remove_file(tmp);
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn map_matches_the_pinned_tokenizer_and_does_not_replace_foreign_files() {
        let value: serde_json::Value = serde_json::from_slice(MAP).unwrap();
        assert_eq!(value["token_map"].as_array().unwrap().len(), 129280);
        assert_eq!(value["compressed_vocab_size"], 99092);
        assert_eq!(
            format!("{:x}", Sha256::digest(serde_json::to_vec(&value).unwrap())),
            "8ea5de897c75d3b1a5cc7e04affa7942e46a552df83e540e9a0dd23719a2b87b"
        );
        let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        fs::create_dir(&dir).unwrap();
        let p = dir.join("map.json");
        install(&p).unwrap();
        install(&p).unwrap();
        assert_eq!(fs::read(&p).unwrap(), MAP);
        fs::write(&p, "foreign").unwrap();
        assert!(install(&p).is_err());
        assert_eq!(fs::read(&p).unwrap(), b"foreign");
        fs::write(dir.join("config.json"), "{}").unwrap();
        assert!(prepare(&mut Command::new("test"), &dir, &dir).is_err());
        fs::remove_dir_all(dir).unwrap();
    }
}
