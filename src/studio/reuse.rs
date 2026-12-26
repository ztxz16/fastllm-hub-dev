//! The installed model directories are the content store. No extra link
//! keeps data alive when the last model is removed.
use super::*;
use crate::studio::storage::same_volume;
use std::io::Write;

#[cfg(unix)]
pub(super) fn identity(path: &Path) -> Option<((u64, u64), u64)> {
    use std::os::unix::fs::MetadataExt;
    let m = path.metadata().ok()?;
    Some(((m.dev(), m.ino()), m.nlink()))
}
#[cfg(windows)]
pub(super) fn identity(path: &Path) -> Option<((u64, u64), u64)> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION,
    };
    let file = File::open(path).ok()?;
    let mut data = std::mem::MaybeUninit::<BY_HANDLE_FILE_INFORMATION>::uninit();
    // The file handle stays open and the structure is read only on success.
    let m = unsafe {
        if GetFileInformationByHandle(file.as_raw_handle(), data.as_mut_ptr()) == 0 {
            return None;
        }
        data.assume_init()
    };
    let id = ((m.nFileIndexHigh as u64) << 32) | m.nFileIndexLow as u64;
    Some(((m.dwVolumeSerialNumber as u64, id), m.nNumberOfLinks as u64))
}

// Never let a resumed curl write through a truncated link into another model.
pub(super) fn detach_partial(path: &Path) -> Result<()> {
    if path.try_exists().map_err(err)? && identity(path).is_none_or(|(_, n)| n != 1) {
        fs::remove_file(path).map_err(err)?;
    }
    Ok(())
}

// A killed process can leave a link or an incomplete local copy. Only
// unlink our private staging files, under the exclusive target model lock.
pub(super) fn clear_scratch(dir: &Path) -> Result<()> {
    for entry in fs::read_dir(dir).map_err(err)? {
        let entry = entry.map_err(err)?;
        if entry
            .file_name()
            .to_str()
            .and_then(|s| s.strip_prefix(".reuse-"))
            .is_some_and(|s| {
                uuid::Uuid::parse_str(s)
                    .is_ok_and(|v| v.get_version_num() == 4 && v.to_string() == s)
            })
            && entry.file_type().map_err(err)?.is_file()
        {
            fs::remove_file(entry.path()).map_err(err)?;
        }
    }
    Ok(())
}

struct Source {
    model: String,
    path: PathBuf,
}
#[derive(Default)]
pub(in crate::studio) struct Reuse {
    sources: BTreeMap<String, Vec<Source>>,
    duplicate: BTreeSet<String>,
    target: String,
}
impl Reuse {
    pub(in crate::studio) fn index(dir: &Path, models: &[Model]) -> Self {
        let mut index = Self::default();
        let mut seen = BTreeSet::new();
        for m in models.iter().filter(|m| !m.local()) {
            for p in &m.files {
                if !p.sha256.is_empty() && !seen.insert(&p.sha256) {
                    index.duplicate.insert(p.sha256.clone());
                }
            }
        }
        for m in models.iter().filter(|m| !m.local()) {
            if !m.files.iter().any(|p| index.duplicate(p)) {
                continue;
            }
            let base = m.path(dir);
            if !m.managed(dir) || !m.installed(&base) {
                continue;
            }
            for p in &m.files {
                if index.duplicate(p) {
                    index
                        .sources
                        .entry(p.sha256.clone())
                        .or_default()
                        .push(Source {
                            model: m.id.clone(),
                            path: base.join(&p.name),
                        });
                }
            }
        }
        index
    }
    pub(super) fn duplicate(&self, p: &Part) -> bool {
        self.duplicate.contains(&p.sha256)
    }
    pub(in crate::studio) fn for_target(mut self, id: &str) -> Self {
        self.target = id.to_owned();
        self
    }
    fn candidates<'a>(&'a self, id: &'a str, part: &'a Part) -> impl Iterator<Item = &'a Path> {
        self.sources
            .get(&part.sha256)
            .into_iter()
            .flatten()
            .filter(move |s| s.model != id)
            .map(|s| s.path.as_path())
            .filter(move |path| {
                path.symlink_metadata()
                    .is_ok_and(|m| m.is_file() && m.len() == part.size)
                    && path
                        .parent()
                        .is_some_and(|d| !d.is_symlink() && !d.join(".invalid").exists())
            })
    }
    pub(in crate::studio) fn estimate(
        &self,
        dir: &Path,
        m: &Model,
        root: &Path,
    ) -> (u64, u64, usize) {
        let mut total = 0;
        let mut linked = 0;
        let mut count = 0;
        let stage = m.staged(dir);
        for p in &m.files {
            if !self.duplicate(p) {
                continue;
            }
            let left = p.size.saturating_sub(bytes(&stage.join(&p.name)));
            if left == 0 {
                continue;
            }
            let mut available = false;
            for src in self.candidates(&m.id, p) {
                available = true;
                if same_volume(src, root) {
                    linked += left;
                    break;
                }
            }
            if available {
                total += left;
                count += 1;
            }
        }
        (total, linked, count)
    }
    pub(in crate::studio) fn needed(&self, dir: &Path, m: &Model) -> u64 {
        m.pending(dir)
            .saturating_sub(self.estimate(dir, m, m.base(dir)).1)
    }
    pub(super) fn restore(
        &self,
        p: &Part,
        temp: &Path,
        cancel: &AtomicBool,
        progress: &Progress,
    ) -> Result<bool> {
        if !self.duplicate(p) || temp.is_symlink() || bytes(temp) >= p.size {
            return Ok(false);
        }
        let stage = temp.parent().unwrap();
        let mut candidates: Vec<_> = self.candidates(&self.target, p).collect();
        candidates.sort_by_cached_key(|path| !same_volume(path, stage));
        for src in candidates {
            if cancel.load(Ordering::Relaxed) {
                return Err("已暂停".into());
            }
            let prior = bytes(temp);
            let path = stage.join(format!(".reuse-{}", uuid::Uuid::new_v4()));
            let linked = fs::hard_link(src, &path).is_ok();
            if !linked {
                if free_space(stage).is_some_and(|n| n < p.size) {
                    continue;
                }
                let Ok(mut input) = File::open(src) else {
                    continue;
                };
                let mut output = File::create_new(&path).map_err(err)?;
                *progress.current.lock().unwrap() = p.name.clone();
                let mut buf = vec![0; 1024 * 1024];
                let copied = (|| -> std::io::Result<bool> {
                    let mut left = p.size;
                    while left > 0 && !cancel.load(Ordering::Relaxed) {
                        let max = left.min(buf.len() as u64) as usize;
                        let n = input.read(&mut buf[..max])?;
                        if n == 0 {
                            break;
                        }
                        output.write_all(&buf[..n])?;
                        left -= n as u64;
                    }
                    Ok(left == 0)
                })();
                drop(output);
                if !matches!(copied, Ok(true)) {
                    fs::remove_file(&path).map_err(err)?;
                    if cancel.load(Ordering::Relaxed) {
                        return Err("已暂停".into());
                    }
                    continue;
                }
            }
            let valid = if path.is_symlink() {
                Ok(false)
            } else {
                p.check(&path, cancel, progress)
            };
            if matches!(valid, Ok(true)) {
                if let Err(e) = fs::rename(&path, temp) {
                    let _ = fs::remove_file(path);
                    return Err(err(e));
                }
                progress
                    .reused
                    .fetch_add(p.size.saturating_sub(prior), Ordering::Relaxed);
                return Ok(true);
            }
            fs::remove_file(path).map_err(err)?;
            if cancel.load(Ordering::Relaxed) {
                return Err("已暂停".into());
            }
        }
        Ok(false)
    }
}
