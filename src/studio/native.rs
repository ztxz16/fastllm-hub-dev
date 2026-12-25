//! Native v1 probes stay on the launched loopback port. Never follow an
//! engine-supplied URL or block the Studio control loop on inference.
use super::{engine::client, err, metrics::now};
use crate::catalog::Result;
use serde::Deserialize;
use serde_json::Value;
use std::{
    io::Read,
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

pub use crate::protocol::ROUTES;

#[derive(Deserialize)]
pub struct Capabilities {
    schema: u32,
    pub engine: String,
    pub(super) model: String,
    pub instance: String,
    pub(super) context: u32,
    pub max_concurrent_requests: u32,
    pub prefix_cache: bool,
    pub protocols: Vec<String>,
    #[serde(default)]
    pub image_input: bool,
    stream: bool,
    metrics: String,
    metrics_schema: u32,
}

fn read(port: u16, path: &str) -> Result<(u16, Vec<u8>)> {
    let mut reply = client(2)
        .get(format!("http://127.0.0.1:{port}{path}"))
        .config()
        .max_redirects(0)
        .http_status_as_error(false)
        .build()
        .call()
        .map_err(err)?;
    let status = reply.status().as_u16();
    let mut data = Vec::new();
    reply
        .body_mut()
        .as_reader()
        .take(65537)
        .read_to_end(&mut data)
        .map_err(err)?;
    if data.len() > 65536 {
        return Err("引擎状态超过 64 KiB".into());
    }
    Ok((status, data))
}

impl Capabilities {
    pub fn discover(port: u16, engine: &str, model: &str, context: u32) -> Result<Option<Self>> {
        let (status, data) = read(port, "/v1/capabilities")?;
        if engine == "fastq4" && matches!(status, 400 | 404) {
            return Ok(None);
        }
        if status != 200 {
            return Err(format!("读取引擎能力失败，HTTP {status}"));
        }
        let caps = Self::decode(&data)?;
        if caps.engine != engine || caps.model != model || caps.context != context {
            return Err("引擎标识或上下文与启动参数不符".into());
        }
        Ok(Some(caps))
    }
    pub(super) fn attach(port: u16) -> Result<Self> {
        let (status, data) = read(port, "/v1/capabilities")?;
        if status != 200 {
            return Err("需要提供 Engine API v1 的本机服务".into());
        }
        Self::decode(&data)
    }
    fn decode(data: &[u8]) -> Result<Self> {
        let mut caps: Self = serde_json::from_slice(data).map_err(err)?;
        if caps.schema != 1
            || caps.metrics_schema != 1
            || caps.metrics != "/metrics"
            || [&caps.engine, &caps.model, &caps.instance]
                .into_iter()
                .any(|v| v.trim().is_empty() || v.len() > 256 || v.chars().any(char::is_control))
            || caps.context == 0
            || caps.max_concurrent_requests == 0
            || !(caps.stream && caps.protocols.iter().any(|p| p == "chat/completions")
                || caps.protocols == [crate::protocol::IMAGE_ROUTE] && !caps.image_input)
        {
            return Err("引擎能力与启动参数或 FastLLM Hub v1 协议不匹配".into());
        }
        if caps
            .protocols
            .iter()
            .enumerate()
            .any(|(i, p)| p.is_empty() || caps.protocols[..i].contains(p))
        {
            return Err("引擎声明了空协议或重复协议".into());
        }
        caps.protocols.retain(|p| crate::protocol::known(p));
        Ok(caps)
    }
}

pub(super) fn valid(v: &Value, c: &Capabilities) -> bool {
    let fields = [
        (
            "requests",
            "active started succeeded failed rejected queued",
        ),
        ("tokens", "input cached output"),
        ("kv", "capacity_tokens active_tokens retained_tokens"),
        ("speculative", "proposed accepted"),
        ("graph", "batch_replays prefill_rows"),
        ("batch", "last_decode"),
        ("expert_cache", "hits lookups"),
        ("last", "first_us decode_us output"),
    ];
    if v["schema"] != 1
        || v["engine"] != c.engine
        || v["model"] != c.model
        || v["instance"] != c.instance
        || !v["speculative"]["method"].is_string()
        || !fields.iter().all(|&(group, names)| {
            names.split_whitespace().all(|name| {
                let nullable = name == "queued" || !matches!(group, "requests" | "tokens");
                v[group]
                    .get(name)
                    .is_some_and(|n| n.is_u64() || (nullable && n.is_null()))
            })
        })
    {
        return false;
    }
    let pair = |group: &str, n: &str, d: &str| match (v[group][n].as_u64(), v[group][d].as_u64()) {
        (Some(a), Some(b)) => a <= b,
        (None, None) => true,
        _ => false,
    };
    let r = &v["requests"];
    let count = |key: &str| r[key].as_u64().unwrap_or(0);
    count("active") <= u64::from(c.max_concurrent_requests)
        && count("active")
            .checked_add(count("succeeded"))
            .and_then(|x| x.checked_add(count("failed")))
            == Some(count("started"))
        && v["tokens"]["cached"].as_u64() <= v["tokens"]["input"].as_u64()
        && pair("speculative", "accepted", "proposed")
        && pair("expert_cache", "hits", "lookups")
        && v["speculative"]["method"]
            .as_str()
            .is_some_and(|m| !m.is_empty())
}

#[derive(Default)]
pub struct Probe {
    started: Option<Instant>,
    sample: Option<(Instant, u64, Value)>,
    available: Vec<(&'static str, &'static str)>,
    worker: Option<JoinHandle<Option<(Instant, u64, Value)>>>,
}
impl Probe {
    fn fetch(port: u16) -> Option<(Instant, u64, Value)> {
        let (status, data) = read(port, "/metrics").ok()?;
        if status != 200 {
            return None;
        }
        Some((Instant::now(), now(), serde_json::from_slice(&data).ok()?))
    }
    pub fn initial(port: u16, caps: Option<&Capabilities>) -> Self {
        let sample = caps.and_then(|c| Self::fetch(port).filter(|(_, _, v)| valid(v, c)));
        let mut probe = Self {
            sample,
            ..Default::default()
        };
        probe.observe_support();
        probe
    }
    fn observe_support(&mut self) {
        if let Some((_, _, v)) = &self.sample {
            for field in [
                ("kv", "capacity_tokens"),
                ("kv", "active_tokens"),
                ("speculative", "proposed"),
            ] {
                if v[field.0][field.1].is_u64() && !self.available.contains(&field) {
                    self.available.push(field);
                }
            }
        }
    }
    pub fn supports(&self, group: &str, key: &str) -> bool {
        self.available.contains(&(group, key))
    }
    pub fn current(&self) -> Option<&Value> {
        self.sample
            .as_ref()
            .filter(|(t, _, _)| t.elapsed() < Duration::from_secs(5))
            .map(|(_, _, v)| v)
    }
    pub fn refresh(&mut self, port: u16, caps: &Capabilities) -> Option<u64> {
        if self.worker.as_ref().is_some_and(|w| w.is_finished()) {
            self.sample = self
                .worker
                .take()?
                .join()
                .ok()
                .flatten()
                .filter(|(_, _, v)| valid(v, caps));
            self.observe_support();
        }
        if self.worker.is_none()
            && self
                .started
                .is_none_or(|t| t.elapsed() >= Duration::from_millis(750))
        {
            self.started = Some(Instant::now());
            self.worker = Some(thread::spawn(move || Self::fetch(port)));
        }
        self.current()
            .and_then(|_| self.sample.as_ref().map(|(_, at, _)| *at))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn profile() -> Capabilities {
        serde_json::from_value(json!({
            "schema":1, "engine":"fastnano", "model":"nano", "instance":"a", "context":4096,
            "max_concurrent_requests":1, "prefix_cache":true, "protocols":["chat/completions"],
            "stream":true, "metrics":"/metrics", "metrics_schema":1
        }))
        .unwrap()
    }
    fn sample() -> Value {
        json!({
            "schema":1,"engine":"fastnano","model":"nano","instance":"a",
            "requests":{"started":1,"active":1,"succeeded":0,"failed":0,"rejected":0,"queued":null},
            "tokens":{"input":0,"cached":0,"output":0},
            "kv":{"capacity_tokens":4096,"active_tokens":18,"retained_tokens":0},
            "speculative":{"method":"mtp","proposed":2,"accepted":1},
            "graph":{"batch_replays":null,"prefill_rows":null},
            "batch":{"last_decode":1},"expert_cache":{"hits":null,"lookups":null},
            "last":{"first_us":null,"decode_us":null,"output":null}
        })
    }
    #[test]
    fn metrics_reject_mixed_instances_and_inconsistent_totals() {
        let c = profile();
        assert!(valid(&sample(), &c));
        for (path, bad) in [
            ("/instance", json!("b")),
            ("/schema", json!(2)),
            ("/engine", json!("fastq4")),
            ("/model", json!("other")),
            ("/requests/active", json!(2)),
            ("/requests/started", json!(0)),
            ("/tokens/cached", json!(1)),
            ("/tokens/output", Value::Null),
            ("/kv/active_tokens", json!(-1)),
            ("/speculative/accepted", json!(3)),
            ("/speculative/proposed", Value::Null),
            ("/batch", json!({})),
        ] {
            let mut v = sample();
            *v.pointer_mut(path).unwrap() = bad;
            assert!(!valid(&v, &c), "{path}");
        }
    }
    #[test]
    fn stale_snapshot_expires_but_capability_remains() {
        let mut p = Probe {
            sample: Some((Instant::now() - Duration::from_secs(6), 1, sample())),
            ..Default::default()
        };
        p.observe_support();
        assert!(p.current().is_none());
        assert!(p.supports("kv", "active_tokens"));
        assert!(!p.supports("graph", "prefill_rows"));
    }
}
