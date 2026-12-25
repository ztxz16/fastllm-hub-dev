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
        let nano = m["family"] == "nemo_nano";
        assert!(names.contains(if nano { "params.json" } else { "config.json" }));
        assert!(names.contains(if nano {
            "consolidated.safetensors.index.json"
        } else {
            "model.safetensors.index.json"
        }));
        assert_eq!(m["revision"].as_str().unwrap().len(), 40);
        let (engine, tokenizer) = match m["family"].as_str().unwrap() {
            "qwen4" => ("fastq4", "tiktoken.model"),
            "nemo_nano" => ("fastnano", "tekken.json"),
            "deepseek_v41" => ("fastdsv41", "tokenizer.json"),
            "muse_glimmer" => ("fastmuse", "tokenizer.json"),
            other => panic!("missing catalog expectations for {other}"),
        };
        assert!(names.contains(tokenizer));
        let item = list.iter().find(|i| i["id"] == m["id"]).unwrap();
        if item["local"] != true {
            assert_eq!(item["size"], size);
        }
        assert_eq!(item["engine"], engine);
    }
}

#[test]
fn agent_catalog_and_rejected_requests_do_not_launch_jobs() {
    let mut s = Studio::new().unwrap();
    let before = rpc(&mut s, "agent.state", json!({}));
    let agents = before["result"]["agents"].as_array().unwrap();
    assert_eq!(agents.len(), 4);
    assert_eq!(agents[0]["id"], "fastagent");
    for agent in agents {
        let versions = agent["versions"].as_array().unwrap();
        assert!(!versions.is_empty());
        let choice = json!({"agent":agent["id"],"version":versions[0]["version"],"url":"other"});
        assert!(rpc(&mut s, "agent.install", choice)["error"].is_string());
    }
    for (method, params) in [
        ("agent.state", json!({"path":"other"})),
        (
            "agent.web.open",
            json!({"version":"0.3.0-rc.4","model":"fastq4","port":1111}),
        ),
        ("agent.web.close", json!({"id":"stale"})),
        ("agent.select", json!({"agent":"dsh","version":"../other"})),
        ("agent.install", json!({"agent":"unknown","version":"1"})),
        (
            "agent.run",
            json!({"agent":"opencode","version":"1.19.6","model":"fastq4","prompt":"review"}),
        ),
        ("agent.read", json!({"id":"missing"})),
        ("agent.cancel", json!({"id":"missing"})),
    ] {
        assert!(rpc(&mut s, method, params)["error"].is_string(), "{method}");
    }
    assert_eq!(before, rpc(&mut s, "agent.state", json!({})));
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
