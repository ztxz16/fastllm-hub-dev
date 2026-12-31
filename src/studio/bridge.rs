//! Loopback-only model adapter for managed Agent processes.
//! The path, upstream port and protocol are assigned by the server.
use super::{engine::Endpoint, err, gateway, metrics::Traffic};
use crate::catalog::Result;
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    thread,
    time::Duration,
};
use tiny_http::{Method, Request, Response, Server};

#[derive(Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Turn {
    user: String,
    assistant: String,
}
impl Turn {
    pub(super) fn size(&self) -> Result<usize> {
        for t in [&self.user, &self.assistant] {
            if t.trim().is_empty() || t.contains('\0') {
                return Err("无效的会话记录".into());
            }
        }
        Ok(self.user.len() + self.assistant.len())
    }
}
pub(super) struct Bridge {
    pub endpoint: String,
    stop: Arc<AtomicBool>,
}
impl Drop for Bridge {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed)
    }
}

pub(super) type Preview = Arc<Mutex<String>>;
#[derive(Default)]
pub(super) struct BridgeOptions {
    pub files: bool,
    pub model_defaults: bool,
    pub native: bool,
    pub reasoning_effort: Option<String>,
}

impl Bridge {
    pub fn protocol(id: &str) -> Result<&'static str> {
        match id {
            "codex" => Ok("responses"),
            "dsh" | "fastagent" => Ok("messages"),
            "opencode" => Ok("chat/completions"),
            _ => Err("未知的 Agent 协议".into()),
        }
    }
    pub fn launch(
        endpoint: Endpoint,
        past: Vec<Turn>,
        preview: Option<Preview>,
        traffic: Traffic,
        gate: Option<gateway::Slot>,
        options: BridgeOptions,
    ) -> Result<Self> {
        let api = Self::protocol(&traffic.source)?;
        let server = Server::http(("127.0.0.1", 0)).map_err(err)?;
        let prefix = format!("/{}", uuid::Uuid::new_v4());
        let url = format!("http://{}{}", server.server_addr(), prefix);
        let path = format!("{prefix}/v1/{api}");
        let stop = Arc::new(AtomicBool::new(false));
        let done = stop.clone();
        thread::spawn(move || {
            while !done.load(Ordering::Relaxed) {
                match server.recv_timeout(Duration::from_millis(100)) {
                    Ok(Some(req)) => {
                        if req.method() != &Method::Post
                            || req.url().split('?').next() != Some(path.as_str())
                            || req.body_length().is_none_or(|n| n > 8 * 1024 * 1024)
                        {
                            let _ = req.respond(Response::empty(400));
                            continue;
                        }
                        let _permit = if let Some(slot) = &gate {
                            let Some(lease) = slot.acquire() else {
                                let _ = req.respond(Response::empty(429));
                                continue;
                            };
                            Some(lease)
                        } else {
                            None
                        };
                        if let Some(s) = &preview {
                            s.lock().unwrap().clear();
                        }
                        let _ = forward(
                            req,
                            endpoint,
                            &past,
                            preview.as_ref(),
                            &done,
                            &traffic,
                            &options,
                        );
                    }
                    Ok(None) => (),
                    Err(_) => break,
                }
            }
        });
        Ok(Self {
            endpoint: url,
            stop,
        })
    }
}

fn adapt(
    body: &mut Value,
    api: &str,
    past: &[Turn],
    options: &BridgeOptions,
) -> Result<()> {
    let object = body.as_object_mut().ok_or("请求格式错误")?;
    // Override the CLI only for this task, including resumed turns and tool follow-ups.
    if let Some(value) = options.reasoning_effort.as_deref() {
        match api {
            "responses" => {
                object.remove("reasoning_effort");
                let reasoning = object.entry("reasoning").or_insert(json!({}));
                if !reasoning.is_object() {
                    *reasoning = json!({});
                }
                reasoning["effort"] = json!(value);
            }
            "chat/completions" => {
                object.insert("reasoning_effort".into(), json!(value));
            }
            _ => return Err("该接口不支持设置思考强度".into()),
        }
    }
    // A project only enables the file tools implemented by its own adapter.
    if let Some(mut tools) = object.remove("tools") {
        if let Some(list) = tools.as_array_mut().filter(|_| options.files) {
            list.retain(|t| {
                let name = if api == "chat/completions" {
                    &t["function"]["name"]
                } else {
                    &t["name"]
                };
                let Some(name) = name.as_str() else {
                    return false;
                };
                match api {
                    "responses" => {
                        t["type"] == "function"
                            && matches!(
                                name,
                                "list_files" | "read_file" | "edit_file" | "write_file"
                            )
                    }
                    "messages" | "chat/completions" => {
                        matches!(name, "read" | "write" | "edit" | "glob" | "grep" | "list")
                    }
                    _ => false,
                }
            });
            if !list.is_empty() {
                if api == "chat/completions" {
                    // The stock descriptions refer to tools disabled in this profile.
                    // Preserve the CLI's actual schemas and required arguments.
                    for tool in list {
                        let f = &mut tool["function"];
                        f["description"]=json!(match f["name"].as_str(){
                            Some("glob")=>"Find matching project files by wildcard pattern.",
                            Some("read")=>"Read the contents of an existing file. Use the full path returned by glob.",
                            Some("write")=>"Create or replace a file with complete text.",
                            Some("edit")=>"Replace one unique substring in an existing file. Read it first.",
                            Some("grep")=>"Search project files using a regular expression.",
                            _=>continue,
                        });
                        if let Some(props) = f
                            .get_mut("parameters")
                            .and_then(|p| p.get_mut("properties"))
                            .and_then(Value::as_object_mut)
                        {
                            for v in props.values_mut().filter_map(Value::as_object_mut) {
                                v.remove("description");
                            }
                        }
                    }
                    if !options.model_defaults {
                        object.insert("temperature".into(), json!(0));
                    }
                }
                object.insert("tools".to_owned(), tools);
            }
        }
    }
    object.remove("tool_choice");
    object.remove("parallel_tool_calls");
    // fastq4 otherwise defaults to 128 tokens. It clips this budget to the
    // remaining context after tokenizing the actual CLI request.
    if api == "responses" {
        object.entry("max_output_tokens").or_insert(json!(4096));
    } else if !options.model_defaults && !object.contains_key("max_completion_tokens") {
        object.entry("max_tokens").or_insert(json!(4096));
    }
    let key = if api == "responses" {
        "input"
    } else {
        "messages"
    };
    let messages = body[key].as_array_mut().ok_or("缺少模型输入")?;
    if api == "responses" {
        // The CLI describes a temporary working directory and built-in skills.
        // They are not the user's project. Keep the configured instructions.
        let final_user = messages
            .iter()
            .rposition(|m| m["role"] == "user")
            .ok_or("没有用户输入")?;
        let mut index = 0;
        messages.retain(|m| {
            index += 1;
            if index > final_user {
                return true;
            }
            let Some(text) = m["content"][0]["text"].as_str() else {
                return true;
            };
            !(m["role"] == "user" && text.starts_with("<environment_context>")
                || m["role"] == "developer" && text.starts_with("<skills_instructions>"))
        });
    }
    let at = messages
        .iter()
        .rposition(|m| m["role"] == "user")
        .ok_or("没有用户输入")?;
    messages.splice(
        at..at,
        past.iter().flat_map(|t| {
            [
                json!({"role":"user","content":t.user}),
                json!({"role":"assistant","content":t.assistant}),
            ]
        }),
    );
    Ok(())
}

fn delta(v: &Value) -> Option<&str> {
    match v["type"].as_str() {
        Some("content_block_delta") if v["delta"]["type"] == "text_delta" => {
            v["delta"]["text"].as_str()
        }
        None => v["choices"][0]["delta"]["content"].as_str(),
        _ => None,
    }
}
fn forward(
    mut req: Request,
    endpoint: Endpoint,
    past: &[Turn],
    preview: Option<&Preview>,
    stop: &AtomicBool,
    traffic: &Traffic,
    options: &BridgeOptions,
) -> Result<()> {
    let api = Bridge::protocol(&traffic.source)?;
    let mut body: Value = serde_json::from_reader(req.as_reader()).map_err(err)?;
    if traffic.source == "fastagent" {
        if !body.is_object() || body["model"] != traffic.model {
            let _ = req.respond(Response::empty(400));
            return Ok(());
        }
        if let Some(n) = body["max_tokens"].as_u64() {
            body["max_tokens"] = json!(n.min(u64::from(traffic.context)))
        }
    } else {
        adapt(&mut body, api, past, options)?;
    }
    if stop.load(Ordering::Relaxed) {
        return Ok(());
    }
    gateway::forward(
        req,
        (api, options.native),
        endpoint,
        body,
        traffic,
        None,
        |v| {
            if let (Some(preview), Some(text)) = (preview, delta(v)) {
                let mut s = preview.lock().unwrap();
                if s.len() + text.len() <= 128000 {
                    s.push_str(text)
                }
            }
            !stop.load(Ordering::Relaxed)
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project(effort: Option<&str>) -> BridgeOptions {
        BridgeOptions {
            files: true,
            model_defaults: true,
            reasoning_effort: effort.map(str::to_owned),
            ..Default::default()
        }
    }

    #[test]
    fn agent_effort_survives_native_and_translated_requests() {
        let mut codex = json!({"input":[{"role":"user","content":"go"}],
            "reasoning":{"effort":"high","summary":"auto"}});
        adapt(&mut codex, "responses", &[], &BridgeOptions::default()).unwrap();
        assert_eq!(codex["reasoning"]["effort"], "high");
        adapt(&mut codex, "responses", &[], &project(Some("none"))).unwrap();
        assert_eq!(
            codex["reasoning"],
            json!({"effort":"none","summary":"auto"})
        );
        assert_eq!(
            crate::protocol::to_chat("responses", &codex).unwrap()["reasoning_effort"],
            "none"
        );
        let mut open = json!({"messages":[{"role":"user","content":"go"}]});
        adapt(&mut open, "chat/completions", &[], &BridgeOptions::default()).unwrap();
        assert!(open.get("reasoning_effort").is_none());
        adapt(&mut open, "chat/completions", &[], &project(Some("medium"))).unwrap();
        assert_eq!(open["reasoning_effort"], "medium");
    }

    #[test]
    fn inserts_prior_turns_after_cli_setup_and_omits_tool_declarations() {
        for (api, key) in [
            ("responses", "input"),
            ("messages", "messages"),
            ("chat/completions", "messages"),
        ] {
            let mut b = json!({"tools":[{"type":"namespace"}],"tool_choice":"auto",(key):[{"role":"developer","content":"setup"},{"role":"user","content":"next"}]});
            adapt(
                &mut b,
                api,
                &[Turn {
                    user: "first".into(),
                    assistant: "answer".into(),
                }],
                &BridgeOptions::default(),
            )
            .unwrap();
            assert!(b.get("tools").is_none());
            assert!(b.get("tool_choice").is_none());
            let limit = if api == "responses" {
                "max_output_tokens"
            } else {
                "max_tokens"
            };
            assert_eq!(b[limit], 4096);
            b[limit] = json!(512);
            adapt(&mut b, api, &[], &BridgeOptions::default()).unwrap();
            assert_eq!(b[limit], 512);
            assert_eq!(b[key][0]["content"], "setup");
            assert_eq!(b[key][2]["role"], "assistant");
            assert_eq!(b[key][3]["content"], "next");
        }
    }
    #[test]
    fn codex_preserves_user_text_but_omits_temp_environment() {
        let mut b = json!({"input":[
            {"role":"developer","content":[{"text":"instructions"}]},
            {"role":"developer","content":[{"text":"<skills_instructions>internal"}]},
            {"role":"user","content":[{"text":"<environment_context>cwd"}]},
            {"role":"user","content":[{"text":"<environment_context>example"}]}
        ]});
        adapt(&mut b, "responses", &[], &BridgeOptions::default()).unwrap();
        assert_eq!(b["input"].as_array().unwrap().len(), 2);
        assert_eq!(
            b["input"][1]["content"][0]["text"],
            "<environment_context>example"
        );
    }
    #[test]
    fn workspace_only_passes_supported_file_tools() {
        for (api, key, tool) in [
            (
                "responses",
                "input",
                json!({"type":"function","name":"read_file"}),
            ),
            ("messages", "messages", json!({"name":"write"})),
            (
                "chat/completions",
                "messages",
                json!({"type":"function","function":{"name":"edit"}}),
            ),
        ] {
            let mut body = json!({(key):[{"role":"user","content":"fix"}],
                "tools":[{"type":"namespace","name":"read_file"},{"name":"bash"},{"function":{"name":"bash"}},tool],
                "tool_choice":"required"});
            let mut read_only = body.clone();
            if api == "chat/completions" {
                let mut legacy = body.clone();
                let mut options = project(None);
                options.model_defaults = false;
                adapt(&mut legacy, api, &[], &options).unwrap();
                assert_eq!(legacy["temperature"], 0);
                assert_eq!(legacy["max_tokens"], 4096);
            }
            let mut sampled = body.clone();
            sampled["temperature"] = json!(0.85);
            sampled["max_tokens"] = json!(12000);
            adapt(&mut sampled, api, &[], &project(None)).unwrap();
            assert_eq!(sampled["temperature"], json!(0.85));
            assert_eq!(sampled["max_tokens"], 12000);
            adapt(&mut body, api, &[], &project(None)).unwrap();
            assert!(body.get("temperature").is_none());
            assert_eq!(body["tools"].as_array().unwrap().len(), 1);
            if api == "chat/completions" {
                assert!(body.get("max_tokens").is_none());
                assert_eq!(body["tools"][0]["function"]["name"], "edit");
            } else {
                assert_eq!(body["tools"], json!([tool]));
            }
            assert!(body.get("tool_choice").is_none());
            adapt(&mut read_only, api, &[], &BridgeOptions::default()).unwrap();
            assert!(read_only.get("tools").is_none());
        }
    }
    #[test]
    fn only_public_deltas_are_visible() {
        assert_eq!(
            delta(&json!({"type":"response.output_text.delta","delta":"ok"})),
            None
        );
        assert_eq!(
            delta(&json!({"type":"content_block_delta","delta":{"type":"text_delta","text":"ok"}})),
            Some("ok")
        );
        assert_eq!(
            delta(&json!({"choices":[{"delta":{"content":"ok"}}]})),
            Some("ok")
        );
        assert_eq!(
            delta(&json!({"choices":[{"delta":{"reasoning_content":"private"}}]})),
            None
        );
        assert_eq!(
            delta(&json!({"type":"response.reasoning_summary_text.delta","delta":"private"})),
            None
        );
    }
}
