//! Loopback-only model adapter for managed Agent processes.
//! The path, upstream port and protocol are assigned by the server.
use super::{err, gateway, metrics::Traffic};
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
impl Bridge {
    pub fn protocol(id: &str) -> Result<&'static str> {
        match id {
            "codex" => Ok("responses"),
            "dsh" => Ok("messages"),
            "opencode" => Ok("chat/completions"),
            _ => Err("未知的 Agent 协议".into()),
        }
    }
    pub fn launch(
        port: u16,
        past: Vec<Turn>,
        preview: Option<Preview>,
        traffic: Traffic,
        gate: Option<gateway::Slot>,
    ) -> Result<Self> {
        let api = Self::protocol(&traffic.source)?;
        let server = Server::http(("127.0.0.1", 0)).map_err(err)?;
        let prefix = format!("/{}", uuid::Uuid::new_v4());
        let endpoint = format!("http://{}{}", server.server_addr(), prefix);
        let path = format!("{prefix}/v1/{api}");
        let stop = Arc::new(AtomicBool::new(false));
        let done = stop.clone();
        thread::spawn(move || {
            while !done.load(Ordering::Relaxed) {
                match server.recv_timeout(Duration::from_millis(100)) {
                    Ok(Some(req)) => {
                        if req.method() != &Method::Post
                            || req.url().split('?').next() != Some(path.as_str())
                            || req.body_length().is_none_or(|n| n > 1024 * 1024)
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
                        let _ = forward(req, api, port, &past, preview.as_ref(), &done, &traffic);
                    }
                    Ok(None) => (),
                    Err(_) => break,
                }
            }
        });
        Ok(Self { endpoint, stop })
    }
}

fn adapt(body: &mut Value, api: &str, past: &[Turn]) -> Result<()> {
    let object = body.as_object_mut().ok_or("请求格式错误")?;
    // Native tools (including Codex namespaces) have no host privileges here.
    object.remove("tools");
    object.remove("tool_choice");
    object.remove("parallel_tool_calls");
    // fastq4 otherwise defaults to 128 tokens. It clips this budget to the
    // remaining context after tokenizing the actual CLI request.
    if api == "responses" {
        object.entry("max_output_tokens").or_insert(json!(4096));
    } else if !object.contains_key("max_completion_tokens") {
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
    api: &str,
    port: u16,
    past: &[Turn],
    preview: Option<&Preview>,
    stop: &AtomicBool,
    traffic: &Traffic,
) -> Result<()> {
    let mut body: Value = serde_json::from_reader(req.as_reader()).map_err(err)?;
    adapt(&mut body, api, past)?;
    if stop.load(Ordering::Relaxed) {
        return Ok(());
    }
    gateway::forward(req, api, port, body, traffic, None, |v| {
        if let (Some(preview), Some(text)) = (preview, delta(v)) {
            let mut s = preview.lock().unwrap();
            if s.len() + text.len() <= 128000 {
                s.push_str(text)
            }
        }
        !stop.load(Ordering::Relaxed)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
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
            adapt(&mut b, api, &[]).unwrap();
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
        adapt(&mut b, "responses", &[]).unwrap();
        assert_eq!(b["input"].as_array().unwrap().len(), 2);
        assert_eq!(
            b["input"][1]["content"][0]["text"],
            "<environment_context>example"
        );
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
