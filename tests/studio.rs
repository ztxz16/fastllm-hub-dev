use fastllm_hub::{control::Request, studio::Studio};
use serde_json::{json, Value};
fn rpc(studio: &mut Studio, method: &str, params: Value) -> Value {
    studio.reply(Request {
        version: 1,
        request_id: "studio-test".into(),
        method: method.into(),
        params,
    })
}
#[test]
fn model_inventory_pins_files_and_download_sources() {
    let mut studio = Studio::new().unwrap();
    let catalog: Vec<Value> =
        serde_json::from_str(include_str!("../src/studio/models.json")).unwrap();
    let result = rpc(&mut studio, "studio.state", json!({}));
    let list = result["result"]["models"].as_array().unwrap();
    let mut ids = std::collections::HashSet::new();
    for m in &catalog {
        assert!(ids.insert(m["id"].as_str().unwrap()));
        let files = m["files"].as_array().unwrap();
        let mut size = 0;
        let mut names = std::collections::HashSet::new();
        for f in files {
            let name = f["name"].as_str().unwrap();
            assert!(names.insert(name));
            assert!(!name.contains(['/', '\\']) && !name.contains(".."));
            let digest = f["sha256"].as_str().unwrap();
            assert!(digest.len() == 64 && digest.bytes().all(|c| c.is_ascii_hexdigit()));
            size += f["size"].as_u64().unwrap();
        }
        assert!(names.contains("tiktoken.model") && names.contains("config.json"));
        let item = list.iter().find(|i| i["id"] == m["id"]).unwrap();
        assert_eq!(item["size"], size);
        assert_eq!(item["engine"], "fastq4");
    }
}

#[test]
fn invalid_operations_leave_the_runtime_idle() {
    let mut s = Studio::new().unwrap();
    for (method, params) in [
        ("model.download", json!({"id":"unknown"})),
        ("model.download", json!({"id":"fastq4","url":"invalid"})),
        ("model.pause", json!({"id":"fastq4"})),
        ("engine.start", json!({"id":"fastq4","context":1})),
        (
            "engine.start",
            json!({"id":"fastq4","context":4096,"path":"other"}),
        ),
        ("engine.stop", json!({"id":"unknown"})),
        ("chat.read", json!({"id":"unknown"})),
        ("chat.cancel", json!({"id":"unknown"})),
    ] {
        assert!(rpc(&mut s, method, params)["error"].is_string(), "{method}");
    }
    let mut chat = json!({"id":"fastq4","temperature":0.5,"max_tokens":30,"messages":[{"role":"assistant","content":"hi"}]});
    assert_eq!(
        rpc(&mut s, "chat.send", chat.clone())["error"],
        "请检查对话内容和生成参数"
    );
    chat["messages"][0]["role"] = json!("user");
    assert_eq!(rpc(&mut s, "chat.send", chat)["error"], "请先启动所选模型");
    assert_eq!(
        rpc(&mut s, "studio.state", json!({}))["result"]["engine"]["status"],
        "idle"
    );
}
