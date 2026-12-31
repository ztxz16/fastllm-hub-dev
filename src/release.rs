//! Offline package tools. No network endpoints accept signing keys or filesystem paths.
use crate::catalog::{Artifact, Blob, Catalog, Delta, Result, LIMIT};
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Write},
    path::Path,
};
use zstd::zstd_safe::{self as z, CParameter};

pub fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}
pub fn read(path: &Path, limit: u64) -> Result<Vec<u8>> {
    let mut out = vec![];
    fs::File::open(path)
        .map_err(err)?
        .take(limit + 1)
        .read_to_end(&mut out)
        .map_err(err)?;
    if out.len() as u64 > limit {
        return Err("input exceeds size limit".into());
    }
    Ok(out)
}
pub fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T> {
    serde_json::from_slice(&read(path, 4 * 1024 * 1024)?).map_err(err)
}
pub fn describe(bytes: &[u8]) -> Blob {
    Blob {
        sha256: hex::encode(Sha256::digest(bytes)),
        bytes: bytes.len() as u64,
    }
}
fn zs(r: z::SafeResult) -> Result<usize> {
    r.map_err(|n| z::get_error_name(n).to_string())
}
fn encode(target: &[u8], old: Option<&[u8]>) -> Result<Vec<u8>> {
    let mut c = z::CCtx::create();
    for p in [
        CParameter::CompressionLevel(5),
        CParameter::WindowLog(27),
        CParameter::EnableLongDistanceMatching(true),
    ] {
        zs(c.set_parameter(p))?;
    }
    if let Some(b) = old {
        zs(c.ref_prefix(b))?;
    }
    let mut data = Vec::with_capacity(z::compress_bound(target.len()));
    zs(c.compress2(&mut data, target))?;
    Ok(data)
}
fn decode(data: &[u8], old: Option<&[u8]>, expected: &Blob) -> Result<Vec<u8>> {
    let mut d = z::DCtx::create();
    if let Some(b) = old {
        zs(d.ref_prefix(b))?;
    }
    let mut output = Vec::with_capacity(expected.bytes as usize);
    zs(d.decompress(&mut output, data))?;
    if describe(&output) != *expected {
        return Err("output digest or size mismatch".into());
    }
    Ok(output)
}
pub fn write_new(path: &Path, data: &[u8]) -> Result<()> {
    let mut out = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(err)?;
    out.write_all(data)
        .and_then(|_| out.sync_all())
        .map_err(err)
}
fn store(dir: &Path, data: &[u8]) -> Result<Blob> {
    let blob = describe(data);
    fs::create_dir_all(dir).map_err(err)?;
    let p = dir.join(&blob.sha256);
    if p.exists() {
        verified_blob(dir, &blob)?;
    } else {
        write_new(&p, data)?;
    }
    Ok(blob)
}
fn verified_blob(dir: &Path, b: &Blob) -> Result<Vec<u8>> {
    let data = read(&dir.join(&b.sha256), b.bytes)?;
    if describe(&data) != *b {
        return Err("input digest mismatch".into());
    }
    Ok(data)
}
pub fn pack(file: &Path, dir: &Path, base: Option<&Path>) -> Result<Artifact> {
    let bytes = read(file, LIMIT)?;
    if bytes.is_empty() {
        return Err("empty file".into());
    }
    let mut f = Artifact {
        file: file
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or("missing filename")?
            .into(),
        content: describe(&bytes),
        full: store(dir, &encode(&bytes, None)?)?,
        deltas: vec![],
    };
    if let Some(path) = base {
        let old = read(path, LIMIT)?;
        let from_sha256 = describe(&old).sha256;
        if from_sha256 != f.content.sha256 && !old.is_empty() {
            let patch = encode(&bytes, Some(&old))?;
            if (patch.len() as u64) * 10 < f.full.bytes * 7 {
                decode(&patch, Some(&old), &f.content)?;
                f.deltas.push(Delta {
                    from_sha256,
                    patch: store(dir, &patch)?,
                });
            }
        }
    }
    f.validate()?;
    Ok(f)
}
/// Materialize a single staged file. Never replace or execute an installed binary.
pub fn restore(f: &Artifact, dir: &Path, base: Option<&Path>) -> Result<(Vec<u8>, &'static str)> {
    f.validate()?;
    if let Some(bytes) = base.and_then(|p| read(p, LIMIT).ok()) {
        let current = describe(&bytes);
        if current == f.content {
            return Ok((bytes, "reuse"));
        }
        if let Some(d) = f
            .deltas
            .iter()
            .find(|d| d.from_sha256 == current.sha256 && d.patch.bytes * 10 < f.full.bytes * 7)
        {
            if let Ok(restored) =
                verified_blob(dir, &d.patch).and_then(|p| decode(&p, Some(&bytes), &f.content))
            {
                return Ok((restored, "delta"));
            }
        }
    }
    let full = verified_blob(dir, &f.full)?;
    Ok((decode(&full, None, &f.content)?, "full"))
}
fn key_bytes<const N: usize>(bytes: &[u8]) -> Result<[u8; N]> {
    let mut buf = [0; N];
    hex::decode_to_slice(std::str::from_utf8(bytes).map_err(err)?.trim(), &mut buf).map_err(err)?;
    Ok(buf)
}
pub(crate) fn check(raw: &[u8], channel: &str, now: u64, min_sequence: u64) -> Result<Catalog> {
    let cat: Catalog = serde_json::from_slice(raw).map_err(err)?;
    cat.validate()?;
    if cat.channel != channel || cat.sequence < min_sequence || cat.expires <= now {
        return Err("wrong channel, expired or stale catalog".into());
    }
    Ok(cat)
}
pub fn sign(raw: &[u8], seed: &[u8], channel: &str, now: u64) -> Result<(String, String)> {
    check(raw, channel, now, 1)?;
    let k = SigningKey::from_bytes(&key_bytes(seed)?);
    Ok((
        hex::encode(k.verifying_key().to_bytes()),
        hex::encode(k.sign(raw).to_bytes()),
    ))
}
pub fn verify(
    raw: &[u8],
    key: &[u8],
    sig: &[u8],
    channel: &str,
    now: u64,
    min_sequence: u64,
) -> Result<Catalog> {
    let pk = VerifyingKey::from_bytes(&key_bytes(key)?).map_err(err)?;
    let signature = Signature::from_bytes(&key_bytes(sig)?);
    pk.verify_strict(raw, &signature).map_err(err)?;
    check(raw, channel, now, min_sequence)
}
