//! Timing starts next to the engine, independent of browser polling and SSH latency.
use super::engine::Output;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::VecDeque,
    fs,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{Instant, SystemTime, UNIX_EPOCH},
};

const LIMIT: usize = 512;
const DAY: u64 = 86_400_000;
pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
fn ok() -> u16 {
    200
}
fn legacy_source() -> String {
    "chat".into()
}
fn chat_protocol() -> String {
    "chat/completions".into()
}
#[derive(Default, Serialize, Deserialize)]
pub struct Sample {
    at: u64,
    model: String,
    #[serde(default = "legacy_source")]
    source: String,
    #[serde(default = "chat_protocol")]
    protocol: String,
    #[serde(default = "ok")]
    status: u16,
    #[serde(default)]
    context: Option<u32>,
    prompt: u64,
    cached: u64,
    tokens: u64,
    first_us: u64,
    decode_us: u64,
    elapsed_ms: u64,
    finish: String,
}
impl Sample {
    fn from_output(model: String, source: String, context: u32, out: &Output) -> Self {
        Self {
            source,
            context: Some(context),
            protocol: chat_protocol(),
            status: if out.error.is_some() {
                502
            } else if out.finish == "cancelled" {
                499
            } else {
                200
            },
            at: now(),
            model,
            prompt: out.prompt,
            cached: out.cached.min(out.prompt),
            tokens: out.tokens,
            first_us: out.first_us,
            decode_us: out.last_us.saturating_sub(out.first_us),
            elapsed_ms: out.elapsed,
            finish: if out.error.is_some() {
                "error".into()
            } else {
                out.finish.clone()
            },
        }
    }
}
#[derive(Default)]
pub struct History {
    file: PathBuf,
    samples: VecDeque<Sample>,
    saved: bool,
    active: Option<(&'static str, String)>,
}
impl History {
    pub fn load(file: PathBuf) -> Self {
        let samples = fs::read(&file)
            .ok()
            .and_then(|data| serde_json::from_slice(&data).ok())
            .unwrap_or_default();
        let mut history = Self {
            file,
            samples,
            saved: true,
            active: None,
        };
        history.trim(now());
        history
    }
    fn trim(&mut self, at: u64) {
        self.samples.retain(|s| at.saturating_sub(s.at) <= DAY);
        while self.samples.len() > LIMIT {
            self.samples.pop_front();
        }
    }
    pub fn record(&mut self, model: String, source: String, context: u32, out: &Output) {
        self.push(Sample::from_output(model, source, context, out))
    }
    fn push(&mut self, sample: Sample) {
        let at = sample.at;
        self.samples.push_back(sample);
        self.trim(at);
        if self.file.as_os_str().is_empty() {
            return;
        }
        let tmp = self
            .file
            .with_extension(format!("{}.tmp", std::process::id()));
        self.saved = serde_json::to_vec(&self.samples)
            .ok()
            .and_then(|data| fs::write(&tmp, data).ok())
            .and_then(|_| fs::rename(&tmp, &self.file).ok())
            .is_some();
    }
    pub fn view(&mut self, live: Option<&str>) -> Value {
        let at = now();
        self.trim(at);
        let phase = self.active.as_ref().map(|a| a.0).or(live);
        json!({"at":at,"samples":self.samples,"phase":phase,"source":self.active.as_ref().map(|a|&a.1),"saved":self.saved})
    }
}

pub type Shared = Arc<Mutex<History>>;

#[derive(Serialize, Clone, Default)]
pub struct TaskUsage {
    calls: u64,
    failed: u64,
    prompt: u64,
    cached: u64,
    tokens: u64,
    elapsed_ms: u64,
    first_request_at: Option<u64>,
    first_token_at: Option<u64>,
    last_response_at: Option<u64>,
}
pub type Totals = Arc<Mutex<TaskUsage>>;
#[derive(Clone)]
pub struct Traffic {
    pub history: Shared,
    pub totals: Option<Totals>,
    pub model: String,
    pub source: String,
    pub context: u32,
}
impl Traffic {
    pub fn begin(&self, protocol: &str, stream: bool) -> Meter {
        if let Some(t) = &self.totals {
            t.lock().unwrap().first_request_at.get_or_insert_with(now);
        }
        self.history.lock().unwrap().active = Some((
            if stream { "prefill" } else { "running" },
            self.source.clone(),
        ));
        Meter {
            totals: self.totals.clone(),
            history: self.history.clone(),
            started: Instant::now(),
            row: Sample {
                source: self.source.clone(),
                context: Some(self.context),
                model: self.model.clone(),
                protocol: protocol.into(),
                status: 502,
                finish: "error".into(),
                ..Default::default()
            },
            last: 0,
            terminal: false,
            failed: false,
        }
    }
}
pub struct Meter {
    totals: Option<Totals>,
    history: Shared,
    started: Instant,
    row: Sample,
    last: u64,
    terminal: bool,
    failed: bool,
}
impl Meter {
    pub fn observe(&mut self, v: &Value, stream: bool) {
        let kind = v["type"].as_str().unwrap_or("");
        let choice = &v["choices"][0];
        let reason = choice["finish_reason"].as_str();
        self.failed |= !v["error"].is_null() || matches!(kind, "error" | "response.failed");
        self.terminal |= !stream
            || reason.is_some()
            || matches!(
                kind,
                "response.completed" | "response.incomplete" | "message_stop"
            );
        let response = if v["response"].is_object() {
            &v["response"]
        } else {
            v
        };
        if !stream
            || reason.is_some()
            || matches!(
                kind,
                "message_delta" | "response.completed" | "response.incomplete"
            )
        {
            self.row.finish = if matches!(reason, Some("length"))
                || kind == "response.incomplete"
                || response["status"] == "incomplete"
                || v["delta"]["stop_reason"] == "max_tokens"
                || v["stop_reason"] == "max_tokens"
            {
                "length"
            } else if reason == Some("tool_calls")
                || v["stop_reason"] == "tool_use"
                || v["delta"]["stop_reason"] == "tool_use"
                || response["output"]
                    .as_array()
                    .is_some_and(|items| items.iter().any(|item| item["type"] == "function_call"))
            {
                "tool_calls"
            } else {
                "stop"
            }
            .into();
        }
        let usage = &response["usage"];
        let n = |key: &str| usage[key].as_u64().unwrap_or_default();
        if usage.is_object() {
            let (prompt, cached, tokens) = match self.row.protocol.as_str() {
                "messages" => {
                    let cache = n("cache_read_input_tokens");
                    (
                        n("input_tokens")
                            .saturating_add(cache)
                            .saturating_add(n("cache_creation_input_tokens")),
                        cache,
                        n("output_tokens"),
                    )
                }
                "responses" => (
                    n("input_tokens"),
                    usage["input_tokens_details"]["cached_tokens"]
                        .as_u64()
                        .unwrap_or_default(),
                    n("output_tokens"),
                ),
                _ => (
                    n("prompt_tokens"),
                    usage["prompt_tokens_details"]["cached_tokens"]
                        .as_u64()
                        .unwrap_or_default(),
                    n("completion_tokens"),
                ),
            };
            self.row.prompt = prompt;
            self.row.cached = cached.min(prompt);
            self.row.tokens = tokens;
        }
        let nonempty = |v: &Value| v.as_str().is_some_and(|s| !s.is_empty());
        let content = match kind {
            "content_block_delta" => ["text", "thinking", "partial_json"]
                .iter()
                .any(|k| nonempty(&v["delta"][k])),
            k if k.starts_with("response.") && k.ends_with(".delta") => nonempty(&v["delta"]),
            _ => {
                nonempty(&choice["text"])
                    || nonempty(&choice["delta"]["content"])
                    || nonempty(&choice["delta"]["reasoning_content"])
                    || nonempty(&choice["delta"]["tool_calls"][0]["function"]["arguments"])
            }
        };
        if stream && content {
            self.last = (self.started.elapsed().as_micros() as u64).max(1);
            if self.row.first_us == 0 {
                self.row.first_us = self.last;
                if let Some(t) = &self.totals {
                    t.lock().unwrap().first_token_at.get_or_insert_with(now);
                }
                self.history.lock().unwrap().active = Some(("decode", self.row.source.clone()));
            }
        }
    }
    pub fn final_event(&self) -> bool {
        self.terminal && matches!(self.row.protocol.as_str(), "responses" | "messages")
    }
    pub fn complete(&mut self, status: u16) {
        self.row.status = if status >= 400 {
            status
        } else if self.failed || !self.terminal {
            502
        } else {
            status
        };
        if self.row.status >= 400 {
            self.row.finish = if status == 499 { "cancelled" } else { "error" }.into()
        }
    }
}
impl Drop for Meter {
    fn drop(&mut self) {
        if self.row.status >= 400 && self.row.status != 499 {
            self.row.finish = "error".into()
        }
        self.row.at = now();
        self.row.elapsed_ms = self.started.elapsed().as_millis() as u64;
        self.row.decode_us = self.last.saturating_sub(self.row.first_us);
        if let Some(totals) = &self.totals {
            let mut t = totals.lock().unwrap();
            t.last_response_at = Some(self.row.at);
            t.calls += 1;
            t.elapsed_ms += self.row.elapsed_ms;
            if self.row.status >= 400 {
                t.failed += 1
            } else {
                t.prompt += self.row.prompt;
                t.cached += self.row.cached;
                t.tokens += self.row.tokens;
            }
        }
        let mut h = self.history.lock().unwrap();
        h.active = None;
        h.push(std::mem::take(&mut self.row))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn normalize_protocols_and_reject_broken_streams() {
        let file = std::env::temp_dir().join(format!("fastllm-hub-{}.json", uuid::Uuid::new_v4()));
        let history = Arc::new(Mutex::new(History::load(file.clone())));
        let totals = Totals::default();
        let route = Traffic {
            totals: Some(totals.clone()),
            history: history.clone(),
            model: "fastq4".into(),
            source: "api".into(),
            context: 4096,
        };
        for (api, events) in [
            (
                "chat/completions",
                vec![
                    json!({"choices":[{"delta":{"content":"private"}}]}),
                    json!({"choices":[{"finish_reason":"length"}]}),
                    json!({"choices":[],"usage":{"prompt_tokens":42,"completion_tokens":12,"prompt_tokens_details":{"cached_tokens":8}}}),
                ],
            ),
            (
                "messages",
                vec![
                    json!({"type":"content_block_delta","delta":{"text":"private"}}),
                    json!({"type":"message_delta","delta":{"stop_reason":"max_tokens"},"usage":{"input_tokens":34,"cache_read_input_tokens":8,"output_tokens":12}}),
                    json!({"type":"message_stop"}),
                ],
            ),
            (
                "responses",
                vec![
                    json!({"type":"response.output_text.delta","delta":"private"}),
                    json!({"type":"response.incomplete","response":{"usage":{"input_tokens":42,"output_tokens":12,"input_tokens_details":{"cached_tokens":8}}}}),
                ],
            ),
        ] {
            let mut meter = route.begin(api, true);
            meter.observe(&json!({"choices":[{"delta":{"role":"assistant"}}]}), true);
            assert_eq!(meter.row.first_us, 0);
            for e in events {
                meter.observe(&e, true)
            }
            meter.complete(200);
            assert_eq!(meter.row.finish, "length");
            assert_eq!(meter.row.status, 200);
            assert!(meter.row.first_us > 0);
            assert_eq!(
                (meter.row.prompt, meter.row.cached, meter.row.tokens),
                (42, 8, 12)
            );
        }
        {
            let mut m = route.begin("responses", true);
            m.observe(&json!({"type":"response.created"}), true);
            m.complete(200);
            assert_eq!(m.row.status, 502);
        }
        let mut h = history.lock().unwrap();
        assert!(h.view(None)["phase"].is_null());
        assert_eq!(h.samples.len(), 4);
        let t = totals.lock().unwrap();
        assert_eq!(
            (t.calls, t.failed, t.prompt, t.cached, t.tokens),
            (4, 1, 126, 24, 36)
        );
        assert!(!fs::read_to_string(&file).unwrap().contains("private"));
        fs::remove_file(file).unwrap();
    }
    #[test]
    fn legacy_history() {
        let s:Sample=serde_json::from_value(json!({"at":1,"model":"fastq4","prompt":12,"cached":2,"tokens":3,"first_us":10,"decode_us":20,"elapsed_ms":1,"finish":"stop"})).unwrap();
        assert_eq!(s.source, "chat");
        assert_eq!(s.status, 200);
        assert_eq!(s.context, None);
    }
    #[test]
    fn bounded_content_free_history() {
        let path = std::env::temp_dir().join(format!("fastllm-hub-{}.json", uuid::Uuid::new_v4()));
        let mut h = History::load(path.clone());
        let mut out = Output {
            first_us: 12500,
            last_us: 92100,
            prompt: 42,
            cached: 8,
            tokens: 17,
            elapsed: 98,
            text: "private message".into(),
            finish: "cancelled".into(),
            ..Default::default()
        };
        h.record("fastq4".into(), "chat".into(), 16384, &out);
        assert_eq!(h.samples.pop_back().unwrap().status, 499);
        out.finish = "stop".into();
        h.record("fastq4".into(), "chat".into(), 16384, &out);
        assert!(h.saved);
        let mut loaded = History::load(path.clone());
        let v = loaded.view(None);
        assert_eq!(v["samples"][0]["decode_us"], 79600);
        assert_eq!(v["samples"][0]["cached"], 8);
        assert!(!fs::read_to_string(&path).unwrap().contains("private"));
        loaded.trim(now() + DAY + 1);
        assert!(loaded.samples.is_empty());
        fs::remove_file(path).unwrap();
    }
}
