#[cfg(feature = "release-tools")]
use fastllm_hub::release;
use fastllm_hub::{
    catalog::{Catalog, Device},
    control::{Request, Service},
};
use serde_json::{json, Value};

fn catalog() -> Catalog {
    serde_json::from_str(include_str!("../examples/catalog.json")).unwrap()
}
fn device() -> Device {
    serde_json::from_str(include_str!("../examples/device.json")).unwrap()
}
fn ids(names: &[&str]) -> Vec<String> {
    names.iter().map(|s| s.to_string()).collect()
}

#[test]
fn muse_shares_the_cuda_runtime_and_requires_sm120() {
    let catalog = catalog();
    let mut device = device();
    let muse = catalog.package("fastmuse").unwrap();
    assert_eq!(muse.requires, ids(&["gpu-runtime-13-5"]));
    assert_eq!(
        catalog.plan(&device, &ids(&["fastmuse"])).unwrap().bytes,
        muse.files[0].full.bytes
    );
    device.target.sm = 89;
    assert!(catalog.plan(&device, &ids(&["fastmuse"])).is_err());
}
#[test]
fn independent_release_does_not_change_siblings() {
    let base = catalog();
    let compose = |pkg| Catalog::compose(Some(base.clone()), "fixture", base.expires, vec![pkg]);
    let mut q = base.package("fastq4").unwrap().clone();
    q.version.patch += 1;
    q.source = "ab".repeat(20);
    let next = compose(q.clone()).unwrap();
    assert_eq!(next.sequence, base.sequence + 1);
    assert_eq!(next.package("fastq4").unwrap(), &q);
    for pkg in base.packages.iter().filter(|p| p.id != "fastq4") {
        assert_eq!(next.package(&pkg.id).unwrap(), pkg);
    }
    q.target.sm = 75;
    assert!(compose(q.clone()).is_err());
    q.target.sm = 120;
    q.version.patch -= 1;
    assert!(compose(q).is_err());
    let mut runtime = base.packages[0].clone();
    runtime.version.patch += 1;
    assert!(compose(runtime).is_err());
}

#[test]
fn plans_delta_and_deduplicates_dependencies() {
    let c = catalog();
    let d = device();
    let both = c.plan(&d, &ids(&["fastq4", "fastnano", "fastq4"])).unwrap();
    assert_eq!(both.bytes, 4457259);
    assert_eq!(both.transfers.len(), 7);
    assert_eq!(
        both.transfers.iter().filter(|t| t.mode == "reuse").count(),
        5
    );
    assert_eq!(c.plan(&d, &ids(&["fastnano"])).unwrap().bytes, 0);
    let mut clean = d.clone();
    clean.installed.clear();
    let cold = c.plan(&clean, &ids(&["fastq4", "fastnano"])).unwrap();
    assert_eq!(cold.bytes, cold.full_bytes);
    assert_eq!(cold.transfers.len(), 7);
    assert!(cold.transfers.iter().all(|t| t.mode == "full"));
}
#[test]
fn filters_variants_and_protocol() {
    let mut c = catalog();
    let mut d = device();
    let ids = ids(&["fastq4"]);
    assert!(c.plan(&d, &["fastnano-sm75".into()]).is_err());
    d.target.sm = 75;
    assert!(c.plan(&d, &ids).is_err());
    assert!(c.plan(&d, &["fastnano-sm75".into()]).is_ok());
    d = device();
    d.target.driver = 570;
    assert!(c.plan(&d, &ids).is_err());
    d = device();
    d.target.cpu = "baseline".into();
    c.packages[2].target.cpu = "avx512".into();
    assert!(c.plan(&d, &ids).is_err());
    d.protocol = 2;
    assert!(catalog().plan(&d, &ids).is_err());
    assert!(catalog()
        .plan(&device(), &["gpu-runtime-13-5".into()])
        .is_err());
}
#[test]
fn rejects_invalid_catalogs() {
    let mut c = catalog();
    c.packages.push(c.packages[0].clone());
    assert!(c.validate().is_err());
    let mut c = catalog();
    c.packages[2].requires.push("missing".into());
    assert!(c.validate().is_err());
    let mut c = catalog();
    c.packages[0].requires.push("fastq4".into());
    assert!(c.validate().is_err());
    for f in [
        "CON",
        "..",
        "../x",
        "file:ads",
        "abc.",
        "C:/cmd.exe",
        "x\\file",
    ] {
        let mut c = catalog();
        c.packages[0].files[0].file = f.into();
        assert!(c.validate().is_err(), "{f}");
    }
    let mut c = catalog();
    c.packages[0].files[0].content.sha256 = "oops".into();
    assert!(c.validate().is_err());
}
#[test]
fn large_or_wrong_base_uses_full_file() {
    let mut c = catalog();
    let f = &mut c.packages[2].files[0];
    f.deltas[0].patch.bytes = f.full.bytes;
    let mut d = device();
    d.installed.remove("fastq4/libfastq4core.so");
    let p = c.plan(&d, &ids(&["fastq4"])).unwrap();
    assert_eq!(p.bytes, 51482174);
}
#[cfg(feature = "release-tools")]
#[test]
fn signed_bytes_channel_expiry_and_sequence() {
    let bytes = include_bytes!("../examples/catalog.json");
    let (key, sig) = release::sign(
        bytes,
        b"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        "fixture",
        10,
    )
    .unwrap();
    let verify = |buf: &[u8], ch: &str, t: u64, min: u64| {
        release::verify(buf, key.as_bytes(), sig.as_bytes(), ch, t, min)
    };
    assert!(verify(bytes, "fixture", 10, 1).is_ok());
    assert!(verify(bytes, "fixture", 10, 2).is_err());
    assert!(verify(bytes, "stable", 10, 1).is_err());
    assert!(verify(bytes, "fixture", catalog().expires, 1).is_err());
    let mut tampered = bytes.to_vec();
    tampered.push(b' ');
    assert!(verify(&tampered, "fixture", 10, 1).is_err())
}

fn request(method: &str, params: Value) -> Request {
    Request {
        version: 1,
        request_id: "test-1".into(),
        method: method.into(),
        params,
    }
}
fn submit(key: &str, action: &str) -> Request {
    request("job.submit", json!({"key":key,"action":action}))
}
fn approve(a: &Value, b: &Value) -> Request {
    request(
        "approval.decide",
        json!({"job_id":a["job_id"],"approval_id":b["approval_id"],"allow":true}),
    )
}
#[test]
fn approval_is_single_use_bound_and_simulated() {
    let mut s = Service::fixture().unwrap();
    let first = s.call(submit("a", "agent_draft"), 100).unwrap();
    assert_eq!(first, s.call(submit("a", "agent_draft"), 110).unwrap());
    assert!(s.call(submit("a", "cua_click"), 110).is_err());
    let second = s.call(submit("b", "cua_click"), 110).unwrap();
    assert!(s.call(approve(&first, &second), 111).is_err());
    let final_job = s.call(approve(&first, &first), 112).unwrap();
    assert_eq!(final_job["simulation"], true);
    assert_eq!(final_job["status"], "simulated");
    assert!(s.call(approve(&first, &first), 113).is_err());
    assert!(s.call(approve(&second, &second), 410).is_err());
    let events = s
        .call(request("events.list", json!({"after":2})), 411)
        .unwrap();
    assert_eq!(events["cursor"], 4);
    assert_eq!(events["events"][1]["status"], "expired");
}
#[test]
fn cancellation_denial_and_unknown_methods_are_safe() {
    let mut s = Service::fixture().unwrap();
    let j = s.call(submit("b", "cua_click"), 0).unwrap();
    let a = request("job.cancel", json!({"job_id":j["job_id"]}));
    assert_eq!(s.call(a, 1).unwrap()["status"], "cancelled");
    assert!(s.call(approve(&j, &j), 2).is_err());
    let k = s.call(submit("c", "agent_draft"), 3).unwrap();
    let mut decline = approve(&k, &k);
    decline.params["allow"] = json!(false);
    assert_eq!(s.call(decline, 4).unwrap()["status"], "rejected");
    assert!(s.call(approve(&k, &k), 5).is_err());
    let mut m = submit("s", "agent_draft");
    m.params["path"] = json!("/somewhere");
    assert!(s.call(m, 6).is_err());
    assert!(s.call(request("cua.execute", json!({})), 7).is_err());
    let mut wrong = request("hello", json!({}));
    wrong.version = 2;
    assert!(s.call(wrong, 8).is_err());
}
