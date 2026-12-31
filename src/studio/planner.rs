//! Launch v1. FastLLM Hub owns the device list, available memory and process lifetime.
//! The engine owns weight inspection, placement, arithmetic and native flags.
use super::{err, hidden, ChildGuard, Model};
use crate::catalog::Result;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    env,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Intent {
    pub id: String,
    #[serde(default)]
    options: Options,
    // A single-card benchmark must not be silently moved to two GPUs.
    #[serde(default)]
    pub(super) single: bool,
}
#[derive(Default, PartialEq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
struct Options {
    engine: Option<String>,
    devices: Vec<u32>,
    gpu_mib: u32,
    host_mib: u32,
    profile: Option<String>,
    context: u32,
    concurrency: u32,
    prefix_cache: Option<String>,
    vision: Option<String>,
    speculative: Option<String>,
    draft_tokens: u32,
    threshold: Option<String>,
    memory: Option<String>,
    kv: Option<String>,
    offload: Option<String>,
    precision: Option<String>,
    parallel: Option<String>,
    resident: u32,
    chunk: u32,
    threads: u32,
    engram: Option<String>,
}
pub(super) fn same_options(a: &Value, b: &Value) -> bool {
    fn overrides(v: &Value) -> Option<Options> {
        let mut obj = v.as_object()?.clone();
        obj.retain(|_, v| v != "auto");
        serde_json::from_value(Value::Object(obj)).ok()
    }
    matches!((overrides(a),overrides(b)), (Some(a),Some(b)) if a == b)
}
#[derive(Clone)]
pub(super) struct Selected {
    pub mapped_bytes: u64,
    pub options: Value,
    pub input: Value,
    pub plan: Value,
    pub devices: String,
    pub visible: String,
    reserved: Reservations,
}

impl Selected {
    // Only retry a failed automatic single-GPU placement. Keep the original
    // device, checkpoint, and all non-placement choices from the preview.
    pub fn retry_after_oom(
        &mut self,
        message: &str,
        program: &Path,
        kind: &str,
        model: &Path,
        draft: Option<&Path>,
    ) -> Option<()> {
        if !self.can_rebudget(message) {
            return None;
        }
        let (cards, host) = self.reserved.resources(None).ok()?;
        let gpu = cards
            .iter()
            .find(|g| g.uuid == self.visible && self.input["sm"] == g.sm)?;
        self.rebudget(gpu.available(), host, |input| {
            probe(program, kind, Some((model, input, draft)))
        })
    }

    fn can_rebudget(&self, message: &str) -> bool {
        if self.input["cards"] != 1
            || self.input["budget_locked"] != 0
            || self.plan["mode"] != "hybrid"
        {
            return false;
        }
        let message = message.to_ascii_lowercase();
        message.contains("expert budget exceeds free vram")
            || (message.contains("out of memory")
                && (message.contains("cudamalloc(")
                    || message.contains("cuda out of memory")
                    || message.contains("cuda error: out of memory")))
    }

    fn rebudget(
        &mut self,
        gpu: u32,
        host: u32,
        inspect: impl FnOnce(&Value) -> Result<Value>,
    ) -> Option<()> {
        let estimate = &self.plan["estimate_mib"];
        let cache = estimate["expert_cache"].as_u64().filter(|&m| m > 0)?;
        // Leave a quarter of the expert cache on the host. A locked retry
        // cannot grow back into the reserve or trigger a second retry.
        let limit = estimate["peak"]
            .as_u64()?
            .checked_sub(cache.div_ceil(4))?
            .min(gpu as u64);
        let mut input = self.input.clone();
        input.as_object_mut()?.remove("candidate");
        input["budget_locked"] = json!(1);
        input["gpu_mib"] = json!(limit);
        input["host_mib"] = json!(input["host_mib"].as_u64()?.min(host as u64));
        let view = inspect(&input).ok()?;
        let choices = view["plans"].as_array()?;
        if choices.len() > 3 {
            return None;
        }
        let mut expected = self.plan.clone();
        let index = choices.iter().position(|p| {
            expected["estimate_mib"] = p["estimate_mib"].clone();
            *p == expected
                && consistent(p, &input)
                && p["estimate_mib"]["expert_cache"]
                    .as_u64()
                    .is_some_and(|n| n < cache)
        })?;
        input["candidate"] = json!(index);
        self.input = input;
        self.plan = choices[index].clone();
        Some(())
    }
}
#[derive(Clone, Serialize, Debug)]
pub(super) struct Gpu {
    pub(super) id: u32,
    pub(super) name: String,
    pub(super) sm: u32,
    pub(super) total: u32,
    free: u32,
    reclaim: u32,
    #[serde(skip)]
    pub(super) uuid: String,
}
pub(super) fn supports_sm(desc: &Value, sm: u32) -> bool {
    desc["sm"] == 0
        || desc["sm"] == sm
        || desc["supported_sms"]
            .as_array()
            .is_some_and(|targets| targets.iter().any(|v| v == sm))
}
impl Gpu {
    fn supported_by(&self, desc: &Value) -> bool {
        supports_sm(desc, self.sm)
    }
    pub(super) fn available(&self) -> u32 {
        (self.free + self.reclaim)
            .saturating_sub(1024)
            .min(self.budget_ceiling())
    }
    pub(super) fn budget_ceiling(&self) -> u32 {
        self.total * 9 / 10
    }
}

pub(super) fn gpus(
    rows: &str,
    apps: &str,
    pid: Option<u32>,
    visible: Option<&str>,
) -> Result<Vec<Gpu>> {
    let mut v = Vec::new();
    for line in rows.lines() {
        let a: Vec<_> = line.split(',').map(str::trim).collect();
        let [id, uuid, name, total, free, sm] = a.as_slice() else {
            continue;
        };
        let (Ok(id), Ok(total), Ok(free), Ok(sm)) = (
            id.parse(),
            total.parse::<u32>(),
            free.parse::<u32>(),
            sm.replace('.', "").parse(),
        ) else {
            continue;
        };
        let reclaim = apps
            .lines()
            .find_map(|line| {
                let mut p = line.split(',').map(str::trim);
                (p.next()? == *uuid && p.next()?.parse::<u32>().ok()? == pid?)
                    .then(|| p.next()?.parse::<u32>().ok())?
            })
            .unwrap_or_default();
        v.push(Gpu {
            id,
            uuid: uuid.to_string(),
            name: name.to_string(),
            total,
            free,
            sm,
            reclaim,
        });
    }
    if let Some(mask) = visible {
        let mut subset = Vec::new();
        for item in mask.split(',').map(str::trim) {
            let mut matches = v.iter().filter(|g| {
                item.parse().ok() == Some(g.id)
                    || (item.starts_with("GPU-") && g.uuid.starts_with(item))
            });
            let gpu = matches
                .next()
                .ok_or("CUDA_VISIBLE_DEVICES 中的设备不可用")?;
            if matches.next().is_some() || subset.iter().any(|g: &Gpu| g.id == gpu.id) {
                return Err("GPU 标识重复或不唯一".into());
            }
            subset.push(gpu.clone());
        }
        v = subset;
    }
    v.sort_by_key(|g| std::cmp::Reverse(g.available()));
    if v.is_empty() {
        return Err("没有可用的 NVIDIA GPU，请检查 nvidia-smi".into());
    }
    Ok(v)
}
#[cfg(windows)]
fn host_memory(total: bool) -> Result<u32> {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut s = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as _,
        ..Default::default()
    };
    if unsafe { GlobalMemoryStatusEx(&mut s) } == 0 {
        return Err(err(std::io::Error::last_os_error()));
    }
    Ok(((if total {
        s.ullTotalPhys
    } else {
        s.ullAvailPhys
    }) >> 20) as u32)
}
#[cfg(not(windows))]
fn host_memory(total: bool) -> Result<u32> {
    std::fs::read_to_string("/proc/meminfo")
        .map_err(err)?
        .lines()
        .find_map(|l| {
            l.strip_prefix(if total { "MemTotal:" } else { "MemAvailable:" })?
                .split_whitespace()
                .next()?
                .parse::<u64>()
                .ok()
                .map(|x| (x / 1024).min(16777216) as u32)
        })
        .ok_or_else(|| "无法读取可用内存".into())
}

// Always drain both pipes. Engine errors and older executables can emit verbose logs.
fn collect(r: impl Read + Send + 'static) -> thread::JoinHandle<String> {
    thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = r.take(128 * 1024).read_to_end(&mut buf);
        String::from_utf8_lossy(&buf).into_owned()
    })
}
pub(super) fn run(cmd: &mut Command, input: Option<&Value>) -> Result<String> {
    hidden(cmd);
    let mut child = ChildGuard::launch(
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped()),
    )?;
    let out = collect(child.0.stdout.take().unwrap());
    let error = collect(child.0.stderr.take().unwrap());
    if let (Some(mut pipe), Some(doc)) = (child.0.stdin.take(), input) {
        writeln!(pipe, "{doc}").map_err(err)?;
    }
    let started = Instant::now();
    loop {
        if let Some(code) = child.0.try_wait().map_err(err)? {
            let data = out.join().map_err(|_| "读取启动计划失败")?;
            if code.success() {
                return Ok(data);
            }
            let reason = error.join().unwrap_or_default();
            return Err(format!(
                "规划失败 · {}",
                reason
                    .lines()
                    .rev()
                    .find(|x| !x.is_empty())
                    .unwrap_or("引擎异常退出")
                    .chars()
                    .take(240)
                    .collect::<String>()
            ));
        }
        if started.elapsed() > Duration::from_secs(12) {
            return Err("引擎规划超时".into());
        }
        thread::sleep(Duration::from_millis(10));
    }
}
/// A service can report ready before allocating weights. The driver already
/// accounts for resident pages, so deduct only its unallocated commitment.
#[derive(Clone, Default)]
pub(super) struct Reservations(pub Vec<Reservation>);
#[derive(Clone)]
pub(super) struct Reservation {
    pub pid: u32,
    pub devices: Vec<u32>,
    pub gpu_mib: u32,
    pub host_mib: u32,
}
impl Reservations {
    fn apply(&self, gpus: &mut [Gpu], apps: &str, host: &mut u32) {
        for r in &self.0 {
            *host = host.saturating_sub(r.host_mib);
            for g in gpus.iter_mut().filter(|g| r.devices.contains(&g.id)) {
                let used = apps
                    .lines()
                    .find_map(|line| {
                        let mut parts = line.split(',').map(str::trim);
                        (parts.next()? == g.uuid && parts.next()?.parse::<u32>().ok()? == r.pid)
                            .then(|| parts.next()?.parse::<u32>().ok())?
                    })
                    .unwrap_or(0);
                let outstanding = r.gpu_mib.saturating_sub(used);
                // Reclaimable pages still belong to the old text process. Count
                // them before deducting an idle media service's future peak.
                g.free = g.free.saturating_add(g.reclaim).saturating_sub(outstanding);
                g.reclaim = 0;
            }
        }
        gpus.sort_by_key(|g| std::cmp::Reverse(g.available()));
    }
    pub fn resources(&self, pid: Option<u32>) -> Result<(Vec<Gpu>, u32)> {
        let mut host = host_budget()?;
        let (mut cards, apps) = inventory(pid, !self.0.is_empty())?;
        self.apply(&mut cards, &apps, &mut host);
        Ok((cards, host))
    }
}
pub(super) fn host_budget() -> Result<u32> {
    Ok(host_memory(false)?.saturating_sub(2048))
}
pub(super) fn host_ceiling() -> Result<u32> {
    Ok(host_memory(true)?.saturating_sub(2048))
}
pub(super) fn devices(pid: Option<u32>) -> Result<Vec<Gpu>> {
    inventory(pid, false).map(|v| v.0)
}
fn inventory(pid: Option<u32>, account: bool) -> Result<(Vec<Gpu>, String)> {
    let smi = |query: &str| {
        run(
            Command::new("nvidia-smi").args([query, "--format=csv,noheader,nounits"]),
            None,
        )
    };
    let rows = smi("--query-gpu=index,uuid,name,memory.total,memory.free,compute_cap")?;
    let apps = if account || pid.is_some() {
        smi("--query-compute-apps=gpu_uuid,pid,used_gpu_memory").unwrap_or_default()
    } else {
        String::new()
    };
    let mask = env::var_os("CUDA_VISIBLE_DEVICES");
    let physical = gpus(
        &rows,
        &apps,
        pid,
        mask.as_ref().map(|s| s.to_str().unwrap_or("")),
    )?;
    Ok((physical, apps))
}
// A width is a ceiling for adaptive decoding, except that an explicit
// FastMuse width pins a graph. Keep this distinction in the resolved plan.
fn draft_mode(kind: &str, input: &Value, plan: &Value) -> &'static str {
    let width = plan["draft_tokens"].as_u64().unwrap_or(0);
    if width == 0 || plan["speculative"] == "off" {
        return "off";
    }
    if kind == "fastmuse" {
        return if input["draft_tokens"].as_u64().unwrap_or(0) > 0 {
            "fixed"
        } else {
            "dynamic"
        };
    }
    match plan["threshold"].as_str().unwrap_or("auto") {
        "0" => "fixed",
        "auto"
            if kind == "fastdsv41"
                && (plan["mode"] != "hybrid"
                    || plan["concurrency"] != 1
                    || plan["parallel"] == "pp"
                    || !(2..=7).contains(&width)) =>
        {
            "limited"
        }
        "auto" => "dynamic",
        _ => "threshold",
    }
}

pub(super) fn probe(
    program: &Path,
    kind: &str,
    request: Option<(&Path, &Value, Option<&Path>)>,
) -> Result<Value> {
    let mut cmd = super::models::engine_command(program)?;
    let raw = if let Some((path, input, draft)) = request {
        Model::set_draft(&mut cmd, kind, draft);
        run(cmd.arg("--plan-json").arg(path), Some(input))?
    } else {
        run(cmd.arg("--describe-json"), None).map_err(|e| {
            format!("无法读取 {kind} 的 Launch v1 描述，请检查运行库或引擎版本。{e}")
        })?
    };
    let mut response = raw
        .lines()
        .rev()
        .find_map(|l| {
            serde_json::from_str::<Value>(l)
                .ok()
                .filter(|v| v.is_object())
        })
        .ok_or(if request.is_none() {
            "引擎没有返回 Launch v1 描述，请尝试兼容启动"
        } else {
            "引擎未返回有效的规划数据"
        })?;
    if response["schema"] != 1 || response["engine"] != kind {
        return Err("引擎身份或规划协议不匹配".into());
    }
    // Also annotate the re-probe immediately before launch.
    if let (Some((_, input, _)), Some(plans)) = (
        request,
        response.get_mut("plans").and_then(Value::as_array_mut),
    ) {
        for plan in plans.iter_mut().filter(|p| p.is_object()) {
            plan["draft_mode"] = json!(draft_mode(kind, input, plan));
            if kind == "fastq4" {
                plan["engram"] = json!(if input["engram"] == "cpu" {
                    "cpu"
                } else {
                    "mmap"
                });
            }
        }
    }
    Ok(response)
}

#[derive(Default)]
pub(super) struct Preflight(Option<(String, thread::JoinHandle<Result<Value>>)>);

impl Preflight {
    // Only on demand. Do not hold the Studio lock while running either probe.
    pub fn check(
        &mut self,
        model: &Model,
        program: Option<&PathBuf>,
        pid: Option<u32>,
        reserved: Reservations,
    ) -> Result<Value> {
        let kind = model.kind();
        let Some(program) = program.cloned() else {
            return Ok(json!({"warning":"本机未安装匹配的引擎，请在运行管理的更新中心安装。"}));
        };
        if let Some((id, job)) = &self.0 {
            if id == &model.id && job.is_finished() {
                let outcome = self
                    .0
                    .take()
                    .unwrap()
                    .1
                    .join()
                    .map_err(|_| "环境检查异常退出")?;
                return Ok(outcome.unwrap_or_else(|e| json!({"warning":e})));
            }
            if !job.is_finished() {
                if id != &model.id {
                    return Err("另一个模型正在检查环境，请稍后重试".into());
                }
                return Ok(json!({"checking":true}));
            }
        }
        let dflash = Model::draft_key(kind).map(|_| model.draft.is_some());
        let family = model.family.clone();
        let w8a8 = model.format() == Some("w8a8");
        let kind = kind.to_owned();
        self.0 = Some((
            model.id.clone(),
            thread::spawn(move || {
                let (devices, host) = reserved.resources(pid)?;
                let program = choose_program(&program, &kind, &devices, &[], w8a8, false)?;
                let desc = describe(&program, &kind, &family)?;
                let (_, mut view) = capacity(&desc, &devices, host)?;
                view["dflash"] = json!(dflash);
                view["warning"] = Value::Null;
                Ok(view)
            }),
        ));
        Ok(json!({"checking":true}))
    }
}

// Both preflight and installation advice use the planner's order of
// compatible cards. Capacity reports omit device IDs and filesystem paths.
pub(super) fn capacity(desc: &Value, devices: &[Gpu], host: u32) -> Result<(Vec<u32>, Value)> {
    let mut budgets = Vec::new();
    let mut gpus = Vec::new();
    for g in devices.iter().filter(|g| g.supported_by(desc)) {
        let available = g.available();
        budgets.push(available);
        gpus.push(json!({"sm":g.sm, "available":available}));
    }
    if budgets.is_empty() {
        return Err(format!(
            "引擎需要 SM{}，与当前可见 GPU 不匹配。",
            desc["sm"]
        ));
    }
    let mut view = json!({"gpus":gpus, "host_mib":host});
    for field in [
        "parallel",
        "speculative",
        "precision",
        "memory",
        "kv",
        "engram",
        "limits",
    ] {
        if let Some(value) = desc.get(field) {
            view[field] = value.clone();
        }
    }
    Ok((budgets, view))
}

pub(super) fn describe(program: &Path, kind: &str, family: &str) -> Result<Value> {
    let desc = probe(program, kind, None)?;
    if desc["family"] != family {
        return Err("引擎不支持该模型架构".into());
    }
    Ok(desc)
}

struct Preview {
    view: Value,
    options: Value,
    input: Value,
    devices: Vec<Gpu>,
}

// One metadata-only comparison for the winning device layout. Keep it outside
// plans: those must still exactly match the engine's re-probe before launch.
fn compare_kvmem(input: &Value, view: &mut Value, probe: impl FnOnce(&Value) -> Result<Value>) {
    let Some(plans) = view["plans"].as_array().filter(|p| !p.is_empty()) else {
        return;
    };
    let first = &plans[0];
    if first["resident"].as_u64().unwrap_or(0) == 0 {
        return;
    }
    let mut full = input.clone();
    full["resident"] = json!(0);
    for key in ["context", "concurrency", "memory", "chunk"] {
        full[key] = first[key].clone();
    }
    // Full device KV can exceed the budget. Missing comparisons are not errors.
    let Ok(baseline) = probe(&full) else { return };
    let Some(candidates) = baseline["plans"].as_array() else {
        return;
    };
    let compare = |plan: &Value| -> Option<Value> {
        let other = candidates.iter().find(|b| {
            b["resident"] == 0
                && [
                    "context",
                    "concurrency",
                    "chunk",
                    "memory",
                    "kv",
                    "precision",
                    "parallel",
                    "speculative",
                    "draft_tokens",
                    "prefix_cache",
                    "engram",
                ]
                .iter()
                .all(|&key| b[key] == plan[key])
        })?;
        let now = &plan["estimate_mib"];
        let before = &other["estimate_mib"];
        let saved = before["kv"].as_u64()?.checked_sub(now["kv"].as_u64()?)?;
        let host = now["host"]
            .as_i64()?
            .checked_sub(before["host"].as_i64()?)?;
        Some(json!({"kv_saved_mib":saved,"host_delta_mib":host}))
    };
    let impact: Vec<_> = plans.iter().map(compare).collect();
    view["kvmem"] = json!(impact);
}

const MAX_CONTEXT: u64 = 1 << 20; // Launch v1 token limit.

// Enforce the cross-engine contract even when a separately upgraded binary
// has a different idea of which user options are negotiable.
fn consistent(p: &Value, input: &Value) -> bool {
    let valid_number =
        |k: &str, min: u64, max: u64| p[k].as_u64().is_some_and(|x| (min..=max).contains(&x));
    let fits = |field: &str, budget: &str| {
        p["estimate_mib"][field]
            .as_u64()
            .is_some_and(|n| n <= input[budget].as_u64().unwrap_or_default())
    };
    valid_number("context", 2048, MAX_CONTEXT)
        && valid_number("concurrency", 1, 128)
        && valid_number("chunk", 64, 131072)
        && valid_number("draft_tokens", 0, 8)
        && matches!(p["mode"].as_str(), Some("gpu" | "hybrid"))
        && p["prefix_cache"].is_boolean()
        && fits("peak", "gpu_mib")
        && fits("host", "host_mib")
        && (input["offload"] != "deny" || p["mode"] == "gpu")
        && (input["cards"] == 1 && p["parallel"] == "single"
            || input["cards"] == 2 && matches!(p["parallel"].as_str(), Some("pp" | "tp")))
        && match input["prefix_cache"].as_str() {
            Some("on") => p["prefix_cache"] == true,
            Some("off") => p["prefix_cache"] == false,
            _ => true,
        }
        && [
            "context",
            "concurrency",
            "chunk",
            "draft_tokens",
            "resident",
        ]
        .iter()
        .all(|&k| input[k].as_u64().unwrap_or(0) == 0 || input[k] == p[k])
        && [
            "memory",
            "kv",
            "precision",
            "parallel",
            "speculative",
            "threshold",
        ]
        .iter()
        .all(|&k| input[k].as_str().is_none_or(|v| v == "auto" || p[k] == v))
}

fn advertises(desc: &Value, field: &str, value: &str) -> bool {
    desc[field]
        .as_array()
        .is_some_and(|a| a.iter().any(|v| v == value))
}

impl Options {
    // Resolve only the engine request. A saved automatic preset must be
    // re-evaluated when the GPU, profile or engine changes.
    fn qwen_precision(&self, input: &mut Value, desc: &Value) {
        if input["sm"] != 120 || self.precision.as_deref().unwrap_or("auto") != "auto" {
            return;
        }
        let mode = match self.profile.as_deref() {
            Some("long" | "api") => "w4a8",
            _ => "w4a4",
        };
        if advertises(desc, "precision", mode) {
            input["precision"] = json!(mode);
        }
    }

    fn long_auto(&self) -> bool {
        self.context == 0 && self.profile.as_deref() == Some("long")
    }

    fn preferred_context(&self, view: &Value) -> u64 {
        if self.context > 0 {
            return self.context.into();
        }
        if self.long_auto() {
            // A legacy engine may omit the checkpoint limit. Keep its native choice then.
            return view["max_context"]
                .as_u64()
                .or_else(|| view["plans"][0]["context"].as_u64())
                .unwrap_or_default()
                .min(MAX_CONTEXT);
        }
        u64::from((128 * 1024).max(self.resident))
    }

    fn targets(&self, view: &Value) -> (u64, u64) {
        let forced_dfly = view["engine"] == "fasthy4flash"
            && (self.speculative.as_deref() == Some("dfly")
                || self.draft_tokens > 0
                || self.threshold.as_deref().is_some_and(|t| t != "auto"));
        let slots = if self.concurrency > 0 {
            self.concurrency
        } else if self.vision.as_deref() == Some("on") || forced_dfly {
            1
        } else if self.profile.as_deref() == Some("api") {
            4
        } else {
            1
        };
        (
            self.preferred_context(view)
                .min(view["max_context"].as_u64().unwrap_or(u64::MAX)),
            u64::from(slots),
        )
    }

    // Preserve the requested slots, then context, then GPU placement.
    fn rank(&self, view: &Value) -> (u64, u64, bool) {
        let first = &view["plans"][0];
        let (length, slots) = self.targets(view);
        (
            first["concurrency"].as_u64().unwrap_or_default().min(slots),
            first["context"].as_u64().unwrap_or_default().min(length),
            first["mode"] == "gpu",
        )
    }

    // DeepSeek reports the cache budget per rank. Only take a second GPU
    // on a tie when TP increases usable expert residency without losing DSpark.
    fn prefer_pair(&self, pair: &Value, single: &Value) -> bool {
        let (a, b) = (self.rank(pair), self.rank(single));
        if a != b {
            return a > b;
        }
        let tp = &pair["plans"][0];
        let one = &single["plans"][0];
        if pair["engine"] != "fastdsv41"
            || tp["parallel"] != "tp"
            || tp["mode"] != "hybrid"
            || one["mode"] != "hybrid"
            || tp["draft_tokens"].as_u64() < one["draft_tokens"].as_u64()
            || (one["draft_mode"] == "dynamic" && tp["draft_mode"] != "dynamic")
        {
            return false;
        }
        let cache = |p: &Value| p["estimate_mib"]["expert_cache"].as_u64().unwrap_or(0);
        let experts = pair["weights_mib"]["experts"].as_u64().unwrap_or(u64::MAX);
        cache(tp).saturating_mul(2).min(experts) > cache(one)
    }

    // Start with a known feasible plan. Never trade context, concurrency or
    // expert residency for an optional draft or a resident N-gram table.
    fn tune_qwen(
        &self,
        input: &mut Value,
        view: &mut Value,
        desc: &Value,
        gguf: Option<&str>,
        matching_draft: bool,
        mut probe: impl FnMut(&Value) -> Result<Value>,
    ) {
        let first = &view["plans"][0];
        if input["cards"] != 1 || first.is_null() {
            return;
        }
        let table = view["weights_mib"]["table"].as_u64().unwrap_or(0);
        let host = first["estimate_mib"]["host"].as_u64().unwrap_or(u64::MAX);
        let resident = gguf.is_none()
            && self.engram.as_deref().unwrap_or("auto") == "auto"
            && advertises(desc, "engram", "cpu")
            && table > 0
            && host.saturating_add(table) <= input["host_mib"].as_u64().unwrap_or(0);
        let pooled = input["sm"] == 120
            && matches!(
                gguf,
                Some(
                    "qwen4-gsq-iq3_xxs"
                        | "qwen4-ud-q2_k_xl"
                        | "qwen4-ud-q3_k_xl"
                        | "qwen4-ud-q4_k_xl"
                )
            )
            && input["profile"] != "long"
            && first["memory"] == "pooled"
            && first["speculative"] == "mtp";
        let flash = matching_draft
            && advertises(desc, "speculative", "dflash2")
            && self.speculative.as_deref().unwrap_or("auto") == "auto"
            && self.profile.as_deref() != Some("api")
            && self.draft_tokens == 0
            && self.threshold.as_deref().unwrap_or("auto") == "auto"
            && first["concurrency"] == 1
            && first["mode"] == "gpu"
            && (pooled
                || (first["memory"] == "strict" && first["speculative"] == "mtp")
                || (input["profile"] != "long"
                    && first["speculative"] == "off"
                    && view["draft_limit"] == 0));
        // IQ3 favors a small verifier. UD can try the larger ceiling first.
        let trials: &[(bool, u64)] = match (pooled, gguf) {
            (true, Some("qwen4-gsq-iq3_xxs")) => &[(false, 3)],
            (true, _) => &[(false, 7), (false, 3)],
            _ => &[(true, 7), (true, 0), (false, 7)],
        };
        for &(cpu, width) in trials {
            let draft = width != 0;
            if (cpu && !resident) || (draft && !flash) {
                continue;
            }
            let mut trial = input.clone();
            trial["context"] = first["context"].clone();
            trial["concurrency"] = first["concurrency"].clone();
            if cpu {
                trial["engram"] = json!("cpu");
            }
            if draft {
                trial["speculative"] = json!("dflash2");
                if width == 3 {
                    trial["draft_tokens"] = json!(width);
                }
            }
            let Ok(candidate) = probe(&trial) else {
                continue;
            };
            let Some(plans) = candidate["plans"].as_array() else {
                continue;
            };
            if plans.is_empty() || plans.len() > 3 || plans.iter().any(|p| !consistent(p, &trial)) {
                continue;
            }
            let next = &plans[0];
            if next["mode"] != first["mode"]
                || next["memory"] != first["memory"]
                || next["precision"] != first["precision"]
                || next["kv"] != first["kv"]
                || next["prefix_cache"] != first["prefix_cache"]
                || next["chunk"].as_u64() < first["chunk"].as_u64()
                || next["estimate_mib"]["expert_cache"].as_u64()
                    < first["estimate_mib"]["expert_cache"].as_u64()
                || (!draft
                    && (next["speculative"] != first["speculative"]
                        || next["draft_tokens"] != first["draft_tokens"]))
                || (draft && next["draft_tokens"] != width)
                || (cpu
                    && next["estimate_mib"]["host"].as_u64().unwrap_or(0)
                        < host.saturating_add(table))
            {
                continue;
            }
            *input = trial;
            *view = candidate;
            break;
        }
    }

    // Older Launch v1 engines start their search below Hub's target. Keep their
    // native result as a fallback and use its checkpoint limit for larger trials.
    // Only the winning engine input is pinned for replay. Saved options stay automatic.
    fn search_context(
        &self,
        input: &mut Value,
        mut probe: impl FnMut(&Value) -> Result<Value>,
    ) -> Result<Value> {
        let mut checked = |request: &Value| {
            let view = probe(request)?;
            let plans = view["plans"].as_array().ok_or("引擎没有返回候选方案")?;
            if plans.len() > 3 || plans.iter().any(|p| !consistent(p, request)) {
                return Err("引擎方案与固定参数或资源限制不一致".to_string());
            }
            Ok(view)
        };
        let mut best = checked(input)?;
        if self.context != 0 || best["plans"][0].is_null() {
            return Ok(best);
        }
        let (target, slots) = self.targets(&best);
        let native_length = self.rank(&best).1;
        if target <= native_length {
            return Ok(best);
        }
        let mut try_length = |length: u64| -> Result<bool> {
            let mut trial = input.clone();
            trial["context"] = json!(length);
            let view = checked(&trial)?;
            let rank = self.rank(&view);
            if rank > self.rank(&best) {
                *input = trial;
                best = view;
            }
            Ok(rank.0 == slots && rank.1 == length)
        };
        if !try_length(target)? {
            if self.long_auto() {
                // Probe the exact checkpoint limit first, even for non-round lengths.
                // Bound extra engine launches on small GPUs. Seven bisections leave
                // at most an 8K interval over the full Launch v1 range.
                let mut low = native_length / 1024;
                let mut high = target.div_ceil(1024);
                for _ in 0..7 {
                    if high <= low + 1 {
                        break;
                    }
                    let mid = (low + high) / 2;
                    if try_length(mid * 1024)? {
                        low = mid;
                    } else {
                        high = mid;
                    }
                }
            } else {
                for length in [128, 96, 64, 32, 16, 8, 4, 2].map(|k| k * 1024_u64) {
                    if length <= native_length || length < u64::from(self.resident) {
                        break;
                    }
                    if length < target && try_length(length)? {
                        break;
                    }
                }
            }
        }
        Ok(best)
    }
}

// The inventory is ordered by free memory after active reservations. Pick a
// compiled target before --describe-json, then keep it for every probe and launch.
pub(super) fn choose_program(
    program: &Path,
    kind: &str,
    cards: &[Gpu],
    requested: &[u32],
    w8a8: bool,
    dual: bool,
) -> Result<PathBuf> {
    let Some(root) = super::models::variant_root(program) else {
        return Ok(program.to_owned());
    };
    let sm = select_sm(cards, requested, w8a8, dual, |sm| {
        super::models::variant(&root, kind, sm).is_some()
    })?;
    super::models::for_gpu(program, kind, sm)
}

fn select_sm(
    cards: &[Gpu],
    requested: &[u32],
    w8a8: bool,
    dual: bool,
    supports: impl Fn(u32) -> bool,
) -> Result<u32> {
    let mut selected = None;
    for id in requested {
        let sm = cards
            .iter()
            .find(|g| g.id == *id)
            .ok_or("所选 GPU 不可见")?
            .sm;
        if selected.is_some_and(|other| other != sm) {
            return Err("多卡并行请使用相同 SM 架构的显卡。".into());
        }
        selected = Some(sm);
    }
    cards
        .iter()
        .find(|g| {
            selected.is_none_or(|sm| sm == g.sm)
                && (!w8a8 || g.sm == 75)
                && (!(w8a8 || dual) || cards.iter().filter(|c| c.sm == g.sm).count() >= 2)
                && supports(g.sm)
        })
        .map(|g| g.sm)
        .ok_or_else(|| {
            if w8a8 {
                "Muse W8A8 需要两张 SM75 显卡。".into()
            } else if dual {
                "双卡并行需要两张引擎支持的同架构显卡。".into()
            } else {
                "绿色包中没有适用于所选显卡的引擎，请改选显卡。".into()
            }
        })
}

fn plan(
    model: Model,
    program: PathBuf,
    path: PathBuf,
    opts: Options,
    single: bool,
    all: Vec<Gpu>,
    available: u32,
) -> Result<Preview> {
    let kind = model.kind();
    if opts
        .engine
        .as_deref()
        .is_some_and(|k| k != "auto" && k != kind)
    {
        return Err("所选引擎与模型架构不兼容".into());
    }
    model.check_activation(opts.precision.as_deref())?;
    let desc = describe(&program, kind, &model.family)?;
    model.check_format(&desc)?;
    if opts.resident > 0 && desc["limits"]["resident"] == false {
        return Err("当前引擎不支持 KVMem，请将 GPU 常驻 KV 恢复自动。".into());
    }
    if let Some(v @ ("bf16" | "a8")) = opts.precision.as_deref() {
        if !advertises(&desc, "precision", v) {
            return Err("当前 FastMuse 版本不支持选择激活精度，请更新引擎或切换到自动。".into());
        }
    }
    let path = model.entry(&path);
    if opts.vision.as_deref() == Some("on")
        && (desc["limits"]["vision"] != true || model.quant.starts_with("GGUF"))
    {
        return Err("此引擎构建或权重不支持图片输入。".into());
    }
    let w8a8 = model.format() == Some("w8a8");
    let fits = |g: &&Gpu| g.supported_by(&desc) && (!w8a8 || g.sm == 75);
    if w8a8
        && (single
            || all.iter().filter(fits).count() < 2
            || opts.devices.len() == 1
            || opts.parallel.as_deref() == Some("pp"))
    {
        return Err("Muse W8A8 仅支持两张 SM75 显卡组成 TP。请改选其他精度。".into());
    }
    let auto = opts.devices.is_empty();
    let forced_parallel = opts.parallel.as_deref().is_some_and(|p| p != "auto");
    let dual = w8a8 || forced_parallel;
    let parallel = desc["parallel"].as_array().ok_or("引擎未声明并行能力")?;
    let strict = opts.memory.as_deref() == Some("strict");
    let stacked = model.id == Model::LOCAL_QWEN;
    if stacked
        && (dual
            || opts.devices.len() > 1
            || opts.resident > 0
            || opts.concurrency > 1
            || opts.profile.as_deref() == Some("api")
            || opts.memory.as_deref() == Some("pooled")
            || opts.speculative.as_deref() == Some("dflash2"))
    {
        return Err("Qwen4 BF16 当前支持单卡、单并发和严格内存模式。请选择高速或长上下文，推测方式可选自动、MTP 或关闭。".into());
    }
    let q4_cpu = kind == "fastq4" && opts.engram.as_deref() == Some("cpu");
    if q4_cpu
        && (model.format() == Some("gguf")
            || !advertises(&desc, "engram", "cpu")
            || dual
            || opts.devices.len() > 1)
    {
        return Err("当前引擎或配置不支持常驻 N-gram。请使用支持该功能的单卡 safetensors 方案，或将 N-gram 调回自动。".into());
    }
    let q4_single = kind == "fastq4" && (stacked || strict || opts.resident > 0 || q4_cpu);
    if kind == "fastq4" && strict && opts.resident > 0 {
        return Err("Qwen4 严格模式不支持分层 KV。请将内存管理或常驻 KV 调回自动。".into());
    }
    if q4_single && (dual || opts.devices.len() > 1) {
        return Err(
            "Qwen4 双卡需要内存池且不支持分层 KV。请将内存管理和常驻 KV 调回自动，或选择单卡。"
                .into(),
        );
    }
    let max_cards = if single || parallel.is_empty() || q4_single || (kind == "fastmuse" && !w8a8) {
        1
    } else {
        2
    };
    if opts.devices.len() > max_cards
        || (forced_parallel
            && !parallel
                .iter()
                .any(|v| v.as_str() == opts.parallel.as_deref()))
    {
        return Err("当前引擎不支持所选设备数量或并行方式".into());
    }
    let devices: Vec<_> = if auto {
        all.iter().filter(fits).take(max_cards).cloned().collect()
    } else {
        if opts.devices.get(1) == opts.devices.first() {
            return Err("请选择一到两张不同的 GPU".into());
        }
        opts.devices
            .iter()
            .map(|id| {
                all.iter()
                    .find(|g| g.id == *id)
                    .filter(fits)
                    .cloned()
                    .ok_or("所选 GPU 不可见或与引擎编译架构不匹配")
            })
            .collect::<std::result::Result<_, _>>()?
    };
    if devices.is_empty() {
        return Err("没有与当前引擎兼容的显卡，请在运行管理中检查引擎版本和驱动。".into());
    }
    if dual && devices.len() != 2 {
        return Err("双卡并行需要两张兼容显卡。请再选一张显卡或将并行方式调回自动。".into());
    }
    if model.external_spec() == "dspark"
        && model.draft_id().is_some()
        && opts.speculative.as_deref() == Some("dspark")
        && model.draft.is_none()
    {
        return Err("未找到匹配的推测草稿。请在模型库安装对应版本，或将推测解码调回自动。".into());
    }
    if opts.speculative.as_deref() == Some("dflash2") && model.draft.is_none() {
        return Err("未找到可用的 DFlash2 草稿。可在模型库安装草稿，或将推测解码调回自动。".into());
    }
    let mut options = serde_json::to_value(&opts).map_err(err)?;
    options.as_object_mut().unwrap().retain(|_, v| !v.is_null());
    let mut input = options.clone();
    input["budget_locked"] = json!(u8::from(opts.gpu_mib > 0));
    input
        .as_object_mut()
        .unwrap()
        .retain(|k, _| k != "devices" && k != "engine");
    input["schema"] = json!(1);
    input["sm"] = json!(devices[0].sm);
    if matches!(opts.profile.as_deref(), Some("chat" | "agent")) {
        input["profile"] = json!("auto");
    }
    if !matches!(opts.profile.as_deref(), Some("api" | "long")) && opts.threshold.is_none() {
        input["threshold"] = json!("auto");
    }
    if kind == "fastq4" && model.quant == "NVFP4" {
        opts.qwen_precision(&mut input, &desc);
    }
    let mut best: Option<Preview> = None;
    let first = if auto && !dual { 1 } else { devices.len() };
    for count in first..=devices.len() {
        let chosen = &devices[..count];
        let limit = chosen.iter().map(Gpu::available).min().unwrap();
        if opts.gpu_mib > limit || opts.host_mib > available || limit == 0 || available == 0 {
            if best.is_some() {
                break;
            }
            return Err(format!(
                "预算超出可用资源，每卡上限 {limit} MiB，主存上限 {available} MiB"
            ));
        }
        let mut input = input.clone();
        input["cards"] = json!(count);
        input["gpu_mib"] = json!(if opts.gpu_mib == 0 {
            limit
        } else {
            opts.gpu_mib
        });
        input["host_mib"] = json!(if opts.host_mib == 0 {
            available
        } else {
            opts.host_mib
        });
        let inspect = |request: &Value| {
            probe(
                &program,
                kind,
                Some((&path, request, model.draft.as_deref())),
            )
        };
        let mut view = match opts.search_context(&mut input, inspect) {
            Ok(v) => v,
            Err(_) if best.is_some() => break,
            Err(e) => return Err(e),
        };
        if kind == "fastq4" && count == 1 {
            let matching = model.draft.as_ref().is_some_and(|dir| {
                Model::external_draft(dir, kind).is_some_and(|(id, _)| id == "fastq4-dflash2")
            });
            opts.tune_qwen(
                &mut input,
                &mut view,
                &desc,
                (model.format() == Some("gguf")).then_some(model.id.as_str()),
                matching,
                inspect,
            );
        }
        let plans = view["plans"].as_array().unwrap();
        let rank = opts.rank(&view);
        if best
            .as_ref()
            .is_some_and(|b| !opts.prefer_pair(&view, &b.view))
        {
            break;
        }
        let (context, concurrency) = opts.targets(&view);
        let (slots, length, gpu) = rank;
        let satisfied = gpu && length == context && slots == concurrency;
        let commands = plans
            .iter()
            .map(|p| super::launch::command(&model.id, kind, &options, p))
            .collect::<Result<Vec<_>>>()?;
        view["commands"] = json!(commands);
        view["target"] = json!({
            "context": context,
            "concurrency": concurrency,
            "model_limited": context < opts.preferred_context(&view),
        });
        view["dflash"] = json!(model.draft.is_some());
        view["description"] = desc.clone();
        view["hardware"] = json!(all);
        view["devices"] = json!(chosen.iter().map(|g| g.id).collect::<Vec<_>>());
        view["gpu_mib"] = input["gpu_mib"].clone();
        view["host_mib"] = input["host_mib"].clone();
        best = Some(Preview {
            view,
            options: options.clone(),
            input,
            devices: chosen.to_vec(),
        });
        if satisfied {
            break;
        }
    }
    let mut best = best.ok_or("没有可行的启动方案")?;
    if opts.resident > 0 {
        compare_kvmem(&best.input, &mut best.view, |request| {
            probe(
                &program,
                kind,
                Some((&path, request, model.draft.as_deref())),
            )
        });
    }
    Ok(best)
}
type Job = thread::JoinHandle<Result<Preview>>;
struct Entry {
    key: String,
    model: String,
    pid: Option<u32>,
    created: Instant,
    job: Option<Job>,
    preview: Option<Preview>,
}
#[derive(Default)]
pub(super) struct Planner(Vec<Entry>);
impl Planner {
    pub fn invalidate(&mut self) {
        self.0.clear();
    }
    fn prune(&mut self) {
        self.0
            .retain(|e| e.created.elapsed() < Duration::from_secs(300))
    }
    pub fn begin(
        &mut self,
        _home: PathBuf,
        intent: Intent,
        model: Model,
        program: PathBuf,
        path: PathBuf,
        pid: Option<u32>,
        reserved: Reservations,
    ) -> Result<Value> {
        self.prune();
        if self
            .0
            .iter()
            .filter_map(|e| e.job.as_ref())
            .filter(|j| !j.is_finished())
            .count()
            >= 3
        {
            return Err("规划任务较多，请稍后刷新".into());
        }
        if self.0.len() >= 24 {
            self.0.remove(0);
        }
        let key = uuid::Uuid::new_v4().to_string();
        self.0.push(Entry {
            model: intent.id,
            pid,
            key: key.clone(),
            created: Instant::now(),
            job: Some(thread::spawn(move || {
                let (all, available) = reserved.resources(pid)?;
                let program = choose_program(
                    &program,
                    model.kind(),
                    &all,
                    &intent.options.devices,
                    model.format() == Some("w8a8"),
                    intent
                        .options
                        .parallel
                        .as_deref()
                        .is_some_and(|v| v != "auto"),
                )?;
                #[cfg(feature = "release-tools")]
                let build = super::updates::engine_build(&_home, model.kind(), &program);
                #[cfg(not(feature = "release-tools"))]
                let build: Option<Value> = None;
                let mut preview = plan(
                    model,
                    program,
                    path,
                    intent.options,
                    intent.single,
                    all,
                    available,
                )?;
                preview.view["engine_build"] = json!(build);
                Ok(preview)
            })),
            preview: None,
        });
        Ok(json!({"plan_id":key}))
    }
    pub fn read(&mut self, key: &str) -> Result<Value> {
        self.prune();
        let entry = self
            .0
            .iter_mut()
            .find(|e| e.key == key)
            .ok_or("启动预览已过期，请刷新")?;
        if entry.job.as_ref().is_some_and(|j| !j.is_finished()) {
            return Ok(json!({"status":"planning"}));
        }
        if let Some(j) = entry.job.take() {
            entry.preview = Some(j.join().map_err(|_| "规划线程退出")??);
        }
        let mut view = entry
            .preview
            .as_ref()
            .ok_or("规划中断，请刷新")?
            .view
            .clone();
        view["status"] = json!("ready");
        view["plan_id"] = json!(key);
        Ok(view)
    }
    pub fn select(
        &mut self,
        candidate: (&str, usize),
        model: &Model,
        pid: Option<u32>,
        program: &Path,
        path: &Path,
        reserved: Reservations,
    ) -> Result<(Selected, PathBuf)> {
        let (key, index) = candidate;
        self.prune();
        let pos = self
            .0
            .iter()
            .position(|e| e.key == key && e.model == model.id && e.pid == pid)
            .ok_or("模型已切换或方案已过期，请刷新")?;
        let p = self.0[pos].preview.as_ref().ok_or("请先预览方案")?;
        let selected = p.view["plans"].get(index).ok_or("无效的方案编号")?.clone();
        let (current, host) = reserved.resources(pid)?;
        if selected["estimate_mib"]["host"]
            .as_u64()
            .is_none_or(|n| n > host as u64)
            || p.devices.iter().any(|g| {
                !current.iter().any(|c| {
                    c.id == g.id
                        && c.uuid == g.uuid
                        && c.sm == g.sm
                        && (c.available() + 128) as u64 >= p.input["gpu_mib"].as_u64().unwrap()
                })
            })
        {
            return Err("GPU 或主存可用量已变化，请刷新方案".into());
        }
        // Re-run before stopping the old engine. A package or checkpoint may
        // have changed while the launch dialog was open.
        let program = super::models::for_gpu(program, model.kind(), p.devices[0].sm)?;
        let fresh = probe(
            &program,
            model.kind(),
            Some((&model.entry(path), &p.input, model.draft.as_deref())),
        )?;
        if fresh["plans"].get(index) != Some(&selected)
            || fresh["weights_mib"] != p.view["weights_mib"]
        {
            return Err("引擎或模型的规划结果已改变，请刷新".into());
        }
        let mut input = p.input.clone();
        input["candidate"] = json!(index);
        let devices = p
            .devices
            .iter()
            .map(|g| g.id.to_string())
            .collect::<Vec<_>>()
            .join(",");
        let visible = p
            .devices
            .iter()
            .map(|g| g.uuid.as_str())
            .collect::<Vec<_>>()
            .join(",");
        let options = p.options.clone();
        self.0.remove(pos);
        // CPU tables are copied at startup and stay in the read estimate.
        let mapped_bytes = if matches!(model.kind(), "fastq4" | "fastdsv41" | "fasthy4flash")
            && input["engram"] != "cpu"
        {
            fresh["weights_mib"]["table"]
                .as_u64()
                .unwrap_or(0)
                .saturating_mul(1 << 20)
        } else {
            0
        };
        Ok((
            Selected {
                reserved,
                mapped_bytes,
                options,
                input,
                plan: selected,
                visible,
                devices,
            },
            program,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dispatch_uses_selected_visible_cards_and_a_single_compiled_sm() {
        let cards = gpus(GPUS, "", None, None).unwrap();
        let pick = |ids: &[u32]| select_sm(&cards, ids, false, false, |_| true);
        assert_eq!(pick(&[]).unwrap(), 89);
        assert_eq!(pick(&[1]).unwrap(), 120);
        assert!(pick(&[0, 1]).is_err());
        assert!(pick(&[2]).is_err());
        assert!(select_sm(&cards, &[0], false, false, |s| s == 120).is_err());
        assert_eq!(
            select_sm(&cards, &[], false, false, |s| s == 120).unwrap(),
            120
        );
        let mut multi = cards;
        for id in [2, 3] {
            let mut card = multi[0].clone();
            card.id = id;
            card.sm = 75;
            multi.push(card);
        }
        assert_eq!(select_sm(&multi, &[], true, false, |_| true).unwrap(), 75);
        assert_eq!(select_sm(&multi, &[], false, true, |_| true).unwrap(), 75);
    }
    const GPUS: &str = "0, GPU-aaaa, A, 24000, 18000, 8.9\n1, GPU-bbbb, B, 72000, 4000, 12.0";
    #[test]
    fn kvmem_compares_like_for_like_without_changing_launch_candidates() {
        let input = json!({"cards":1,"resident":16384,"memory":"auto","context":0});
        let plan = json!({"context":131072,"concurrency":1,"chunk":4096,"memory":"pooled",
            "resident":16384,"draft_tokens":3,"estimate_mib":{"kv":456,"host":25292}});
        let mut off = plan.clone();
        off["draft_tokens"] = json!(0);
        let mut view = json!({"plans":[plan,off]});
        let original = view.clone();
        let mut full = plan.clone();
        full["resident"] = json!(0);
        full["estimate_mib"] = json!({"kv":3144,"host":22604});
        compare_kvmem(&input, &mut view, |request| {
            assert_eq!(request["resident"], 0);
            assert_eq!(request["memory"], "pooled");
            assert_eq!(request["context"], 131072);
            assert_eq!(request["concurrency"], 1);
            assert_eq!(request["chunk"], 4096);
            Ok(json!({"plans":[full]}))
        });
        assert_eq!(view["plans"], original["plans"]);
        assert_eq!(
            view["kvmem"],
            json!([{"kv_saved_mib":2688,"host_delta_mib":2688},null])
        );
        let mut no_baseline = original.clone();
        compare_kvmem(&input, &mut no_baseline, |_| Err("budget".into()));
        assert_eq!(no_baseline, original);
        compare_kvmem(&input, &mut json!({"plans":[full]}), |_| panic!());
    }

    #[test]
    fn supported_sms_apply_to_planning_and_advice() {
        let desc = json!({"sm":120,"supported_sms":[86,89,120]});
        assert!(!supports_sm(&desc, 75));
        let gs = gpus(GPUS, "", None, None).unwrap();
        assert_eq!(capacity(&desc, &gs, 8192).unwrap().0.len(), 2);
        assert_eq!(capacity(&json!({"sm":120}), &gs, 8192).unwrap().0.len(), 1);
    }
    #[test]
    fn media_claim_can_exceed_current_free_before_text_switch() {
        let mut cards = gpus(
            "4, GPU-ddd, D, 72000, 4000, 12.0",
            "GPU-ddd, 31, 30000",
            Some(31),
            None,
        )
        .unwrap();
        Reservations(vec![Reservation {
            pid: 9,
            devices: vec![4],
            gpu_mib: 15000,
            host_mib: 0,
        }])
        .apply(&mut cards, "GPU-ddd, 9, 2000", &mut 1000);
        assert_eq!(cards[0].available(), 4000 + 30000 - 13000 - 1024);
    }
    #[test]
    fn only_reclaim_own_process_and_reserve_memory() {
        let gs = gpus(
            GPUS,
            "GPU-bbbb, 17, 64000\nGPU-aaaa, 22, 4000",
            Some(17),
            None,
        )
        .unwrap();
        assert_eq!((gs[0].sm, gs[0].available()), (120, 64800));
        assert_eq!(gs[1].available(), 16976);
    }
    #[test]
    fn media_reserves_only_outstanding_vram_on_the_selected_card() {
        let mut cards = gpus(GPUS, "", None, None).unwrap();
        let id = cards[0].id;
        let uuid = cards[0].uuid.clone();
        let before = cards[0].free;
        let other = cards[1].free;
        let mut host = 32000;
        Reservations(vec![Reservation {
            pid: 17,
            devices: vec![id],
            gpu_mib: 12000,
            host_mib: 1024,
        }])
        .apply(
            &mut cards,
            &format!("{uuid}, 19, 10000\n{uuid}, 17, 3000"),
            &mut host,
        );
        assert_eq!(
            cards.iter().find(|g| g.id == id).unwrap().free,
            before - 9000
        );
        assert_eq!(cards.iter().find(|g| g.id != id).unwrap().free, other);
        assert_eq!(host, 30976);
    }
    #[test]
    fn respect_device_mask() {
        for mask in ["", "-1", "0,0", "2", "GPU-", "0,GPU-aa"] {
            assert!(gpus(GPUS, "", None, Some(mask)).is_err())
        }
        for mask in ["1", "GPU-bbbb"] {
            let v = gpus(GPUS, "", None, Some(mask)).unwrap();
            assert_eq!(v.len(), 1);
            assert_eq!(v[0].id, 1)
        }
    }
    #[test]
    fn qwen_precision_is_profile_and_capability_aware() {
        let desc = json!({"precision":["w4a4","w4a8"]});
        for (profile, expected) in [
            ("auto", "w4a4"),
            ("chat", "w4a4"),
            ("agent", "w4a4"),
            ("api", "w4a8"),
            ("long", "w4a8"),
        ] {
            let mut opts = Options {
                profile: Some(profile.into()),
                ..Options::default()
            };
            let mut input = json!({"sm":120});
            opts.qwen_precision(&mut input, &desc);
            assert_eq!(input["precision"], expected);
            let forced = if expected == "w4a4" { "w4a8" } else { "w4a4" };
            opts.precision = Some(forced.into());
            input["precision"] = json!(forced);
            opts.qwen_precision(&mut input, &desc);
            assert_eq!(input["precision"], forced);
        }
        for (mut input, caps) in [(json!({"sm":89}), desc), (json!({"sm":120}), json!({}))] {
            Options::default().qwen_precision(&mut input, &caps);
            assert!(input["precision"].is_null());
        }
    }
    #[test]
    fn deepseek_pair_must_improve_effective_cache_without_losing_draft() {
        let opts = Options::default();
        let single = json!({"engine":"fastdsv41","weights_mib":{"experts":282285},"plans":[{
            "context":131072, "concurrency":1, "mode":"hybrid", "parallel":"single",
            "draft_mode":"dynamic", "draft_tokens":5, "estimate_mib":{"expert_cache":41984}
        }]});
        let mut pair = single.clone();
        pair["plans"][0]["parallel"] = json!("tp");
        assert!(opts.prefer_pair(&pair, &single));
        for (field, value) in [
            ("context", json!(65536)),
            ("parallel", json!("pp")),
            ("draft_mode", json!("limited")),
            ("draft_tokens", json!(0)),
            ("estimate_mib", json!({"expert_cache":20480})),
            ("estimate_mib", json!({"expert_cache":20992})),
        ] {
            let mut worse = pair.clone();
            worse["plans"][0][field] = value;
            assert!(!opts.prefer_pair(&worse, &single), "{field}");
        }
        pair["engine"] = json!("fastnano");
        assert!(!opts.prefer_pair(&pair, &single));
        pair["plans"][0]["mode"] = json!("gpu");
        assert!(opts.prefer_pair(&pair, &single));
    }
    #[test]
    fn draft_policy_distinguishes_caps_from_fixed_windows() {
        let mut plan = json!({"speculative":"dspark","mode":"hybrid","parallel":"tp",
            "concurrency":1,"draft_tokens":5,"threshold":"auto"});
        for kind in ["fastdsv41", "fastq4", "fastnano", "fasthy4flash"] {
            assert_eq!(
                draft_mode(kind, &json!({"draft_tokens":5}), &plan),
                "dynamic"
            );
        }
        plan["concurrency"] = json!(2);
        assert_eq!(draft_mode("fastdsv41", &json!({}), &plan), "limited");
        plan["speculative"] = json!("dflash2");
        assert_eq!(draft_mode("fastmuse", &json!({}), &plan), "dynamic");
        assert_eq!(
            draft_mode("fastmuse", &json!({"draft_tokens":5}), &plan),
            "fixed"
        );
        plan["threshold"] = json!("0");
        assert_eq!(draft_mode("fastq4", &json!({}), &plan), "fixed");
        plan["threshold"] = json!("0.2");
        assert_eq!(draft_mode("fastq4", &json!({}), &plan), "threshold");
        plan["draft_tokens"] = json!(0);
        assert_eq!(draft_mode("fastq4", &json!({}), &plan), "off");
    }
    #[test]
    fn qwen_gguf_without_mtp_can_use_matching_flash() {
        let desc = json!({"engram":["cpu"],"speculative":["mtp","dflash2"]});
        let base = json!({"draft_limit":0,"weights_mib":{"table":500},"plans":[{
            "context":131072,"concurrency":1,"chunk":4096,"speculative":"off","draft_tokens":0,
            "mode":"gpu","parallel":"single","memory":"pooled","prefix_cache":true,
            "estimate_mib":{"peak":30000,"host":4096,"expert_cache":19000}
        }]});
        for (profile, matching, expected) in [
            ("auto", true, true),
            ("api", true, false),
            ("long", true, false),
            ("auto", false, false),
        ] {
            let mut input = json!({"profile":profile,"cards":1,"gpu_mib":40000,"host_mib":24000});
            let mut view = base.clone();
            let opts: Options = serde_json::from_value(json!({"profile":profile})).unwrap();
            opts.tune_qwen(
                &mut input,
                &mut view,
                &desc,
                Some("qwen4-gguf-q4_k_m"),
                matching,
                |trial| {
                    assert!(trial["engram"].is_null());
                    let mut candidate = base.clone();
                    candidate["plans"][0]["speculative"] = json!("dflash2");
                    candidate["plans"][0]["draft_tokens"] = json!(7);
                    Ok(candidate)
                },
            );
            assert_eq!(input["speculative"] == "dflash2", expected);
        }
    }
    #[test]
    fn qwen_pooled_flash_preserves_constraints_and_falls_back() {
        let desc = json!({"speculative":["mtp","dflash2"]});
        let base = json!({"draft_limit":8,"plans":[{
            "context":131072,"concurrency":1,"chunk":4096,"speculative":"mtp","draft_tokens":3,
            "mode":"gpu","parallel":"single","memory":"pooled","prefix_cache":true,
            "estimate_mib":{"peak":21000,"host":4096,"expert_cache":19000}
        }]});
        let run = |sm, profile: &str, budget, method: &str, id: &str| {
            let opts: Options =
                serde_json::from_value(json!({"profile":profile,"speculative":method})).unwrap();
            let mut input =
                json!({"sm":sm,"cards":1,"profile":profile,"gpu_mib":budget,"host_mib":12000});
            let mut view = base.clone();
            opts.tune_qwen(&mut input, &mut view, &desc, Some(id), true, |trial| {
                let mut v = base.clone();
                let width = trial["draft_tokens"].as_u64().unwrap_or(7);
                let p = &mut v["plans"][0];
                p["speculative"] = json!("dflash2");
                p["draft_tokens"] = json!(width);
                p["estimate_mib"]["peak"] = json!(22000 + width * 100);
                Ok(v)
            });
            let p = &view["plans"][0];
            (
                p["speculative"].as_str().unwrap().to_owned(),
                p["draft_tokens"].as_u64().unwrap(),
            )
        };
        let iq3 = "qwen4-gsq-iq3_xxs";
        assert_eq!(run(120, "auto", 24000, "auto", iq3), ("dflash2".into(), 3));
        assert_eq!(
            run(120, "auto", 24000, "auto", "qwen4-ud-q2_k_xl"),
            ("dflash2".into(), 7)
        );
        assert_eq!(
            run(120, "auto", 22400, "auto", "qwen4-ud-q2_k_xl"),
            ("dflash2".into(), 3)
        );
        for result in [
            run(120, "auto", 22000, "auto", iq3),
            run(120, "long", 24000, "auto", iq3),
            run(120, "api", 24000, "auto", iq3),
            run(120, "auto", 24000, "mtp", iq3),
            run(89, "auto", 24000, "auto", iq3),
            run(120, "auto", 24000, "auto", "qwen4-gguf-q4_k_m"),
        ] {
            assert_eq!(result, ("mtp".into(), 3));
        }
    }
    #[test]
    fn qwen_upgrades_fit_the_original_plan() {
        let desc = json!({"engram":["cpu","mmap"],"speculative":["mtp","dflash2"]});
        let base = json!({"weights_mib":{"table":19532},"plans":[{
            "context":131072,"concurrency":1,"chunk":4096,"speculative":"mtp","draft_tokens":3,
            "mode":"gpu","parallel":"single","memory":"strict","kv":"fp16","precision":"w4a4",
            "prefix_cache":true,"estimate_mib":{"peak":33000,"host":3072,"expert_cache":19000}
        }]});
        let run = |mut input: Value, matching: bool, caps: &Value| {
            let opts: Options = serde_json::from_value(input.clone()).unwrap();
            input["cards"] = json!(1);
            let mut view = base.clone();
            opts.tune_qwen(&mut input, &mut view, caps, None, matching, |trial| {
                let mut candidate = base.clone();
                let p = &mut candidate["plans"][0];
                if trial["engram"] == "cpu" {
                    p["estimate_mib"]["host"] = json!(22604);
                    if trial["gpu_mib"] == 34000 {
                        p["estimate_mib"]["expert_cache"] = json!(18000);
                    }
                }
                if trial["speculative"] == "dflash2" {
                    p["speculative"] = json!("dflash2");
                    p["draft_tokens"] = json!(7);
                    if trial["gpu_mib"] == 33000 {
                        p["mode"] = json!("hybrid");
                    }
                }
                Ok(candidate)
            });
            input
        };
        let normal = json!({"gpu_mib":40000,"host_mib":24000});
        let fast = run(normal.clone(), true, &desc);
        assert_eq!(fast["engram"], "cpu");
        assert_eq!(fast["speculative"], "dflash2");
        assert_eq!(fast["context"], 131072);
        let low = run(json!({"gpu_mib":40000,"host_mib":8192}), true, &desc);
        assert!(low["engram"].is_null());
        assert_eq!(low["speculative"], "dflash2");
        let tight = run(json!({"gpu_mib":33000,"host_mib":24000}), true, &desc);
        assert_eq!(tight["engram"], "cpu");
        assert!(tight["speculative"].is_null());
        let smaller_cache = run(json!({"gpu_mib":34000,"host_mib":24000}), false, &desc);
        assert!(smaller_cache["engram"].is_null());
        assert!(run(normal.clone(), false, &desc)["speculative"].is_null());
        assert!(run(normal.clone(), true, &json!({}))["engram"].is_null());
        for (k, v) in [
            ("speculative", json!("mtp")),
            ("draft_tokens", json!(3)),
            ("threshold", json!("0.2")),
            ("profile", json!("api")),
        ] {
            let mut input = normal.clone();
            input[k] = v;
            assert_ne!(run(input, true, &desc)["speculative"], "dflash2");
        }
    }
    #[test]
    fn oom_only_moves_experts_and_never_retries_a_locked_budget() {
        let oom = "fasthy4flash: cudaMalloc(&mem->gpu.back(), bytes) failed out of memory";
        let mut s = Selected {
            mapped_bytes: 0,
            options: json!({"vision":"on"}),
            input: json!({"vision":"on","cards":1,"budget_locked":0,"gpu_mib":66073,"host_mib":64000,"candidate":0}),
            plan: json!({"context":8192,"concurrency":1,"chunk":512,"draft_tokens":0,
                "parallel":"single","mode":"hybrid","kv":"bf16","prefix_cache":false,
                "estimate_mib":{"peak":66037,"host":28070,"expert_cache":51200}}),
            devices: "1".into(),
            visible: "GPU-bbbb".into(),
            reserved: Reservations::default(),
        };
        assert!(s.can_rebudget(oom));
        assert!(!s.can_rebudget("host out of memory"));
        assert!(!s.can_rebudget("cudaMallocHost(&p, size) failed out of memory"));
        assert!(!s.can_rebudget("invalid checkpoint"));
        s.input["cards"] = json!(2);
        assert!(!s.can_rebudget(oom));
        s.input["cards"] = json!(1);
        s.input["budget_locked"] = json!(1);
        assert!(!s.can_rebudget(oom));
        s.input["budget_locked"] = json!(0);
        let mut smaller = s.plan.clone();
        smaller["estimate_mib"] = json!({"peak":52725,"host":41382,"expert_cache":37888});
        let mut changed = smaller.clone();
        changed["context"] = json!(4096);
        let view = json!({"plans":[changed,smaller]});
        assert!(s.rebudget(66073, 40000, |_| Ok(view.clone())).is_none());
        assert!(s.rebudget(50000, 64000, |_| Ok(view.clone())).is_none());
        assert!(s.can_rebudget(oom));
        s.rebudget(66073, 65000, |input| {
            assert_eq!(input["gpu_mib"], 53237);
            assert_eq!(input["host_mib"], 64000);
            assert_eq!(input["vision"], "on");
            Ok(view)
        })
        .unwrap();
        assert_eq!(s.input["candidate"], 1);
        assert_eq!(s.plan, smaller);
        assert!(!s.can_rebudget(oom));
    }
    #[test]
    fn rejects_silent_downgrades() {
        let p = json!({"context":262144,"chunk":2048,"concurrency":2,"draft_tokens":3,"mode":"hybrid","prefix_cache":true,"speculative":"mtp","parallel":"single","estimate_mib":{"peak":16384,"host":20000}});
        let input = json!({"cards":1,"gpu_mib":16384,"host_mib":30000,"context":262144,"concurrency":2,"prefix_cache":"on","speculative":"auto"});
        assert!(consistent(&p, &input));
        for (k, v) in [
            ("context", json!(16384)),
            ("offload", json!("deny")),
            ("concurrency", json!(4)),
            ("gpu_mib", json!(8192)),
            ("prefix_cache", json!("off")),
            ("speculative", json!("dflash2")),
            ("precision", json!("a8")),
            ("cards", json!(2)),
        ] {
            let mut locked = input.clone();
            locked[k] = v;
            assert!(!consistent(&p, &locked));
        }
    }
    #[test]
    fn auto_compares_the_requested_workload_before_adding_a_card() {
        let plan = |context: u32, slots: u32, mode: &str| {
            json!({
                "max_context":131072, "plans":[{"context":context,"concurrency":slots,"mode":mode}]
            })
        };
        let mut o = Options::default();
        let full = plan(32768, 1, "gpu");
        assert!(o.rank(&full) > o.rank(&plan(8192, 1, "gpu")));
        assert!(o.rank(&full) > o.rank(&plan(32768, 1, "hybrid")));
        assert_eq!(o.targets(&full), (131072, 1));
        assert!(o.rank(&plan(131072, 1, "hybrid")) > o.rank(&full));
        assert!(o.rank(&plan(65536, 1, "gpu")) > o.rank(&full));
        o.profile = Some("agent".into());
        assert_eq!(o.targets(&full), (131072, 1));
        o.profile = Some("long".into());
        assert_eq!(o.targets(&json!({"max_context":1048576})), (1048576, 1));
        assert_eq!(o.targets(&json!({"max_context":2097152})), (MAX_CONTEXT, 1));
        assert_eq!(o.targets(&full), (131072, 1));
        o.profile = Some("api".into());
        assert_eq!(o.targets(&full), (131072, 4));
        assert!(o.rank(&plan(16384, 4, "hybrid")) > o.rank(&plan(16384, 2, "gpu")));
        o.context = 8192;
        o.concurrency = 2;
        assert_eq!(o.targets(&full), (8192, 2));
        assert!(o.rank(&plan(8192, 2, "gpu")) > o.rank(&plan(8192, 2, "hybrid")));
        assert!(o.rank(&full) > o.rank(&json!({"plans":[]})));
        o.concurrency = 0;
        o.draft_tokens = 3;
        assert_eq!(o.targets(&json!({"engine":"fasthy4flash"})), (8192, 1));
        assert_eq!(o.targets(&full), (8192, 4));
    }
    #[test]
    fn auto_context_respects_budgets_caps_and_explicit_lengths() {
        // Simulate an engine with a native ceiling below Hub's goal. The mock
        // charges one unit per token, so the budget is also the largest feasible length.
        for (profile, fixed, cap, budget, expected, probes) in [
            ("auto", 0, 1048576, 131072, 131072, 2),
            ("auto", 0, 98304, 131072, 98304, 2),
            ("auto", 0, 1048576, 65536, 65536, 4),
            ("auto", 0, 1048576, 32768, 32768, 4),
            ("auto", 0, 8192, 131072, 8192, 1),
            ("auto", 8192, 1048576, 131072, 8192, 1),
            ("auto", 131072, 1048576, 65536, 0, 1),
            ("long", 0, 1048576, 1048576, 1048576, 2),
            ("long", 0, 500000, 600000, 500000, 2),
            ("long", 0, 131072, 1048576, 131072, 1),
            ("long", 0, 1048576, 655360, 655360, 9),
            ("long", 0, 1048576, 262144, 262144, 9),
            ("long", 8192, 1048576, 1048576, 8192, 1),
            ("long", 1048576, 1048576, 655360, 0, 1),
        ] {
            let opts = Options {
                context: fixed,
                profile: Some(profile.into()),
                ..Default::default()
            };
            let native = cap.min(if opts.long_auto() { 262144 } else { 32768 });
            let mut input = json!({"context":fixed,"cards":1,"gpu_mib":budget,"host_mib":1024});
            let mut calls = 0;
            let view = opts
                .search_context(&mut input, |req| {
                    calls += 1;
                    let length = match req["context"].as_u64().unwrap() {
                        0 => native,
                        n => n,
                    };
                    assert!(length <= cap);
                    let mut v = json!({"max_context":cap,"plans":[]});
                    if length <= budget {
                        v["plans"] = json!([{
                            "context":length, "concurrency":1, "chunk":2048, "draft_tokens":0,
                            "mode":"gpu", "parallel":"single", "prefix_cache":true,
                            "estimate_mib":{"peak":length,"host":1024}
                        }]);
                    }
                    Ok(v)
                })
                .unwrap();
            assert_eq!(calls, probes);
            assert_eq!(view["plans"][0]["context"].as_u64().unwrap_or(0), expected);
            assert_eq!(
                input["context"],
                if expected > native {
                    expected
                } else {
                    u64::from(fixed)
                }
            );
        }
    }

    #[test]
    fn inputs_cannot_override_node_configuration() {
        for key in [
            "args",
            "path",
            "candidate",
            "cards",
            "sm",
            "schema",
            "program",
            "env",
        ] {
            assert!(serde_json::from_value::<Options>(json!({key:1})).is_err());
        }
    }
}
