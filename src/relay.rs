//! Share the browser and desktop interface with a FastLLM Hub service reached by loopback.
use crate::{catalog::Result, control::Request};
use serde_json::Value;
use std::time::Duration;

pub struct Relay {
    client: ureq::Agent,
    endpoint: String,
    port: u16,
}
impl Relay {
    pub fn new(port: u16) -> Self {
        Self {
            port,
            client: ureq::Agent::config_builder()
                .proxy(None)
                // The Agent surface forwards exactly one HTTP request per socket.
                // With a tunnel its FIN may arrive after the next RPC starts.
                // Never replay a mutation to recover from a stale connection.
                .max_idle_connections(0)
                .max_redirects(0)
                .timeout_global(Some(Duration::from_secs(6)))
                .build()
                .into(),
            endpoint: format!("http://127.0.0.1:{port}/api/v1"),
        }
    }
    pub fn reply(&self, request: &Request, body: &[u8], forwarded: bool) -> Result<Value> {
        let mut post = self.client.post(&self.endpoint);
        if forwarded {
            post = post.header("X-FastLLM-Hub-Relay", "1");
        }
        // A planned start rechecks device budgets and weight metadata before
        // retiring the old process. Do not time out while that check runs.
        if request.method == "engine.start" {
            post = post
                .config()
                .timeout_global(Some(Duration::from_secs(60)))
                .build();
        }
        let mut response = post
            .header("X-FastLLM-Hub", "1")
            .header("Content-Type", "application/json")
            .send(body)
            .map_err(|_| "无法连接推理节点，请检查本地隧道")?;
        let bytes = response
            .body_mut()
            .with_config()
            .limit(1_048_576)
            .read_to_vec()
            .map_err(|e| e.to_string())?;
        let mut reply: Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
        if reply["request_id"] != request.request_id || reply["version"] != request.version {
            return Err("推理节点响应不匹配".into());
        }
        if !forwarded
            && matches!(
                request.method.as_str(),
                "api.state" | "api.rotate" | "api.configure"
            )
            && reply["result"]["port"].is_number()
        {
            reply["result"]["port"] = self.port.into()
        }
        Ok(reply)
    }
}
