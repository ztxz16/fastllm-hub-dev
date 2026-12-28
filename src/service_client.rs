//! Local CLI access to an already running Hub.
use fastllm_hub::{catalog::Result, control::Request};
use serde_json::Value;
use std::time::Duration;

pub struct ServiceClient {
    client: ureq::Agent,
    endpoint: String,
}
impl ServiceClient {
    pub fn new(port: u16) -> Self {
        Self {
            client: ureq::Agent::config_builder()
                .proxy(None)
                // The Agent surface forwards exactly one HTTP request per socket.
                // Never replay a mutation to recover from a stale connection.
                .max_idle_connections(0)
                .max_redirects(0)
                .timeout_global(Some(Duration::from_secs(6)))
                .build()
                .into(),
            endpoint: format!("http://127.0.0.1:{port}/api/v1"),
        }
    }
    pub fn reply(&self, request: &Request, body: &[u8]) -> Result<Value> {
        let mut post = self.client.post(&self.endpoint);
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
            .map_err(|_| "无法访问本机 Hub 服务，请检查端口和运行状态")?;
        let bytes = response
            .body_mut()
            .with_config()
            .limit(1_048_576)
            .read_to_vec()
            .map_err(|e| e.to_string())?;
        let reply: Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
        if reply["request_id"] != request.request_id || reply["version"] != request.version {
            return Err("Hub 服务响应不匹配".into());
        }
        Ok(reply)
    }
}
