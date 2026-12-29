//! Evidence for the exact weights and Linux binaries used for a successful
//! generation. Keep this separate from resource estimates and launch policy.
use super::{planner, Model};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, fs::File, path::Path};

fn matches_file(path: &Path, expected: &str) -> bool {
    let Ok(mut file) = File::open(path) else {
        return false;
    };
    if !file.metadata().is_ok_and(|m| m.is_file()) {
        return false;
    }
    let mut hash = Sha256::new();
    std::io::copy(&mut file, &mut hash).is_ok() && format!("{:x}", hash.finalize()) == expected
}

// Called once per engine in the background advisor. FastQ4 also loads its
// model code from a shared library, so matching the launcher alone is unsafe.
pub(super) fn verified_build(kind: &str, path: &Path) -> bool {
    if !cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        return false;
    }
    match kind {
        "fastq4" => {
            matches_file(
                path,
                "99e194d4e071bf004e8aee56225f1ffd7f74fc6ead69da7d25e6610818062545",
            ) && matches_file(
                &path.with_file_name("libfastq4core.so"),
                "cd451ad5068f92934376657fca96b7fdde831a52e967728208c3988181845ebf",
            )
        }
        "fastmuse" => matches_file(
            path,
            "433d41d3bf8e65cbb5b65b8692d174ea3e972e7e3ad8b3a8a485e398696a0088",
        ),
        "fastnano" => matches_file(
            path,
            "e14c15a30cbe162aa3c31a26dd1cf8dd1af8d918a1f3325c1c9a1032b99fb7a0",
        ),
        _ => false,
    }
}

pub(super) fn snapshots() -> BTreeMap<String, String> {
    serde_json::from_str(include_str!("verified.json")).expect("invalid generation evidence")
}

pub(super) fn status(
    model: &Model,
    sms: &[u32],
    desc: Option<&Value>,
    build: bool,
    snapshots: &BTreeMap<String, String>,
) -> &'static str {
    if sms.is_empty() || sms.contains(&0) {
        return "experimental";
    }
    if (model.format() == Some("w8a8") && sms.iter().filter(|&&sm| sm == 75).count() < 2)
        || (model.kind() == "fastdsv41" && desc.is_none() && !sms.contains(&120))
        || desc
            .is_some_and(|d| d["sm"].is_u64() && !sms.iter().any(|&sm| planner::supports_sm(d, sm)))
    {
        return "incompatible";
    }
    if build
        && sms.iter().all(|&sm| sm == 120)
        && desc.is_some_and(|d| planner::supports_sm(d, 120) && model.check_format(d).is_ok())
        && !model.local()
        && !model.imported
        && snapshots
            .get(&model.id)
            .is_some_and(|fingerprint| model.weight_fingerprint() == *fingerprint)
    {
        "verified"
    } else {
        "experimental"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn generation_evidence_is_specific_to_the_checkpoint_build_and_gpu() {
        let models =
            Model::with_bundles(Model::parse_index(include_bytes!("models.json")).unwrap())
                .unwrap();
        let pins = snapshots();
        let find = |id: &str| models.iter().find(|m| m.id == id).unwrap();
        for (id, pin) in &pins {
            assert_eq!(&find(id).weight_fingerprint(), pin, "{id}");
        }
        let q = find("fastq4");
        let d = json!({"sm":120});
        let classify = |model: &Model, sm: &[u32], build| status(model, sm, Some(&d), build, &pins);
        assert_eq!(classify(q, &[120], true), "verified");
        assert_eq!(classify(q, &[120], false), "experimental");
        assert_eq!(classify(q, &[], true), "experimental");
        assert_eq!(classify(q, &[86], true), "incompatible");
        assert_eq!(classify(q, &[86, 120], true), "experimental");
        assert_eq!(status(q, &[86], None, false, &pins), "experimental");
        let ds = models.iter().find(|m| m.kind() == "fastdsv41").unwrap();
        assert_eq!(status(ds, &[70, 89], None, false, &pins), "incompatible");
        assert_eq!(status(ds, &[120], None, false, &pins), "experimental");
        let mut changed = q.clone();
        changed.revision.clear();
        assert_eq!(classify(&changed, &[120], true), "experimental");
        let w = find("muse-30b-w8a8");
        assert_eq!(status(w, &[75], None, false, &pins), "incompatible");
        assert_eq!(status(w, &[75, 75], None, false, &pins), "experimental");
    }
}
