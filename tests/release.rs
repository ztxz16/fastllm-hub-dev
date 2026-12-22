#![cfg(feature = "release-tools")]
use serde_json::{json, Value};
use std::{fs, path::PathBuf, process::Command};

struct Sandbox(PathBuf);
impl Sandbox {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("fastllm-hub-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }
    fn run(&self, args: &[&str], ok: bool) -> String {
        let r = Command::new(env!("CARGO_BIN_EXE_fastllm-hub"))
            .current_dir(&self.0)
            .args(args)
            .output()
            .unwrap();
        assert_eq!(
            r.status.success(),
            ok,
            "{args:?}: {}",
            String::from_utf8_lossy(&r.stderr)
        );
        String::from_utf8(r.stdout).unwrap()
    }
}
impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
#[test]
fn offline_cli_roundtrip_and_fallback() {
    let s = Sandbox::new();
    let path = |p: &str| s.0.join(p);
    fs::create_dir(path("base")).unwrap();
    let mut x = 1221u32;
    let mut bytes: Vec<_> = (0..524288)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            x as u8
        })
        .collect();
    fs::write(path("base/demo.bin"), &bytes).unwrap();
    bytes[111..145].fill(0);
    fs::write(path("demo.bin"), &bytes).unwrap();
    let packed: Value =
        serde_json::from_str(&s.run(&["pack", "demo.bin", "objects", "base/demo.bin"], true))
            .unwrap();
    let object = |b: &Value| path("objects").join(b["sha256"].as_str().unwrap());
    let patch = object(&packed["deltas"][0]["patch"]);
    let full = object(&packed["full"]);
    assert!(fs::metadata(&patch).unwrap().len() < fs::metadata(&full).unwrap().len() / 2);
    let mut c: Value = serde_json::from_str(include_str!("../examples/catalog.json")).unwrap();
    let mut p = c["packages"][2].take();
    p["id"] = json!("demo");
    p["requires"] = json!([]);
    p["files"] = json!([packed]);
    fs::write(path("demo.json"), serde_json::to_vec(&p).unwrap()).unwrap();
    let expiry = (fastllm_hub::control::timestamp() + 3600).to_string();
    s.run(
        &["compose", "-", "preview", &expiry, "feed.json", "demo.json"],
        true,
    );
    // Public test vector only, never a distribution key.
    fs::write(path("test.seed"), "42".repeat(32)).unwrap();
    let pk = s.run(
        &["sign", "feed.json", "preview", "test.seed", "feed.sig"],
        true,
    );
    fs::write(path("test.pub"), pk).unwrap();
    let verify = [
        "verify",
        "feed.json",
        "preview",
        "test.pub",
        "feed.sig",
        "1",
    ];
    s.run(&verify, true);
    let stage = |dest: &str, from: &str, ok| {
        s.run(
            &[
                "stage",
                "feed.json",
                "preview",
                "test.pub",
                "feed.sig",
                "1",
                "demo",
                "objects",
                dest,
                from,
            ],
            ok,
        )
    };
    assert!(stage("new", "base", true).contains(" delta "));
    assert_eq!(fs::read(path("new/demo.bin")).unwrap(), bytes);
    stage("new", "base", false);
    fs::write(patch, b"corrupt").unwrap();
    assert!(stage("fallback", "base", true).contains(" full "));
    assert_eq!(fs::read(path("fallback/demo.bin")).unwrap(), bytes);
    fs::write(full, b"corrupt").unwrap();
    assert!(stage("cached", "new", true).contains(" reuse "));
    stage("bad", "base", false);
    assert!(!path("bad").exists());
    assert!(!fs::read_dir(&s.0).unwrap().any(|e| e
        .unwrap()
        .file_name()
        .to_string_lossy()
        .starts_with(".staging-")));
    let mut data = fs::read(path("feed.json")).unwrap();
    data.push(b' ');
    fs::write(path("feed.json"), data).unwrap();
    s.run(&verify, false);
    stage("untrusted", "new", false);
    assert!(!path("untrusted").exists());
}
