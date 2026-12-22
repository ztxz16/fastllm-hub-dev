//! Timing starts next to the engine, independent of browser polling and SSH latency.
use super::engine::Output;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::VecDeque,
    fs,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

const LIMIT: usize = 512;
const DAY: u64 = 86_400_000;
pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
#[derive(Serialize, Deserialize)]
pub struct Sample {
    at: u64,
    model: String,
    prompt: u64,
    cached: u64,
    tokens: u64,
    first_us: u64,
    decode_us: u64,
    elapsed_ms: u64,
    finish: String,
}
impl Sample {
    fn from_output(model: String, out: &Output) -> Option<Self> {
        if out.error.is_some()
            || !matches!(out.finish.as_str(), "stop" | "length")
            || out.tokens == 0
            || out.prompt == 0
            || out.first_us == 0
        {
            return None;
        }
        Some(Self {
            at: now(),
            model,
            prompt: out.prompt,
            cached: out.cached.min(out.prompt),
            tokens: out.tokens,
            first_us: out.first_us,
            decode_us: out.last_us.saturating_sub(out.first_us),
            elapsed_ms: out.elapsed,
            finish: out.finish.clone(),
        })
    }
}
pub struct History {
    file: PathBuf,
    samples: VecDeque<Sample>,
    saved: bool,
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
    pub fn record(&mut self, model: String, out: &Output) {
        let Some(sample) = Sample::from_output(model, out) else {
            return;
        };
        let at = sample.at;
        self.samples.push_back(sample);
        self.trim(at);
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
        json!({"at":at,"samples":self.samples,"phase":live,"saved":self.saved})
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
        h.record("fastq4".into(), &out);
        assert!(h.samples.is_empty());
        out.finish = "stop".into();
        h.record("fastq4".into(), &out);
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
