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
#[derive(Default, Deserialize, Serialize)]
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
    id: u32,
    pub(super) name: String,
    pub(super) sm: u32,
    pub(super) total: u32,
    free: u32,
    reclaim: u32,
    #[serde(skip)]
    uuid: String,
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
            .min(self.total * 9 / 10)
    }
}

fn gpus(rows: &str, apps: &str, pid: Option<u32>, visible: Option<&str>) -> Result<Vec<Gpu>> {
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
fn host() -> Result<u32> {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut s = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as _,
        ..Default::default()
    };
    if unsafe { GlobalMemoryStatusEx(&mut s) } == 0 {
        return Err(err(std::io::Error::last_os_error()));
    }
    Ok((s.ullAvailPhys >> 20) as u32)
}
#[cfg(not(windows))]
fn host() -> Result<u32> {
    std::fs::read_to_string("/proc/meminfo")
        .map_err(err)?
        .lines()
        .find_map(|l| {
            l.strip_prefix("MemAvailable:")?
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
pub(super) fn resources(pid: Option<u32>) -> Result<(Vec<Gpu>, u32)> {
    Ok((devices(pid)?, host_budget()?))
}
pub(super) fn host_budget() -> Result<u32> {
    Ok(host()?.saturating_sub(2048))
}
pub(super) fn devices(pid: Option<u32>) -> Result<Vec<Gpu>> {
    let smi = |query: &str| {
        run(
            Command::new("nvidia-smi").args([query, "--format=csv,noheader,nounits"]),
            None,
        )
    };
    let rows = smi("--query-gpu=index,uuid,name,memory.total,memory.free,compute_cap")?;
    let apps = if pid.is_some() {
        smi("--query-compute-apps=gpu_uuid,pid,used_gpu_memory").unwrap_or_default()
    } else {
        String::new()
    };
    let mask = env::var_os("CUDA_VISIBLE_DEVICES");
    gpus(
        &rows,
        &apps,
        pid,
        mask.as_ref().map(|s| s.to_str().unwrap_or("")),
    )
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
    ) -> Result<Value> {
        let kind = model.kind();
        let Some(program) = program.cloned() else {
            return Ok(
                json!({"warning":format!("此节点未安装 {kind}。请在运行管理的更新中心安装兼容引擎。")}),
            );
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
                let (devices, host) = resources(pid)?;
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
    valid_number("context", 2048, 1048576)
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
fn plan(
    model: Model,
    program: PathBuf,
    path: PathBuf,
    opts: Options,
    pid: Option<u32>,
    single: bool,
) -> Result<Preview> {
    let kind = model.kind();
    if opts
        .engine
        .as_deref()
        .is_some_and(|k| k != "auto" && k != kind)
    {
        return Err("所选引擎与模型架构不兼容".into());
    }
    let desc = describe(&program, kind, &model.family)?;
    if opts.vision.as_deref() == Some("on")
        && (desc["limits"]["vision"] != true || model.quant == "GGUF")
    {
        return Err("此引擎构建或权重不支持图片输入。".into());
    }
    let (all, available) = resources(pid)?;
    let fits = |g: &&Gpu| g.supported_by(&desc);
    let auto = opts.devices.is_empty();
    let dual = opts.parallel.as_deref().is_some_and(|p| p != "auto");
    let parallel = desc["parallel"].as_array().ok_or("引擎未声明并行能力")?;
    let max_cards = if single || parallel.is_empty() { 1 } else { 2 };
    if opts.devices.len() > max_cards
        || (dual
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
    if devices.is_empty() || (dual && devices.len() != 2) {
        return Err(format!("可用 GPU 数量不足，要求 SM {}", desc["sm"]));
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
        let mut view = match probe(
            &program,
            kind,
            Some((&path, &input, model.draft.as_deref())),
        ) {
            Ok(v) => v,
            Err(_) if best.is_some() => break,
            Err(e) => return Err(e),
        };
        let plans = view["plans"].as_array().ok_or("引擎没有返回候选方案")?;
        if plans.len() > 3 || plans.iter().any(|p| !consistent(p, &input)) {
            return Err("引擎方案与固定参数或资源限制不一致".into());
        }
        let full = plans.first().is_some_and(|p| p["mode"] == "gpu");
        if best
            .as_ref()
            .is_some_and(|b| b.view["plans"][0].is_object())
            && !full
        {
            break;
        }
        let commands = plans
            .iter()
            .map(|p| super::launch::command(&model.id, &options, p))
            .collect::<Result<Vec<_>>>()?;
        view["commands"] = json!(commands);
        view["description"] = desc.clone();
        view["hardware"] = json!(all);
        view["devices"] = json!(chosen.iter().map(|g| g.id).collect::<Vec<_>>());
        view["gpu_mib"] = input["gpu_mib"].clone();
        view["host_mib"] = input["host_mib"].clone();
        best = Some(Preview {
            view,
            options: options.clone(),
            input: input.clone(),
            devices: chosen.to_vec(),
        });
        if full || opts.memory.as_deref() == Some("strict") || opts.resident > 0 {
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
                plan(model, program, path, intent.options, pid, intent.single)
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
        key: &str,
        index: usize,
        model: &Model,
        pid: Option<u32>,
        program: &Path,
        path: &Path,
    ) -> Result<Selected> {
        self.prune();
        let pos = self
            .0
            .iter()
            .position(|e| e.key == key && e.model == model.id && e.pid == pid)
            .ok_or("模型已切换或方案已过期，请刷新")?;
        let p = self.0[pos].preview.as_ref().ok_or("请先预览方案")?;
        let selected = p.view["plans"].get(index).ok_or("无效的方案编号")?.clone();
        let (current, host) = resources(pid)?;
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
            Some((path, &p.input, model.draft.as_deref())),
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
            ("cards", json!(2)),
        ] {
            let mut locked = input.clone();
            locked[k] = v;
            assert!(!consistent(&p, &locked));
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
