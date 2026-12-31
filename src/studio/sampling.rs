use super::Model;
use serde_json::Value;
use std::{
    fs::File,
    io::{self, BufReader, Read},
    path::Path,
};

impl Model {
    pub(in crate::studio) fn sampling_top_k(&self, dir: &Path) -> u32 {
        // Use only the selected main weights. A directory may also contain
        // a speculative model, a projector or another quantization.
        let main = if self.kind() == "fasthy4flash" {
            self.files
                .iter()
                .filter(|f| {
                    f.name.ends_with(".gguf")
                        && !f.name.starts_with("dfly/")
                        && !f.name.to_ascii_lowercase().contains("engram")
                })
                .map(|f| f.name.as_str())
                .min()
        } else {
            self.files
                .iter()
                .find(|f| f.name.ends_with(".gguf"))
                .map(|f| f.name.as_str())
        };
        defaults(dir, main).unwrap_or(if self.kind() == "fastmuse" { 64 } else { 20 })
    }
}

fn defaults(dir: &Path, main: Option<&str>) -> Option<u32> {
    main.and_then(|name| {
        let file = open(&dir.join(name))?;
        gguf(BufReader::new(file.take(64 << 20)))
    })
    .or_else(|| json_top_k(&dir.join("generation_config.json")))
    .or_else(|| json_top_k(&dir.join("config.json")))
}

fn open(path: &Path) -> Option<File> {
    if !path.symlink_metadata().ok()?.is_file() {
        return None;
    }
    File::open(path).ok()
}

fn json_top_k(path: &Path) -> Option<u32> {
    let mut bytes = Vec::new();
    open(path)?.take(1 << 20).read_to_end(&mut bytes).ok()?;
    let config: Value = serde_json::from_slice(&bytes).ok()?;
    let read = |v: &Value| u32::try_from(v["top_k"].as_u64()?).ok();
    read(&config)
        .or_else(|| read(&config["generation_config"]))
        .or_else(|| read(&config["text_config"]))
}

// GGUF v2/v3 metadata is length-prefixed. Walk fields rather than searching
// raw bytes, since arbitrary strings (including tokens) can contain the key.
fn gguf(mut r: impl Read) -> Option<u32> {
    fn uint(r: &mut impl Read, size: usize) -> Option<u64> {
        let mut bytes = [0; 8];
        r.read_exact(&mut bytes[..size]).ok()?;
        Some(u64::from_le_bytes(bytes))
    }
    fn skip(r: &mut impl Read, len: u64) -> Option<()> {
        (io::copy(&mut r.take(len), &mut io::sink()).ok()? == len).then_some(())
    }
    const KEY: &[u8] = b"general.sampling.top_k";
    const SIZES: [u64; 13] = [1, 1, 2, 2, 4, 4, 4, 1, 0, 0, 8, 8, 8];
    if uint(&mut r, 4)? != u32::from_le_bytes(*b"GGUF") as u64 || !matches!(uint(&mut r, 4)?, 2 | 3)
    {
        return None;
    }
    uint(&mut r, 8)?; // tensor count
    for _ in 0..uint(&mut r, 8)?.min(65536) {
        let len = uint(&mut r, 8)?;
        let found = if len == KEY.len() as u64 {
            let mut name = [0; KEY.len()];
            r.read_exact(&mut name).ok()?;
            name == KEY
        } else {
            skip(&mut r, len)?;
            false
        };
        let mut kind = uint(&mut r, 4)? as usize;
        if found && matches!(kind, 0..=5 | 10 | 11) {
            let size = SIZES[kind] as usize;
            let k = uint(&mut r, size)?;
            if kind % 2 == 1 && k >> (size * 8 - 1) != 0 {
                return None;
            }
            return u32::try_from(k).ok();
        }
        let count = if kind == 9 {
            kind = uint(&mut r, 4)? as usize;
            uint(&mut r, 8)?
        } else {
            1
        };
        match kind {
            8 => {
                for _ in 0..count {
                    let len = uint(&mut r, 8)?;
                    skip(&mut r, len)?;
                }
            }
            9 => return None,
            _ => skip(&mut r, SIZES.get(kind)?.checked_mul(count)?)?,
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn header(k: i32) -> Vec<u8> {
        fn string(buf: &mut Vec<u8>, s: &str) {
            buf.extend((s.len() as u64).to_le_bytes());
            buf.extend(s.as_bytes());
        }
        let mut data = b"GGUF".to_vec();
        data.extend(3u32.to_le_bytes());
        data.extend(1u64.to_le_bytes());
        data.extend(2u64.to_le_bytes());
        string(&mut data, "tokenizer.ggml.tokens");
        data.extend(9u32.to_le_bytes());
        data.extend(8u32.to_le_bytes());
        data.extend(1u64.to_le_bytes());
        string(&mut data, "general.sampling.top_k");
        string(&mut data, "general.sampling.top_k");
        data.extend(5u32.to_le_bytes());
        data.extend(k.to_le_bytes());
        data
    }

    #[test]
    fn sampling_precedence_and_explicit_zero() {
        let dir = std::env::temp_dir().join(format!("hub-sampling-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&dir).unwrap();
        assert_eq!(defaults(&dir, None), None);
        fs::write(dir.join("config.json"), r#"{"text_config":{"top_k":32}}"#).unwrap();
        assert_eq!(defaults(&dir, None), Some(32));
        let generation = dir.join("generation_config.json");
        fs::write(&generation, r#"{"top_k":-1}"#).unwrap();
        assert_eq!(defaults(&dir, None), Some(32));
        fs::write(&generation, r#"{"top_k":0}"#).unwrap();
        assert_eq!(defaults(&dir, None), Some(0));
        fs::write(dir.join("main.gguf"), header(64)).unwrap();
        assert_eq!(defaults(&dir, Some("main.gguf")), Some(64));
        assert_eq!(defaults(&dir, None), Some(0));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn gguf_checks_field_type_and_bounds() {
        assert_eq!(gguf(&header(0)[..]), Some(0));
        assert_eq!(gguf(&header(-1)[..]), None);
        let mut data = header(64);
        for n in 0..data.len() {
            assert_eq!(gguf(&data[..n]), None);
        }
        data[24..32].copy_from_slice(&u64::MAX.to_le_bytes());
        assert_eq!(gguf(&data[..]), None);
    }
}
