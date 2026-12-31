//! Wire format of a catalog. Release, device and installed state are deliberately separate.
use semver::Version;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub type Result<T> = std::result::Result<T, String>;
pub const LIMIT: u64 = 1024 * 1024 * 1024;
pub const LINUX_BUNDLE: &str = "fastllm-hub-linux-x86_64.tar.xz";
const MAX_SAFE_INTEGER: u64 = 9_007_199_254_740_991;

macro_rules! wire {
    ($t:ident { $($field:ident : $kind:ty),* $(,)? }) => {
        #[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
        #[serde(deny_unknown_fields)]
        pub struct $t { $(pub $field: $kind),* }
    }
}

wire!(Blob {
    sha256: String,
    bytes: u64
});
wire!(Delta {
    from_sha256: String,
    patch: Blob
});
wire!(Artifact { file: String, content: Blob, full: Blob, deltas: Vec<Delta> });
wire!(Target {
    os: String,
    arch: String,
    backend: String,
    sm: u16,
    driver: u32,
    cpu: String
});
wire!(Protocol { min: u32, max: u32 });
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Engine,
    Runtime,
    Application,
    Models,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Package {
    pub id: String,
    pub kind: Kind,
    pub version: Version,
    pub source: String,
    pub target: Target,
    pub protocol: Protocol,
    pub requires: Vec<String>,
    pub files: Vec<Artifact>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub system_libraries: Vec<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Catalog {
    pub schema: u32,
    pub channel: String,
    pub sequence: u64,
    pub expires: u64,
    pub packages: Vec<Package>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub downloads: BTreeMap<String, Blob>,
}
wire!(Device { target:Target, protocol:u32, installed:BTreeMap<String,String> });
wire!(Transfer { component:String, version:Version, file:String, mode:String, download:Option<Blob>, output:Blob });
wire!(Plan { transfers:Vec<Transfer>, bytes:u64, full_bytes:u64 });

fn ensure(ok: bool, reason: &str) -> Result<()> {
    if ok {
        Ok(())
    } else {
        Err(reason.into())
    }
}
pub fn token(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 96
        && s.as_bytes()[0].is_ascii_alphanumeric()
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._-".contains(&b))
        && !s.ends_with('.')
        && !s.contains("..")
}
pub(crate) fn digest(s: &str, n: usize) -> bool {
    s.len() == n
        && s.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}
impl Blob {
    fn validate(&self) -> Result<()> {
        self.validate_size(LIMIT + LIMIT / 16)
    }
    fn validate_size(&self, max: u64) -> Result<()> {
        ensure(
            digest(&self.sha256, 64) && (1..=max).contains(&self.bytes),
            "invalid digest or size",
        )
    }
}
impl Artifact {
    pub fn validate(&self) -> Result<()> {
        let stem = self
            .file
            .split('.')
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase();
        let reserved = matches!(stem.as_str(), "con" | "prn" | "aux" | "nul")
            || (stem.len() == 4
                && (stem.starts_with("com") || stem.starts_with("lpt"))
                && stem.as_bytes()[3].is_ascii_digit());
        ensure(
            !reserved
                && self.file.len() <= 160
                && self
                    .file
                    .as_bytes()
                    .first()
                    .is_some_and(u8::is_ascii_alphanumeric)
                && self
                    .file
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
                && !self.file.ends_with('.')
                && !self.file.contains(".."),
            "unsafe filename",
        )?;
        self.content.validate()?;
        ensure(self.content.bytes <= LIMIT, "file exceeds v1 limit")?;
        self.full.validate()?;
        let mut bases = BTreeSet::new();
        for d in &self.deltas {
            ensure(
                digest(&d.from_sha256, 64)
                    && d.from_sha256 != self.content.sha256
                    && bases.insert(&d.from_sha256),
                "invalid or duplicate delta base",
            )?;
            d.patch.validate()?;
        }
        Ok(())
    }
}

impl Target {
    fn validate(&self, kind: Kind) -> Result<()> {
        ensure(
            matches!(self.os.as_str(), "windows" | "linux" | "macos")
                && matches!(self.arch.as_str(), "x86_64" | "aarch64")
                && token(&self.cpu),
            "invalid OS or CPU",
        )?;
        match self.backend.as_str() {
            "cuda" => ensure(
                (self.sm >= 50 || (kind == Kind::Runtime && self.sm == 0)) && self.driver > 0,
                "CUDA needs explicit SM and driver floor",
            ),
            "cpu" | "metal" => ensure(
                self.sm == 0 && self.driver == 0,
                "non-CUDA target cannot require SM or CUDA driver",
            ),
            _ => Err("unknown backend".into()),
        }
    }
    pub fn fits(&self, host: &Self) -> bool {
        self.os == host.os
            && self.arch == host.arch
            && self.backend == host.backend
            && (self.cpu == "baseline" || self.cpu == host.cpu)
            && (self.sm == 0 || self.sm == host.sm)
            && host.driver >= self.driver
    }
}

impl Catalog {
    /// Merge independently built package descriptions into a new, unsigned snapshot.
    /// Runtime IDs are immutable so a single engine release cannot retarget its peers.
    pub fn compose(
        base: Option<Self>,
        channel: &str,
        expires: u64,
        changed: Vec<Package>,
    ) -> Result<Self> {
        let mut feed = base.unwrap_or_else(|| Self {
            schema: 1,
            channel: channel.into(),
            sequence: 0,
            expires,
            downloads: BTreeMap::new(),
            packages: vec![],
        });
        ensure(feed.channel == channel, "cannot mix channels")?;
        ensure(
            !changed.is_empty() || feed.sequence > 0,
            "missing package description",
        )?;
        let mut seen = BTreeSet::new();
        for item in changed {
            ensure(seen.insert(item.id.clone()), "duplicate input package")?;
            if let Some(old) = feed.packages.iter_mut().find(|p| p.id == item.id) {
                if *old == item {
                    continue;
                }
                ensure(
                    old.kind != Kind::Runtime && item.kind == old.kind,
                    "runtime changes require a new id",
                )?;
                ensure(
                    old.target.os == item.target.os
                        && old.target.arch == item.target.arch
                        && old.target.backend == item.target.backend
                        && old.target.sm == item.target.sm
                        && old.target.cpu == item.target.cpu,
                    "different target requires a new id",
                )?;
                ensure(
                    item.version > old.version,
                    "component version must increase",
                )?;
                *old = item;
            } else {
                feed.packages.push(item);
            }
        }
        feed.expires = expires;
        feed.sequence = feed.sequence.checked_add(1).ok_or("invalid sequence")?;
        feed.validate()?;
        Ok(feed)
    }

    pub fn validate(&self) -> Result<()> {
        ensure(
            self.schema == 1
                && matches!(self.channel.as_str(), "fixture" | "preview" | "stable")
                && (1..=MAX_SAFE_INTEGER).contains(&self.sequence)
                && (1..=MAX_SAFE_INTEGER).contains(&self.expires)
                && !self.packages.is_empty(),
            "unsupported or empty catalog",
        )?;
        for (name, blob) in &self.downloads {
            ensure(
                token(name)
                    && (name == LINUX_BUNDLE
                        || name.ends_with(".zip")
                        || name.ends_with(".tar.gz")),
                "invalid archive name",
            )?;
            // Standalone distributions aggregate many components. Keep the v1 object limits intact.
            if matches!(
                name.as_str(),
                LINUX_BUNDLE | "fastllm-hub-linux-x86_64.tar.gz" | "fastllm-hub-windows-x64.zip"
            ) || name
                .strip_prefix("fastllm-hub-linux-x86_64-sm")
                .and_then(|s| s.strip_suffix(".tar.gz"))
                .is_some_and(|sm| {
                    !sm.starts_with('0')
                        && sm.bytes().all(|b| b.is_ascii_digit())
                        && matches!(sm.parse::<u16>(), Ok(70..=999))
                })
            {
                blob.validate_size(2 * LIMIT - 1)?;
            } else {
                blob.validate()?;
            }
        }
        let mut keys = BTreeSet::new();
        let mut blobs = BTreeMap::new();
        for p in &self.packages {
            ensure(
                token(&p.id)
                    && digest(&p.source, 40)
                    && p.version.build.is_empty()
                    && (self.channel != "stable" || p.version.pre.is_empty()),
                "invalid package identity",
            )?;
            ensure(
                p.protocol.min > 0 && p.protocol.min <= p.protocol.max,
                "invalid protocol range",
            )?;
            p.target.validate(p.kind)?;
            ensure(
                p.system_libraries.iter().all(|s| {
                    s.len() <= 128
                        && !s.is_empty()
                        && s.bytes()
                            .all(|c| c.is_ascii_alphanumeric() || b"._+-".contains(&c))
                }),
                "invalid system library",
            )?;
            ensure(keys.insert(&p.id), "duplicate package id")?;
            ensure(!p.files.is_empty(), "empty package")?;
            let mut names = BTreeSet::new();
            for f in &p.files {
                f.validate()?;
                ensure(
                    names.insert(f.file.to_ascii_lowercase()),
                    "duplicate filename",
                )?;
                for blob in [&f.content, &f.full]
                    .into_iter()
                    .chain(f.deltas.iter().map(|d| &d.patch))
                {
                    if let Some(old) = blobs.insert(&blob.sha256, blob.bytes) {
                        ensure(old == blob.bytes, "inconsistent size for same digest")?;
                    }
                }
            }
        }
        for p in &self.packages {
            ensure(
                p.kind == Kind::Engine || p.requires.is_empty(),
                "runtime cannot depend on another component",
            )?;
            let mut seen = BTreeSet::new();
            for id in &p.requires {
                let dep = self.package(id)?;
                ensure(
                    dep.kind == Kind::Runtime
                        && seen.insert(id)
                        && dep.target.fits(&p.target)
                        && dep.protocol.min <= p.protocol.min
                        && dep.protocol.max >= p.protocol.max,
                    "incompatible or duplicate runtime dependency",
                )?;
            }
        }
        Ok(())
    }
    pub fn package(&self, id: &str) -> Result<&Package> {
        self.packages
            .iter()
            .find(|p| p.id == id)
            .ok_or_else(|| format!("unknown package {id}"))
    }
    pub fn plan(&self, device: &Device, selected: &[String]) -> Result<Plan> {
        self.validate()?;
        device.target.validate(Kind::Engine)?;
        ensure(
            device.protocol == crate::PROTOCOL,
            "unsupported client protocol",
        )?;
        ensure(!selected.is_empty(), "choose an engine")?;
        ensure(
            device.installed.values().all(|s| digest(s, 64)),
            "invalid local digest",
        )?;
        let mut ids = BTreeSet::new();
        let mut queue = vec![];
        for id in selected {
            let engine = self.package(id)?;
            ensure(
                engine.kind != Kind::Runtime,
                "runtime must be installed with its consumer",
            )?;
            for name in engine.requires.iter().chain(std::iter::once(id)) {
                if ids.insert(name) {
                    queue.push(self.package(name)?)
                }
            }
        }
        let mut result = Plan {
            transfers: vec![],
            bytes: 0,
            full_bytes: 0,
        };
        let mut contents = BTreeSet::new();
        for p in queue {
            ensure(
                p.target.fits(&device.target)
                    && (p.protocol.min..=p.protocol.max).contains(&device.protocol),
                &format!("incompatible target or protocol: {}", p.id),
            )?;
            for f in &p.files {
                let old = device.installed.get(&format!("{}/{}", p.id, f.file));
                let patch = f
                    .deltas
                    .iter()
                    .find(|d| Some(&d.from_sha256) == old && d.patch.bytes * 10 < f.full.bytes * 7);
                let (mode, download) = if !contents.insert(&f.content.sha256) {
                    ("shared", None)
                } else {
                    result.full_bytes += f.full.bytes;
                    if device
                        .installed
                        .values()
                        .any(|value| value == &f.content.sha256)
                    {
                        ("reuse", None)
                    } else if let Some(d) = patch {
                        ("delta", Some(d.patch.clone()))
                    } else {
                        ("full", Some(f.full.clone()))
                    }
                };
                result.bytes += download.as_ref().map_or(0, |b| b.bytes);
                result.transfers.push(Transfer {
                    component: p.id.clone(),
                    version: p.version.clone(),
                    file: f.file.clone(),
                    mode: mode.into(),
                    download,
                    output: f.content.clone(),
                });
            }
        }
        Ok(result)
    }
}
