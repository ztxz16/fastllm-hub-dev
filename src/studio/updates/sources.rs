//! One set of origins per check/install. A private GitHub release is resolved
//! once so its signature and objects use the same release asset IDs.
use super::{err, hidden, models, read, Config, Result, GITHUB_RELEASES, LIMIT, MODELSCOPE_MIRROR};
use serde::Deserialize;
use std::{
    cell::OnceCell,
    collections::BTreeMap,
    fs,
    io::Write,
    path::Path,
    process::{Command, Stdio},
};

type Assets = BTreeMap<String, u64>;
pub(super) enum Origin<'a> {
    Offline(&'a Path),
    GitHub(&'a str, &'a str, OnceCell<Result<Assets>>),
    ModelScope(&'a str, &'a str),
}

impl Config {
    pub(super) fn origins(&self) -> Vec<Origin<'_>> {
        if let Some(local) = &self.offline {
            return vec![Origin::Offline(local)];
        }
        let mut origins = vec![Origin::GitHub(&self.github, &self.channel, OnceCell::new())];
        if let Some(repo) = &self.modelscope {
            origins.push(Origin::ModelScope(repo, &self.channel));
        }
        origins
    }
}

fn token(path: &Path) -> Result<Option<String>> {
    if !path.try_exists().map_err(err)? {
        return Ok(None);
    }
    if path.is_symlink() || !path.is_file() {
        return Err("无效的发布源凭据文件".into());
    }
    let raw = String::from_utf8(read(path, 4096)?).map_err(|_| "发布源凭据格式错误")?;
    let t = raw.trim();
    if t.is_empty()
        || !t
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"-._~+/=".contains(&c))
    {
        return Err("发布源凭据格式错误".into());
    }
    Ok(Some(t.into()))
}

#[derive(Deserialize)]
struct Release {
    assets: Vec<Asset>,
}
#[derive(Deserialize)]
struct Asset {
    name: String,
    id: u64,
}

impl Origin<'_> {
    pub(super) fn label(&self) -> &'static str {
        match self {
            Self::Offline(_) => "离线目录",
            Self::GitHub(..) => "GitHub",
            Self::ModelScope(..) => "ModelScope",
        }
    }
    pub(super) fn get(&self, dir: &Path, name: &str, max: u64) -> Result<Vec<u8>> {
        self.fetch(dir, name, max, |url, headers, limit| {
            download(dir, url, headers, limit, None)
        })
    }
    pub(super) fn get_archive(
        &self,
        dir: &Path,
        name: &str,
        max: u64,
        stop: &std::sync::atomic::AtomicBool,
    ) -> Result<Vec<u8>> {
        self.fetch(dir, name, max, |url, headers, limit| {
            if stop.load(std::sync::atomic::Ordering::Relaxed) {
                return Err("已停止".into());
            }
            download(dir, url, headers, limit, Some(stop))
        })
    }
    fn fetch(
        &self,
        dir: &Path,
        name: &str,
        max: u64,
        mut request: impl FnMut(&str, &str, u64) -> Result<Vec<u8>>,
    ) -> Result<Vec<u8>> {
        match self {
            Self::Offline(local) => {
                let p = local.join(name);
                read(
                    &if p.exists() {
                        p
                    } else {
                        local.join("objects").join(name)
                    },
                    max,
                )
            }
            Self::GitHub(repo, channel, assets) => {
                let stable = *channel == "stable";
                let key = if *repo == GITHUB_RELEASES {
                    token(&dir.join("github.token"))?
                } else {
                    None
                };
                let Some(t) = key else {
                    let tag = if stable {
                        "latest/download"
                    } else {
                        "download/hub-preview"
                    };
                    return request(
                        &format!("https://github.com/{repo}/releases/{tag}/{name}"),
                        "",
                        max,
                    );
                };
                let api = format!("https://api.github.com/repos/{repo}/releases");
                let auth = format!("Authorization: Bearer {t}\n");
                let index = assets
                    .get_or_init(|| {
                        let tag = if stable { "latest" } else { "tags/hub-preview" };
                        let raw = request(&format!("{api}/{tag}"), &auth, LIMIT)?;
                        let release: Release =
                            serde_json::from_slice(&raw).map_err(|_| "无效的发行信息")?;
                        Ok(release.assets.into_iter().map(|a| (a.name, a.id)).collect())
                    })
                    .as_ref()
                    .map_err(Clone::clone)?;
                let id = index
                    .get(name)
                    .ok_or_else(|| format!("发行附件缺失 · {name}"))?;
                request(
                    &format!("{api}/assets/{id}"),
                    &format!("{auth}Accept: application/octet-stream\n"),
                    max,
                )
            }
            Self::ModelScope(repo, channel) => {
                let key = if *repo == MODELSCOPE_MIRROR {
                    token(&dir.join("modelscope.token"))?
                } else {
                    None
                };
                let headers = key.map_or_else(String::new, |t| {
                    format!("Authorization: Bearer {t}\nCookie: m_session_id={t}\n")
                });
                request(&format!("https://www.modelscope.cn/api/v1/models/{repo}/repo?Revision=master&FilePath={channel}%2F{name}"), &headers, max)
            }
        }
    }
}

fn download(
    dir: &Path,
    url: &str,
    headers: &str,
    max: u64,
    stop: Option<&std::sync::atomic::AtomicBool>,
) -> Result<Vec<u8>> {
    let file = dir.join(format!(".fetch-{}", uuid::Uuid::new_v4()));
    let mut cmd = Command::new(models::curl()?);
    hidden(&mut cmd);
    // curl reads credentials from stdin. Never enable --location-trusted:
    // Authorization and Cookie must stay on the original host on CDN redirects.
    cmd.args([
        "-q",
        "-fsSL",
        "--proto",
        "=https",
        "--proto-redir",
        "=https",
        "--max-redirs",
        "6",
        "--retry",
        "2",
        "--connect-timeout",
        "10",
        "--max-time",
        if max > LIMIT { "900" } else { "45" },
        "--max-filesize",
        &max.to_string(),
        "--output",
    ])
    .arg(&file)
    .stdin(Stdio::null())
    .stdout(Stdio::null())
    .stderr(Stdio::null());
    if !headers.is_empty() {
        cmd.args(["--header", "@-"]).stdin(Stdio::piped());
    }
    let mut child = cmd.arg(url).spawn().map_err(err)?;
    let sent = child
        .stdin
        .take()
        .map(|mut pipe| pipe.write_all(headers.as_bytes()))
        .transpose();
    if let Some(stop) = stop {
        while let Ok(None) = child.try_wait() {
            if stop.load(std::sync::atomic::Ordering::Relaxed) {
                let _ = child.kill();
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    }
    let status = child.wait();
    let result = if sent.is_ok() && status.is_ok_and(|s| s.success()) {
        read(&file, max)
    } else {
        Err("下载失败，请检查频道是否已发布、访问权限和网络".into())
    };
    let _ = fs::remove_file(file);
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{control::timestamp, release};
    use serde_json::{json, Value};

    #[test]
    fn private_release_uses_one_index_and_falls_back_on_bad_signature() {
        let dir = std::env::temp_dir().join(format!("hub-sources-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("github.token"), "github-test\n").unwrap();
        fs::write(dir.join("modelscope.token"), "mirror-test").unwrap();
        let mut cat: Value =
            serde_json::from_str(include_str!("../../../examples/catalog.json")).unwrap();
        let now = timestamp();
        cat["channel"] = json!("preview");
        cat["expires"] = json!(now + 3600);
        let bytes = serde_json::to_vec(&cat).unwrap();
        let (public_key, sig) =
            release::sign(&bytes, "42".repeat(32).as_bytes(), "preview", now).unwrap();
        let c = Config {
            github: GITHUB_RELEASES.into(),
            modelscope: Some(MODELSCOPE_MIRROR.into()),
            channel: "preview".into(),
            public_key,
            offline: None,
        };
        let mut requests = Vec::new();
        let mut state = Default::default();
        let (_, source) = c
            .refresh_with(&dir, &mut state, |origin, name, max| {
                origin.fetch(&dir, name, max, |url, headers, _| {
                    requests.push(url.to_string());
                    if url.starts_with("https://api.github.com/repos/ztxz16/fastllm-hub/releases/")
                    {
                        assert!(
                            headers.contains("Bearer github-test\n")
                                && !headers.contains("mirror-test")
                        );
                        if url.ends_with("/tags/hub-preview") {
                            return Ok(serde_json::to_vec(&json!({"assets":[
                                {"name":"catalog.json","id":5}, {"name":"catalog.sig","id":7}
                            ]}))
                            .unwrap());
                        }
                        assert!(headers.contains("Accept: application/octet-stream"));
                        if url.ends_with("/assets/5") {
                            return Ok(bytes.clone());
                        }
                        assert!(url.ends_with("/assets/7"));
                        return Ok(b"invalid".to_vec());
                    }
                    assert!(url.ends_with(&format!("Revision=master&FilePath=preview%2F{name}")));
                    assert!(
                        headers.contains("Bearer mirror-test\n")
                            && !headers.contains("github-test")
                    );
                    Ok(if name == "catalog.sig" {
                        sig.as_bytes().to_vec()
                    } else {
                        bytes.clone()
                    })
                })
            })
            .unwrap();
        assert_eq!(source, "ModelScope");
        assert_eq!(requests.len(), 5);
        assert_eq!(c.cached(&dir, &state).unwrap().sequence, 1);
        let custom = Origin::GitHub("other/release", "stable", OnceCell::new());
        custom
            .fetch(&dir, "catalog.json", LIMIT, |url, headers, _| {
                assert!(headers.is_empty());
                assert_eq!(
                    url,
                    "https://github.com/other/release/releases/latest/download/catalog.json"
                );
                Ok(vec![])
            })
            .unwrap();
        fs::write(dir.join("github.token"), "test\nX-Injected: header").unwrap();
        assert!(token(&dir.join("github.token")).is_err());
        fs::remove_dir_all(&dir).unwrap();
    }
}
