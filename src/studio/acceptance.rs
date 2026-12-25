//! Short release probes for a dedicated, idle loopback instance. Do not record model output or credentials.
use super::{engine::client, err, native};
use crate::{catalog::Result, protocol};
use serde_json::{json, Value};
use std::io::Read;

fn request(port: u16, path: &str, key: Option<&str>, body: Option<Value>) -> Result<String> {
    let url = format!("http://127.0.0.1:{port}{path}");
    let http = client(120);
    let mut res = if let Some(payload) = body {
        let mut req = http.post(url).header("Content-Type", "application/json");
        if let Some(k) = key {
            req = req.header("x-api-key", k)
        }
        req.send(payload.to_string().as_bytes())
    } else {
        let mut req = http.get(url);
        if let Some(k) = key {
            req = req.header("x-api-key", k)
        }
        req.call()
    }
    .map_err(|e| format!("{path} · {e}"))?;
    if res.status().as_u16() != 200 {
        return Err(format!("unexpected status on {path}"));
    }
    let mut out = String::new();
    res.body_mut()
        .as_reader()
        .take(32 * 1024 * 1024)
        .read_to_string(&mut out)
        .map_err(err)?;
    Ok(out)
}
fn sample(route: &str, stream: bool, model: &str) -> Value {
    let mut v = json!({"model":model,"stream":stream,"max_tokens":8,"temperature":0});
    match route {
        "responses" => {
            return json!({"model":model,"input":"Reply OK","stream":stream,"max_output_tokens":16})
        }
        "completions" => v["prompt"] = json!("Answer yes or no: Is one positive?"),
        protocol::IMAGE_ROUTE => return json!({"model":model,"prompt":"A red apple","n":1}),
        _ => v["messages"] = json!([{"role":"user","content":"Reply OK"}]),
    }
    if stream && matches!(route, "completions" | "chat/completions") {
        v["stream_options"] = json!({"include_usage":true})
    }
    v
}
fn validate(route: &str, stream: bool, raw: &str) -> Result<()> {
    let invalid = || format!("invalid {route} response (stream={stream})");
    if !stream {
        let v: Value = serde_json::from_str(raw).map_err(|_| invalid())?;
        let ok = match route {
            "responses" => {
                matches!(v["status"].as_str(), Some("completed" | "incomplete"))
                    && v["output"].is_array()
            }
            "messages" => v["content"].is_array() && v["stop_reason"].is_string(),
            protocol::IMAGE_ROUTE => {
                return if v["data"][0]["url"].is_string() || v["data"][0]["b64_json"].is_string() {
                    Ok(())
                } else {
                    Err(invalid())
                }
            }
            _ => {
                v["choices"][0]["finish_reason"].is_string()
                    && if route == "completions" {
                        v["choices"][0]["text"].is_string()
                    } else {
                        v["choices"][0]["message"].is_object()
                    }
            }
        };
        if !ok || !v["error"].is_null() || !v["usage"].is_object() {
            return Err(invalid());
        }
    } else {
        let (mut body, mut finish, mut done, mut usage) = (false, false, false, false);
        for s in raw
            .lines()
            .filter_map(|s| s.strip_prefix("data:"))
            .map(str::trim)
        {
            if s == "[DONE]" {
                done = true;
                continue;
            }
            let v: Value = serde_json::from_str(s).map_err(|_| invalid())?;
            if !v["error"].is_null() {
                return Err(invalid());
            }
            let kind = v["type"].as_str().unwrap_or_default();
            usage |= v["usage"].is_object()
                || v["response"]["usage"].is_object()
                || v["message"]["usage"].is_object();
            match route {
                "responses" => {
                    body |= kind.starts_with("response.") && kind.ends_with(".delta");
                    finish |= matches!(kind, "response.completed" | "response.incomplete");
                    done = finish
                }
                "messages" => {
                    body |= kind == "content_block_delta";
                    finish |= kind == "message_delta";
                    done = kind == "message_stop"
                }
                _ => {
                    let c = &v["choices"][0];
                    body |= c["text"].is_string() || c["delta"].is_object();
                    finish |= c["finish_reason"].is_string()
                }
            }
        }
        if !(body && finish && done && usage) {
            return Err(invalid());
        }
    }
    Ok(())
}
pub fn probe(port: u16, key: Option<&str>) -> Result<Value> {
    if port == 0 {
        return Err("missing port".into());
    }
    let get = |p: &str| -> Result<Value> {
        serde_json::from_str(&request(port, p, key, None)?).map_err(err)
    };
    let caps = get("/v1/capabilities")?;
    let model = caps["model"].as_str().ok_or("missing model")?;
    if get("/health")?["status"] != "ok"
        || !get("/v1/models")?["data"]
            .as_array()
            .is_some_and(|a| a.iter().any(|v| v["id"] == model))
    {
        return Err("health or model identity mismatch".into());
    }
    let metrics = if key.is_none() {
        let c = native::Capabilities::attach(port)?;
        if c.instance != caps["instance"] || !native::valid(&get("/metrics")?, &c) {
            return Err("invalid metrics or instance mismatch".into());
        }
        Some(c)
    } else {
        if caps["ready"] != true || get("/v1/metrics")?["schema"] != 1 {
            return Err("gateway not ready".into());
        }
        None
    };
    let mut checked = vec![];
    for route in caps["protocols"].as_array().ok_or("missing routes")? {
        let name = route
            .as_str()
            .filter(|p| protocol::known(p))
            .ok_or("unsupported protocol in manifest")?;
        for stream in [false, true] {
            if name == protocol::IMAGE_ROUTE && stream {
                continue;
            }
            let raw = request(
                port,
                &format!("/v1/{name}"),
                key,
                Some(sample(name, stream, model)),
            )?;
            validate(name, stream, &raw)?;
            checked.push(json!({"protocol":name,"stream":stream}))
        }
    }
    if checked.is_empty() || get("/v1/capabilities")?["instance"] != caps["instance"] {
        return Err("no protocols or engine changed".into());
    }
    if let Some(c) = metrics {
        if !native::valid(&get("/metrics")?, &c) {
            return Err("invalid final metrics".into());
        }
    }
    Ok(
        json!({"schema":1,"ok":true,"engine":caps["engine"],"model":model,"context":caps["context"],"checks":checked,
        "image_input":caps["image_input"],"translated":caps["translated_protocols"]}),
    )
}
