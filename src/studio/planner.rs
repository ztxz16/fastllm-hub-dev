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
    #[serde(skip)]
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
    let response = raw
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
        let kind = kind.to_owned();
        self.0 = Some((
            model.id.clone(),
            thread::spawn(move || {
                let desc = describe(&program, &kind, &family)?;
                let (devices, host) = reserved.resources(pid)?;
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

impl Options {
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

    // Preserve the requested slots, then context, then GPU placement. Ties keep one GPU.
    fn rank(&self, view: &Value) -> (u64, u64, bool) {
        let first = &view["plans"][0];
        let (length, slots) = self.targets(view);
        (
            first["concurrency"].as_u64().unwrap_or_default().min(slots),
            first["context"].as_u64().unwrap_or_default().min(length),
            first["mode"] == "gpu",
        )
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

fn plan(
    model: Model,
    program: PathBuf,
    path: PathBuf,
    opts: Options,
    pid: Option<u32>,
    single: bool,
    reserved: Reservations,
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
    if let Some(v @ ("bf16" | "a8")) = opts.precision.as_deref() {
        if !desc["precision"]
            .as_array()
            .is_some_and(|a| a.iter().any(|x| x == v))
        {
            return Err("当前 FastMuse 版本不支持选择激活精度，请更新引擎或切换到自动。".into());
        }
    }
    let path = model.entry(&path);
    if opts.vision.as_deref() == Some("on")
        && (desc["limits"]["vision"] != true || model.quant.starts_with("GGUF"))
    {
        return Err("此引擎构建或权重不支持图片输入。".into());
    }
    let (all, available) = reserved.resources(pid)?;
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
    let q4_single = kind == "fastq4" && (strict || opts.resident > 0);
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
        let mut view = match opts.search_context(&mut input, |request| {
            probe(
                &program,
                kind,
                Some((&path, request, model.draft.as_deref())),
            )
        }) {
            Ok(v) => v,
            Err(_) if best.is_some() => break,
            Err(e) => return Err(e),
        };
        let plans = view["plans"].as_array().unwrap();
        let rank = opts.rank(&view);
        if best.as_ref().is_some_and(|b| rank <= opts.rank(&b.view)) {
            break;
        }
        let (context, concurrency) = opts.targets(&view);
        let (slots, length, gpu) = rank;
        let satisfied = gpu && length == context && slots == concurrency;
        let commands = plans
            .iter()
            .map(|p| super::launch::command(&model.id, &options, p))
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
    best.ok_or_else(|| "没有可行的启动方案".into())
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
                plan(
                    model,
                    program,
                    path,
                    intent.options,
                    pid,
                    intent.single,
                    reserved,
                )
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
    ) -> Result<Selected> {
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
        let fresh = probe(
            program,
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
        // The Launch v1 table is on-demand for Qwen PLE and mmap Engram.
        // CPU Engram is copied at startup and stays in the read estimate.
        let mapped_bytes = if model.kind() == "fastq4"
            || (matches!(model.kind(), "fastdsv41" | "fasthy4flash") && input["engram"] != "cpu")
        {
            fresh["weights_mib"]["table"]
                .as_u64()
                .unwrap_or(0)
                .saturating_mul(1 << 20)
        } else {
            0
        };
        Ok(Selected {
            mapped_bytes,
            options,
            input,
            plan: selected,
            visible,
            devices,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const GPUS: &str = "0, GPU-aaaa, A, 24000, 18000, 8.9\n1, GPU-bbbb, B, 72000, 4000, 12.0";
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
