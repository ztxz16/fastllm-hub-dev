//! Versioned Linux archives. The catalog pins the archive and both executable files.
use super::*;
use sha2::{Digest, Sha256};

pub(super) fn check(file: &Path, expected: &str) -> Result<()> {
    let mut input = fs::File::open(file).map_err(err)?;
    let mut hash = Sha256::new();
    std::io::copy(&mut input, &mut hash).map_err(err)?;
    if format!("{:x}", hash.finalize()) != expected {
        return Err("FastAgent 文件校验失败".into());
    }
    Ok(())
}

pub(super) fn verify(adapter: &Adapter, dir: &Path, version: &str) -> Result<()> {
    adapter.digest(version)?;
    let pins = adapter.files.get(version).ok_or("缺少版本清单")?;
    for (name, hash) in ["bin/studio", "bin/studio-box.sh"].into_iter().zip(pins) {
        check(&dir.join(name), hash)?;
    }
    Ok(())
}

pub(super) fn bundle(
    root: &Path,
    version: &str,
    pin: &str,
    file: &Path,
    stop: &AtomicBool,
) -> Result<()> {
    let cache = root
        .join("cache")
        .join(format!("fastagent-{version}-linux-x86_64.tar.gz"));
    if cache.is_file() && !cache.is_symlink() {
        fs::copy(cache, file).map_err(err)?;
    } else {
        #[cfg(feature = "release-tools")]
        crate::release::write_new(
            file,
            &crate::studio::updates::agent_archive(version, pin, stop)?,
        )?;
        #[cfg(not(feature = "release-tools"))]
        return Err("请将对应版本的 FastAgent 安装包放入 Agent 的 cache 目录".into());
    }
    if stop.load(Ordering::Relaxed) {
        return Err("已停止".into());
    }
    check(file, pin)?;
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(file, fs::Permissions::from_mode(0o644)).map_err(err)?;
    }
    Ok(())
}

pub(super) fn install(job: &Job, stage: &Path) -> Result<()> {
    let base = format!("fastagent-{}-linux-x86_64", job.version);
    let file = stage.join("bundle.tgz");
    bundle(
        &job.root,
        &job.version,
        job.adapter.digest(&job.version)?,
        &file,
        &job.stop,
    )?;
    let mut unpack = command(&job.root, INSTALLER, stage)?;
    unpack
        .current_dir(stage)
        .args([
            "/usr/bin/tar",
            "--no-same-owner",
            "--strip-components=1",
            "-xzf",
            "bundle.tgz",
        ])
        .arg(format!("{base}/bin/studio"))
        .arg(format!("{base}/bin/studio-box.sh"));
    job.execute(unpack, None, 60)
        .map_err(|_| "无法解压 FastAgent 安装包")?;
    fs::remove_file(file).map_err(err)?;
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::PermissionsExt;
        for name in ["bin", "bin/studio", "bin/studio-box.sh"] {
            fs::set_permissions(stage.join(name), fs::Permissions::from_mode(0o755))
                .map_err(err)?;
        }
    }
    Ok(())
}
