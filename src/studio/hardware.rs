//! Collect coarse node counters away from the inference and control threads.
use super::planner;
mod fabric;
use serde_json::{json, Value};
#[cfg(not(windows))]
use std::fs;
use std::{
    process::Command,
    sync::OnceLock,
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

#[derive(Default)]
pub struct Probe {
    last: Option<Instant>,
    sample: Value,
    cpu: Option<(u64, u64)>,
    worker: Option<JoinHandle<(Value, fabric::Fabric)>>,
    fabric: fabric::Fabric,
}
impl Probe {
    pub fn view(&mut self) -> Value {
        if self.worker.as_ref().is_some_and(|w| w.is_finished()) {
            (self.sample, self.fabric) = self.worker.take().unwrap().join().unwrap_or_default()
        }
        if self.worker.is_none()
            && self
                .last
                .is_none_or(|t| t.elapsed() >= Duration::from_secs(2))
        {
            let current = cpu_times();
            let cpu = current
                .zip(self.cpu)
                .and_then(|(now, last)| load(now, last));
            self.cpu = current;
            self.last = Some(Instant::now());
            let mut fabric = std::mem::take(&mut self.fabric);
            self.worker = Some(thread::spawn(move || {
                let (total, used) = memory();
                static HOST: OnceLock<(Option<String>, Option<String>)> = OnceLock::new();
                let (processor, board) = HOST.get_or_init(host);
                let threads = thread::available_parallelism().ok().map(|n| n.get());
                let mask = std::env::var_os("CUDA_VISIBLE_DEVICES");
                let visible = mask.as_ref().map(|s| s.to_str().unwrap_or(""));
                let result = read_gpu();
                let mut gpus = result
                    .as_deref()
                    .map(|s| parse_gpu(s, visible))
                    .unwrap_or_default();
                let at = super::metrics::now();
                let links = fabric.sample(&mut gpus);
                (
                    json!({"at":at,"cpu":cpu,"total":total,"used":used,"gpus":gpus,"links":links,
                    "processor":processor,"threads":threads,"board":board,"arch":std::env::consts::ARCH,
                    "gpu_available":result.is_ok()}),
                    fabric,
                )
            }));
        }
        self.sample.clone()
    }
}

fn read_gpu() -> Result<String, String> {
    const BASIC: &str = "--query-gpu=index,name,utilization.gpu,memory.used,memory.total,power.draw,temperature.gpu,compute_cap,driver_version,uuid";
    const EXTRA: &str = ",clocks.current.graphics,power.limit,fan.speed,pci.bus_id,pcie.link.gen.current,pcie.link.width.current,pcie.link.gen.max,pcie.link.width.max";
    static FIELDS: OnceLock<&str> = OnceLock::new();
    let read = |fields: &str| {
        planner::run(
            Command::new("nvidia-smi")
                .arg(format!("{BASIC}{fields}"))
                .arg("--format=csv,noheader,nounits"),
            None,
        )
    };
    if let Some(fields) = FIELDS.get() {
        return read(fields);
    }
    // Older drivers can reject an optional field. Cache the first working query.
    let start = Instant::now();
    let mut result = read(EXTRA);
    if result.is_ok() {
        let _ = FIELDS.set(EXTRA);
    } else if start.elapsed() < Duration::from_secs(2) {
        result = read("");
        if result.is_ok() {
            let _ = FIELDS.set("");
        }
    }
    result
}

fn load((total, idle): (u64, u64), (before, idle_before): (u64, u64)) -> Option<f64> {
    let elapsed = total.checked_sub(before)?;
    let busy = elapsed.checked_sub(idle.checked_sub(idle_before)?)?;
    (elapsed > 0).then(|| 100.0 * busy as f64 / elapsed as f64)
}

#[cfg(windows)]
fn cpu_times() -> Option<(u64, u64)> {
    use windows_sys::Win32::{Foundation::FILETIME, System::Threading::GetSystemTimes};
    let mut idle = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    // GetSystemTimes includes idle time in the kernel counter.
    if unsafe { GetSystemTimes(&mut idle, &mut kernel, &mut user) } == 0 {
        return None;
    }
    let ticks = |t: FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
    Some((ticks(kernel) + ticks(user), ticks(idle)))
}

#[cfg(windows)]
fn memory() -> (Option<u64>, Option<u64>) {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut s = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as _,
        ..Default::default()
    };
    if unsafe { GlobalMemoryStatusEx(&mut s) } == 0 {
        return (None, None);
    }
    (
        Some(s.ullTotalPhys >> 20),
        Some((s.ullTotalPhys - s.ullAvailPhys) >> 20),
    )
}

fn hardware_name(value: &str) -> Option<String> {
    let s = value.trim();
    (!s.is_empty()
        && !matches!(
            s.to_ascii_lowercase().as_str(),
            "default string" | "to be filled by o.e.m." | "unknown" | "not specified"
        ))
    .then(|| s.chars().take(160).collect())
}

#[cfg(windows)]
fn host() -> (Option<String>, Option<String>) {
    use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ};
    let read = |path: &str, key: &str| {
        let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<_>>();
        let mut buf = [0u16; 256];
        let mut bytes = std::mem::size_of_val(&buf) as u32;
        // Only query the two public model names. No serial numbers or UUIDs.
        let status = unsafe {
            RegGetValueW(
                HKEY_LOCAL_MACHINE,
                wide(path).as_ptr(),
                wide(key).as_ptr(),
                RRF_RT_REG_SZ,
                std::ptr::null_mut(),
                buf.as_mut_ptr().cast(),
                &mut bytes,
            )
        };
        if status != 0 {
            return None;
        }
        hardware_name(String::from_utf16_lossy(&buf[..bytes as usize / 2]).trim_end_matches('\0'))
    };
    (
        read(
            r"HARDWARE\DESCRIPTION\System\CentralProcessor\0",
            "ProcessorNameString",
        ),
        read(r"HARDWARE\DESCRIPTION\System\BIOS", "BaseBoardProduct"),
    )
}

#[cfg(not(windows))]
fn host() -> (Option<String>, Option<String>) {
    let processor = fs::read_to_string("/proc/cpuinfo").ok().and_then(|text| {
        text.lines().find_map(|line| {
            let (field, name) = line.split_once(':')?;
            matches!(field.trim(), "model name" | "Hardware" | "Processor")
                .then(|| hardware_name(name))
                .flatten()
        })
    });
    let board = fs::read_to_string("/sys/class/dmi/id/board_name")
        .ok()
        .and_then(|s| hardware_name(&s));
    (processor, board)
}

#[cfg(not(windows))]
fn memory() -> (Option<u64>, Option<u64>) {
    let mem = fs::read_to_string("/proc/meminfo").unwrap_or_default();
    let value = |field: &str| {
        mem.lines().find_map(|s| {
            s.strip_prefix(field)?
                .split_whitespace()
                .next()?
                .parse::<u64>()
                .ok()
                .map(|v| v / 1024)
        })
    };
    let total = value("MemTotal:");
    (
        total,
        total
            .zip(value("MemAvailable:"))
            .map(|(t, a)| t.saturating_sub(a)),
    )
}

#[cfg(not(windows))]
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
    let rows: Vec<Vec<_>> = s
        .lines()
        .map(|line| line.split(',').map(str::trim).collect())
        .collect();
    let allowed = |index: &str, uuid: Option<&&str>| {
        visible.is_none_or(|ids| {
            ids.split(',').map(str::trim).any(|id| {
                id == index
                    || (id.starts_with("GPU-")
                        && uuid.is_some_and(|v| v.starts_with(id))
                        && rows
                            .iter()
                            .filter(|row| row.get(9).is_some_and(|v| v.starts_with(id)))
                            .count()
                            == 1)
            })
        })
    };
    rows.iter()
        .filter_map(|fields| {
            let [index, name, util, used, total, power, temp, more @ ..] = fields.as_slice() else {
                return None;
            };
            if !allowed(index, more.get(2)) {
                return None;
            }
            Some(json!({
                "index":index,"name":name,"util":num(util),"used":num(used),
                "sm":more.first().and_then(|s|num(s)).map(|s|(10.0*s).round() as u16),
                "driver":more.get(1),
                "total":num(total),"power":num(power),"temp":num(temp),
                "clock":more.get(3).and_then(|s|num(s)),"limit":more.get(4).and_then(|s|num(s)),
                "fan":more.get(5).and_then(|s|num(s)),
                "pci_bus":more.get(6).filter(|v| v.contains(':')),
                "pcie_gen":more.get(7).and_then(|s|num(s)),
                "pcie_width":more.get(8).and_then(|s|num(s)),
                "pcie_max_gen":more.get(9).and_then(|s|num(s)),
                "pcie_max_width":more.get(10).and_then(|s|num(s))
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
    fn telemetry_handles_missing_counters_and_private_ids() {
        assert_eq!(load((200, 75), (100, 50)), Some(75.0));
        assert_eq!(load((200, 75), (200, 75)), None);
        assert_eq!(load((200, 75), (100, 80)), None);
        assert!(hardware_name("To be filled by O.E.M.\n").is_none());
        let s = "4, RTX, 23, 1, 12, 32.4, 51, 12.0, 620, GPU-1234, 1905, 350, [N/A]";
        let list = parse_gpu(s, Some("GPU-123"));
        assert_eq!(list[0]["clock"], 1905.0);
        assert_eq!(list[0]["limit"], 350.0);
        assert!(list[0]["fan"].is_null());
        assert!(!list[0].to_string().contains("GPU-1234"));
        assert!(parse_gpu(s, Some("0")).is_empty());
        let pair = format!("{s}\n7, RTX, 7, 8, 12, 33, 51, 12.0, 620, GPU-1235");
        assert!(parse_gpu(&pair, Some("GPU-123")).is_empty());
        assert_eq!(parse_gpu(&pair, Some("GPU-1235"))[0]["index"], "7");
    }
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
