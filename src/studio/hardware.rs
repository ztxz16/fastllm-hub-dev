//! Collect coarse node counters away from the inference and control threads.
use super::hidden;
use serde_json::{json, Value};
use std::{
    fs,
    process::Command,
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

#[derive(Default)]
pub struct Probe {
    last: Option<Instant>,
    sample: Value,
    cpu: Option<(u64, u64)>,
    worker: Option<JoinHandle<Value>>,
}
impl Probe {
    pub fn view(&mut self) -> Value {
        if self.worker.as_ref().is_some_and(|w| w.is_finished()) {
            self.sample = self.worker.take().unwrap().join().unwrap_or_default()
        }
        if self.worker.is_none()
            && self
                .last
                .is_none_or(|t| t.elapsed() >= Duration::from_secs(2))
        {
            let current = cpu_times();
            let cpu = current.zip(self.cpu).and_then(|((t, i), (pt, pi))| {
                let elapsed = t.saturating_sub(pt);
                (elapsed > 0).then(|| {
                    100.0 * (elapsed.saturating_sub(i.saturating_sub(pi))) as f64 / elapsed as f64
                })
            });
            self.cpu = current;
            self.last = Some(Instant::now());
            self.worker = Some(thread::spawn(move || {
                let mem = fs::read_to_string("/proc/meminfo").unwrap_or_default();
                let value = |field: &str| {
                    mem.lines()
                        .find_map(|s| {
                            s.strip_prefix(field)?
                                .split_whitespace()
                                .next()?
                                .parse::<u64>()
                                .ok()
                        })
                        .map(|v| v / 1024)
                };
                let total = value("MemTotal:");
                let used = total
                    .zip(value("MemAvailable:"))
                    .map(|(t, a)| t.saturating_sub(a));
                let mut cmd = Command::new("nvidia-smi");
                hidden(&mut cmd);
                let query="--query-gpu=index,name,utilization.gpu,memory.used,memory.total,power.draw,temperature.gpu,compute_cap,driver_version";
                let visible = std::env::var("CUDA_VISIBLE_DEVICES").ok();
                let gpus = cmd
                    .args([query, "--format=csv,noheader,nounits"])
                    .output()
                    .ok()
                    .filter(|o| o.status.success())
                    .map(|o| parse_gpu(&String::from_utf8_lossy(&o.stdout), visible.as_deref()))
                    .unwrap_or_default();
                json!({"at":super::metrics::now(),"cpu":cpu,"total":total,"used":used,"gpus":gpus})
            }));
        }
        self.sample.clone()
    }
}
fn cpu_times() -> Option<(u64, u64)> {
    let s = fs::read_to_string("/proc/stat").ok()?;
    let a: Vec<u64> = s
        .lines()
        .next()?
        .strip_prefix("cpu ")?
        .split_whitespace()
        .take(8)
        .map(str::parse)
        .collect::<Result<_, _>>()
        .ok()?;
    Some((a.iter().sum(), a.get(3)? + a.get(4)?))
}
fn parse_gpu(s: &str, visible: Option<&str>) -> Vec<Value> {
    let num = |s: &str| s.parse::<f64>().ok().filter(|v| v.is_finite() && *v >= 0.);
    s.lines()
        .filter_map(|line| {
            let fields: Vec<_> = line.split(',').map(str::trim).collect();
            let [index, name, util, used, total, power, temp, more @ ..] = fields.as_slice() else {
                return None;
            };
            if visible.is_some_and(|ids| !ids.split(',').any(|id| id.trim() == *index)) {
                return None;
            }
            Some(json!({
                "sm":more.first().and_then(|s|num(s)).map(|s|(10.0*s).round() as u16),"driver":more.get(1),"index":index,"name":name,"util":num(util),"used":num(used),
                "total":num(total),"power":num(power),"temp":num(temp)
            }))
        })
        .collect()
}
pub fn kv_capacity(log: &str) -> Option<Value> {
    let line = log
        .lines()
        .find_map(|s| s.split_once("startup KV capacity: ").map(|p| p.1))?;
    let (tokens, rest) = line.split_once(" tokens,")?;
    let (page, rest) = rest.split_once("page size ")?.1.split_once(", ")?;
    let mib = rest.split_once(" MiB")?.0.parse::<f64>().ok()?;
    Some(
        json!({"capacity":tokens.parse::<u64>().ok()?,"page_size":page.parse::<u64>().ok()?,"allocated_mib":mib,"used_tokens":null}),
    )
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn visible_devices_and_missing_measurements() {
        let list = parse_gpu(
            "1, hidden, 90, 22, 99, 88.4, 67\n7, RTX, 2, 24000, 73000, [N/A], 34",
            Some("7"),
        );
        assert_eq!(list.len(), 1);
        assert_eq!(list[0]["used"].as_f64(), Some(24000.));
        assert!(list[0]["power"].is_null());
        let kv=kv_capacity("[fastq4] startup KV capacity: 16384 tokens, 1 fixed linear slots, page size 128, 403.80 MiB CUDA storage.").unwrap();
        assert_eq!(kv["capacity"], 16384);
        assert_eq!(kv["page_size"], 128);
        assert!(kv["used_tokens"].is_null());
        assert!(kv_capacity("unknown").is_none());
    }
}
