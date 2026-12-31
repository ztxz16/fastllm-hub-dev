//! Guided setup is owned by the running node. Downloads persist, permission
//! to start inference does not survive a restart or a paused transfer.
use super::{parse, planner, Model, Start, Studio};
use crate::catalog::Result;
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    path::PathBuf,
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

#[derive(Default)]
pub(super) struct Advisor {
    worker: Option<JoinHandle<Value>>,
    result: Option<(Instant, Value)>,
    key: String,
}

fn signature(models: &[Model]) -> String {
    models.iter().map(Model::fingerprint).collect()
}

// These are estimates for the catalogue layouts, in MiB. Exclude
// disk-backed embedding tables. Budget the full expert set in host memory
// for hybrid inference, not just the portion that spills out of VRAM.
fn estimate(m: &Model, cards: &[u32], host: u32, hybrid: bool, dual: bool) -> Value {
    let size = m.size().div_ceil(1 << 20) as u32;
    let mib = 1024;
    let (mapped, experts, reserve, base, min_gpu) = match m.id.as_str() {
        "fastq4" => (19 * mib, 18 * mib, 4 * mib, 3 * mib, 8 * mib),
        "fastq4-fp8" => (19 * mib, 31 * mib, 4 * mib, 3 * mib, 8 * mib),
        Model::LOCAL_QWEN => (38 * mib, 61 * mib, 6 * mib, 3 * mib, 12 * mib),
        "fastnano" => (0, 52 * mib, 5 * mib, 3 * mib, 11 * mib),
        "muse-30b-w8a8" => {
            return json!({"level":"review","reason":"仅支持 SM75 双卡。无法直连时可通过主存中转。"})
        }
        _ if m.kind() == "fastmuse" => (0, 0, 3 * mib, 1280, 1536),
        _ if m.kind() == "fastq4" && m.format() == Some("gguf") => {
            let table = if m.id.starts_with("qwen4-gsq-") {
                20 * mib
            } else {
                10 * mib
            };
            (
                table,
                size.saturating_sub(table + 4 * mib),
                5 * mib,
                3 * mib,
                8 * mib,
            )
        }
        _ if m.kind() == "fastdsv41" && m.format() == Some("gguf") => {
            return json!({"level":"review","reason":"大容量 GGUF 混推，需按分片检查主存、专家缓存和 Engram 磁盘空间。"})
        }
        "fastdsv41" => (183 * mib, 265 * mib, 13 * mib, 13 * mib, 20 * mib),
        // Official INT4 has four mmap Engram shards and 41 routed layers.
        // Do not use these estimates for externally supplied checkpoints.
        "fasthy4flash" if !m.local() && m.quant == "INT4" => {
            (118 * mib, 71 * mib, 5 * mib, 6 * mib, 16 * mib)
        }
        _ => {
            return json!({"level":"review","reason":"启动前会读取本地权重信息，自动匹配显卡和内存。"})
        }
    };
    let full = size.saturating_sub(mapped).saturating_add(reserve);
    let gpu = cards[0];
    let dense = m.kind() == "fastmuse";
    let mapped_cache = m.kind() == "fastdsv41";
    let pair = dual && cards.len() >= 2 && cards[1] >= full.saturating_sub(experts / 2) + 512;
    let (level, reason, required) = if dense && gpu < size {
        (
            "blocked",
            "此模型需要单卡容纳权重，不支持专家混推或多卡。",
            base,
        )
    } else if host < base || gpu < min_gpu {
        (
            "review",
            "显存或主存预算偏低，建议先释放资源",
            if !dense && (gpu < full || mapped_cache) {
                base + experts
            } else {
                base
            },
        )
    } else if !mapped_cache && (gpu >= full || pair) {
        (
            "gpu",
            if gpu >= full {
                "预计单卡运行"
            } else {
                "预计双卡运行"
            },
            base,
        )
    } else if hybrid
        && !dense
        && host >= base + experts
        && gpu >= full.saturating_sub(experts).max(min_gpu)
    {
        ("hybrid", "预计使用 CPU + GPU 混推", base + experts)
    } else if hybrid && !dense {
        (
            "review",
            "混推资源可能不足，需根据实际权重复核",
            base + experts,
        )
    } else {
        ("review", "单卡剩余空间有限，需复核上下文和工作区", base)
    };
    json!({"level":level,"reason":reason,"host_mib":required,"full_gpu_mib":full})
}

fn assess(m: &Model, desc: &Value, devices: &[planner::Gpu], host: u32) -> Result<Value> {
    m.check_format(desc)?;
    if m.format() == Some("w8a8")
        && devices
            .iter()
            .filter(|g| g.sm == 75 && planner::supports_sm(desc, 75))
            .count()
            < 2
    {
        return Err("此版本需要两张 SM75 显卡。".into());
    }
    let (cards, capacity) = planner::capacity(desc, devices, host)?;
    // HY supports hybrid execution even though it has no manual per-expert controls.
    let hybrid = m.kind() == "fasthy4flash"
        || (m.kind() != "fastmuse" && desc["limits"]["experts"] != false);
    let dual = m.kind() != "fastmuse" && desc["parallel"].as_array().is_some_and(|v| !v.is_empty());
    let mut row = estimate(m, &cards, host, hybrid, dual);
    row["capacity"] = capacity;
    Ok(row)
}

fn inspect(
    models: Vec<Model>,
    programs: BTreeMap<&'static str, PathBuf>,
    _home: PathBuf,
    reserved: planner::Reservations,
) -> Value {
    let mut simulations = BTreeMap::new();
    for m in models.iter().filter(|m| m.is_text_target()) {
        let budgets = [8, 11, 12, 16, 20, 24, 32, 48, 64, 80, 96];
        let values: BTreeMap<_, _> = budgets
            .into_iter()
            .map(|n| {
                (
                    n,
                    estimate(m, &[n * 1024], u32::MAX, m.kind() != "fastmuse", false),
                )
            })
            .collect();
        simulations.insert(&m.id, values);
    }
    let (devices, host) = match reserved.resources(None) {
        Ok(v) => v,
        Err(e) => {
            return json!({"simulations":simulations,"error":format!("未能读取可用 NVIDIA GPU 和主存。请检查显卡驱动和设备权限。{e}")})
        }
    };
    let gpus = devices
        .iter()
        .map(|g| json!({"name":g.name,"sm":g.sm,"total":g.total,"available":g.available()}))
        .collect::<Vec<_>>();
    let mut rows = BTreeMap::new();
    let mut descriptions = BTreeMap::new();
    #[cfg(feature = "release-tools")]
    let offers = std::sync::OnceLock::new();
    #[cfg(feature = "release-tools")]
    let mut versions = BTreeMap::new();
    let sms: Vec<_> = devices.iter().map(|g| g.sm).collect();
    for m in models.iter().filter(|m| m.is_text_target()) {
        let kind = m.kind();
        let target = programs
            .get(kind)
            .map(|p| {
                planner::choose_program(p, kind, &devices, &[], m.format() == Some("w8a8"), false)
            })
            .transpose();
        let mut check = || -> Result<Value> {
            let (desc, package) = if let Some(program) = target.as_ref().map_err(Clone::clone)? {
                (
                    descriptions
                        .entry(program.clone())
                        .or_insert_with(|| planner::describe(program, kind, &m.family))
                        .clone()?,
                    Value::Null,
                )
            } else {
                #[cfg(feature = "release-tools")]
                {
                    let catalog = offers
                        .get_or_init(|| super::updates::Offers::read(&_home))
                        .as_ref()
                        .map_err(Clone::clone)?;
                    let package = catalog.engine(kind, &sms)?;
                    (json!({"sm":package["sm"]}), package)
                }
                #[cfg(not(feature = "release-tools"))]
                {
                    return Err("当前节点没有安装匹配引擎，也不包含组件安装功能。".into());
                }
            };
            let mut row = assess(m, &desc, &devices, host)?;
            row["package"] = package;
            Ok(row)
        };
        let mut row = check().unwrap_or_else(|e| json!({"level":"blocked","reason":e}));
        // An older engine may fail the format probe. Keep its identity for upgrade advice.
        #[cfg(feature = "release-tools")]
        if let Ok(Some(program)) = &target {
            row["engine_build"] = versions
                .entry(program.clone())
                .or_insert_with(|| {
                    super::updates::engine_build(&_home, kind, program).unwrap_or(Value::Null)
                })
                .clone();
        }
        row["snapshot"] = json!(m.fingerprint());
        rows.insert(&m.id, row);
    }
    let pins = super::support::snapshots();
    let mut builds = BTreeMap::new();
    let support: BTreeMap<_, _> = models
        .iter()
        .filter(|m| !m.local())
        .map(|m| {
            let kind = m.kind();
            let target = programs.get(kind).and_then(|p| {
                planner::choose_program(p, kind, &devices, &[], m.format() == Some("w8a8"), false)
                    .ok()
            });
            let desc = target
                .as_ref()
                .and_then(|p| descriptions.get(p))
                .and_then(|r| r.as_ref().ok());
            let build = pins.contains_key(&m.id)
                && target.is_some_and(|p| {
                    *builds
                        .entry(p.clone())
                        .or_insert_with(|| super::support::verified_build(kind, &p))
                });
            let status = super::support::status(m, &sms, desc, build, &pins);
            (&m.id, json!({"revision":m.revision,"status":status}))
        })
        .collect();
    json!({"simulations":simulations,"gpus":gpus,"host_mib":host,"models":rows,"support":support,"ticket":uuid::Uuid::new_v4().to_string()})
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Request {
    id: String,
    ticket: String,
    storage: Option<String>,
    draft_revision: Option<String>,
    shared: Option<Shared>,
}

// Only structured Launch v1 fields survive share-code decoding. The sender
// never supplies paths, device IDs, packages or command lines.
#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Shared {
    revision: Option<String>,
    draft_revision: Option<String>,
    options: Value,
    mode: String,
    draft: u32,
    peak: u32,
    host: u32,
}
impl Shared {
    fn single(&self) -> bool {
        !matches!(self.options["parallel"].as_str(), Some("tp" | "pp"))
    }
    fn validate(&self, m: &Model, managed: bool) -> Result<()> {
        let o = &self.options;
        super::launch::validate(o)?;
        m.check_activation(o["precision"].as_str())?;
        if self
            .revision
            .as_ref()
            .is_some_and(|r| r != &m.revision || !managed)
        {
            return Err("无法确认分享的权重版本，请改用启动预览。".into());
        }
        let dynamic =
            m.kind() == "fastmuse" && o["speculative"] == "dflash2" && o["draft_tokens"] == 0;
        if o.get("devices").is_some()
            || o["engine"] != m.kind()
            || !matches!(self.mode.as_str(), "gpu" | "hybrid")
            || !matches!(o["prefix_cache"].as_str(), Some("on" | "off"))
            || !matches!(
                o["speculative"].as_str(),
                Some("off" | "mtp" | "dflash2" | "dspark" | "dfly")
            )
            || ["context", "concurrency", "chunk"]
                .iter()
                .any(|k| o[*k].as_u64().unwrap_or(0) == 0)
            || self.draft > 8
            || (self.draft == 0) != (o["speculative"] == "off")
            || (!dynamic && o["draft_tokens"] != self.draft)
            || self.peak == 0
            || self.peak > 1048576
            || self.host > 16777216
        {
            return Err("分享参数不完整或与模型不兼容".into());
        }
        Ok(())
    }
    fn check(&self, capacity: &Value) -> Result<()> {
        let o = &self.options;
        for k in ["context", "concurrency", "chunk", "threads", "draft_tokens"] {
            let actual = if k == "draft_tokens" {
                self.draft.into()
            } else {
                o[k].as_u64().unwrap_or_default()
            };
            if capacity["limits"][k]
                .as_u64()
                .is_some_and(|max| actual > max)
            {
                return Err(format!("分享参数 {k} 超出引擎支持范围"));
            }
        }
        if o["vision"] == "on" && capacity["limits"]["vision"] == false {
            return Err("此引擎版本不支持图片输入".into());
        }
        if o["resident"].as_u64().unwrap_or_default() > 0 && capacity["limits"]["resident"] == false
        {
            return Err("此引擎版本不支持常驻 KV 设置".into());
        }
        if o["engram"] == "cpu"
            && capacity["engram"]
                .as_array()
                .is_some_and(|a| !a.contains(&o["engram"]))
        {
            return Err("此引擎版本不支持常驻 N-gram".into());
        }
        for k in ["parallel", "speculative", "precision", "memory", "kv"] {
            if let Some(v) = o[k].as_str().filter(|v| !matches!(*v, "auto" | "off")) {
                if capacity[k].as_array().is_some_and(|a| !a.contains(&o[k])) {
                    return Err(format!("当前引擎不支持分享参数 {k}={v}"));
                }
            }
        }
        let cards = if self.single() { 1 } else { 2 };
        let gpu = capacity["gpus"][cards - 1]["available"]
            .as_u64()
            .ok_or("兼容显卡数量不足")?;
        let ram = capacity["host_mib"].as_u64().ok_or("缺少主存预算")?;
        if gpu < u64::from(self.peak).max(o["gpu_mib"].as_u64().unwrap_or(0))
            || ram < u64::from(self.host).max(o["host_mib"].as_u64().unwrap_or(0))
        {
            return Err("当前可用显存或主存低于分享配置要求，请调整启动方案。".into());
        }
        Ok(())
    }
    fn matches(&self, p: &Value) -> bool {
        // The planner already verifies all locked Launch fields. Check the
        // resolved defaults and dynamic window as well before auto-start.
        let o = &self.options;
        p["mode"] == self.mode
            && p["draft_tokens"] == self.draft
            && p["parallel"] == o["parallel"].as_str().unwrap_or("single")
            && p["resident"].as_u64().unwrap_or(0) == o["resident"].as_u64().unwrap_or(0)
            && ["memory", "kv", "precision", "threshold"].iter().all(|&k| {
                let v = p[k].as_str().filter(|v| *v != "native").unwrap_or("auto");
                o[k].as_str().unwrap_or("auto") == v
            })
    }
}

enum Stage {
    #[cfg(feature = "release-tools")]
    Installing,
    Checking(JoinHandle<Result<()>>),
    Downloading,
    Planning(String),
    Failed(String),
}
pub(super) struct Setup {
    request: Request,
    token: String,
    stage: Stage,
    snapshot: String,
    installed: bool,
    draft: Option<String>,
}
impl Setup {
    pub(super) fn running(&self) -> bool {
        !matches!(self.stage, Stage::Failed(_))
    }
    pub(super) fn view(&self) -> Value {
        let stage = match &self.stage {
            #[cfg(feature = "release-tools")]
            Stage::Installing => "installing",
            Stage::Checking(_) => "checking",
            Stage::Downloading => "downloading",
            Stage::Planning(_) => "planning",
            Stage::Failed(e) => {
                return json!({"id":self.request.id,"token":self.token,"stage":"failed","error":e,"shared":self.request.shared.is_some()})
            }
        };
        json!({"id":self.request.id,"token":self.token,"stage":stage})
    }
}
impl Studio {
    pub(super) fn advice(&mut self, refresh: bool) -> Result<Value> {
        let a = &mut self.advisor;
        if a.worker.as_ref().is_some_and(|j| j.is_finished()) {
            let value = a
                .worker
                .take()
                .unwrap()
                .join()
                .map_err(|_| "环境探测异常退出")?;
            a.result = Some((Instant::now(), value));
        }
        let key = signature(&self.models);
        if let Some((at, view)) = &a.result {
            if a.key == key && !refresh && at.elapsed() < Duration::from_secs(120) {
                return Ok(view.clone());
            }
        }
        if a.worker.is_none() {
            a.key = key;
            a.result = None;
            let models = self
                .models
                .iter()
                .filter(|m| self.visible_model(m))
                .cloned()
                .collect();
            let programs = self.programs.clone();
            let home = self.home.clone();
            let reserved = self.media.reservations();
            self.advisor.worker = Some(thread::spawn(move || {
                inspect(models, programs, home, reserved)
            }));
        }
        Ok(json!({"checking":true}))
    }
    fn setup_check(&self, m: &Model, shared: Option<Shared>) -> Result<Stage> {
        let program = self
            .programs
            .get(m.kind())
            .ok_or("节点没有可用引擎")?
            .clone();
        let m = m.clone();
        let reserved = self.media.reservations();
        Ok(Stage::Checking(thread::spawn(move || {
            let (gpus, host) = reserved.resources(None)?;
            let program = planner::choose_program(
                &program,
                m.kind(),
                &gpus,
                &[],
                m.format() == Some("w8a8"),
                false,
            )?;
            let desc = planner::describe(&program, m.kind(), &m.family)?;
            let row = assess(&m, &desc, &gpus, host)?;
            if row["level"] == "blocked" {
                return Err(row["reason"].as_str().unwrap_or("当前节点资源不足").into());
            }
            if let Some(s) = shared {
                s.check(&row["capacity"])?;
            }
            Ok(())
        })))
    }
    pub(super) fn begin_setup(&mut self, params: Value) -> Result<()> {
        let req: Request = parse(params)?;
        if self.setup.as_ref().is_some_and(Setup::running)
            || self.engine.is_some()
            || self.loading.is_some()
            || self.agents.studio_busy()
        {
            return Err("请先结束当前模型或准备任务，不会自动切换。".into());
        }
        #[cfg(feature = "release-tools")]
        if self.updates.task.is_some() {
            return Err("请等待更新完成".into());
        }
        let row = self
            .advisor
            .result
            .as_ref()
            .filter(|(at, v)| at.elapsed() < Duration::from_secs(300) && v["ticket"] == req.ticket)
            .and_then(|(_, v)| v["models"].get(&req.id))
            .ok_or("方案已过期，请重新检查设备")?
            .clone();
        let m = self
            .models
            .iter()
            .find(|m| m.id == req.id && m.is_text_target() && row["snapshot"] == m.fingerprint())
            .cloned()
            .ok_or("模型已变化，请重新检查")?;
        if row["level"] == "blocked"
            || self.failed_checks.contains_key(&m.id)
            || self.downloads.pending(&m.id)
        {
            return Err("当前模型暂不可自动启动，请检查节点和文件。".into());
        }
        let installed = m.installed(&m.path(&self.dir));
        if !installed && (m.local() || m.path(&self.dir).exists()) {
            return Err("已有权重不完整，请先检查或修复。".into());
        }
        if let Some(s) = &req.shared {
            s.validate(&m, !installed || m.managed(&self.dir))?;
            s.check(&row["capacity"])?;
            let needs = m.draft_id().is_some() && s.options["speculative"] == m.external_spec();
            if let Some(expected) = &s.draft_revision {
                if !needs
                    || !crate::catalog::digest(expected, 40)
                    || (req.draft_revision.as_ref() != Some(expected)
                        && self.draft_revision(&self.with_draft(&m)).as_ref() != Some(expected))
                {
                    return Err("分享的草稿版本和本机不一致，请手动检查。".into());
                }
            }
            if needs && self.with_draft(&m).draft.is_none() && req.draft_revision.is_none() {
                return Err("缺少匹配的推测草稿，请重新导入配置。".into());
            }
            if !needs && req.draft_revision.is_some() {
                return Err("分享配置未使用外部草稿".into());
            }
        }
        let draft = if let Some(rev) = &req.draft_revision {
            Some(
                self.models
                    .iter()
                    .find(|d| {
                        Some(d.id.as_str()) == m.draft_id()
                            && !d.local()
                            && &d.revision == rev
                            && !d.installed(&d.path(&self.dir))
                    })
                    .ok_or("草稿已变化")?
                    .id
                    .clone(),
            )
        } else {
            None
        };
        let snapshot = m.fingerprint();
        let space = Some(row["package"]["space"].as_u64().unwrap_or_default());
        self.setup_downloads(&req, &m.revision, installed, draft.as_deref(), space)?;
        #[cfg(feature = "release-tools")]
        let stage = if let Some(id) = row["package"]["id"].as_str() {
            if self.programs.contains_key(m.kind()) {
                return Err("引擎已变化，请重新检查".into());
            }
            self.install_for_setup(
                id.into(),
                row["package"]["digest"].as_str().unwrap_or_default().into(),
            )?;
            Stage::Installing
        } else {
            self.setup_check(&m, req.shared.clone())?
        };
        #[cfg(not(feature = "release-tools"))]
        let stage = self.setup_check(&m, req.shared.clone())?;
        self.engine_error = None;
        self.setup = Some(Setup {
            request: req,
            stage,
            installed,
            draft,
            token: uuid::Uuid::new_v4().to_string(),
            snapshot,
        });
        Ok(())
    }
    pub(super) fn cancel_setup(&mut self, id: String) -> Result<()> {
        if !self.setup.as_ref().is_some_and(|s| s.token == id) {
            return Err("任务已变化".into());
        }
        self.setup = None;
        Ok(())
    }
    // Preview and enqueue exactly the same weight set, even when the main
    // model was installed earlier and only its draft is missing.
    fn setup_downloads(
        &mut self,
        req: &Request,
        revision: &str,
        installed: bool,
        draft: Option<&str>,
        preview_space: Option<u64>,
    ) -> Result<()> {
        let storage = req.storage.as_deref();
        if !installed {
            self.admit(
                &req.id,
                revision,
                storage,
                req.draft_revision.as_deref(),
                preview_space,
            )
        } else if let (Some(id), Some(rev)) = (draft, req.draft_revision.as_deref()) {
            self.admit(id, rev, storage, None, preview_space)
        } else {
            Ok(())
        }
    }
    pub(super) fn advance_setup(&mut self) {
        let Some(mut s) = self.setup.take() else {
            return;
        };
        if s.running() {
            match self.step_setup(&mut s) {
                Ok(true) => return,
                Ok(false) => {}
                Err(e) => s.stage = Stage::Failed(e),
            }
        }
        self.setup = Some(s);
    }
    fn step_setup(&mut self, s: &mut Setup) -> Result<bool> {
        let req = &s.request;
        let m = self
            .models
            .iter()
            .find(|m| m.id == req.id)
            .ok_or("模型已移除")?;
        if self.engine.is_some() || self.loading.is_some() || m.fingerprint() != s.snapshot {
            return Err("节点或模型已变化，已取消自动启动。".into());
        }
        match &s.stage {
            #[cfg(feature = "release-tools")]
            Stage::Installing => {
                if self.setup_install_done()? {
                    s.stage = self.setup_check(m, req.shared.clone())?;
                }
            }
            Stage::Checking(job) => {
                if !job.is_finished() {
                    return Ok(false);
                }
                let Stage::Checking(job) = std::mem::replace(&mut s.stage, Stage::Downloading)
                else {
                    unreachable!()
                };
                job.join().map_err(|_| "引擎检查中断")??;
                self.setup_downloads(
                    req,
                    &m.revision.clone(),
                    s.installed,
                    s.draft.as_deref(),
                    None,
                )?;
                if !s.installed {
                    s.snapshot = self
                        .models
                        .iter()
                        .find(|m| m.id == req.id)
                        .ok_or("模型已移除")?
                        .fingerprint();
                }
            }
            Stage::Downloading => {
                let mut complete = s.installed || self.downloads.await_download(m)?;
                if let Some(id) = &s.draft {
                    let d = self
                        .models
                        .iter()
                        .find(|d| d.id == *id)
                        .ok_or("草稿已移除")?;
                    complete &= self.downloads.await_download(d)?;
                }
                if !complete {
                    return Ok(false);
                }
                let (model, program, path) = self.resolve(&req.id)?;
                if (s.draft.is_some()
                    || req.shared.as_ref().is_some_and(|p| {
                        model.draft_id().is_some()
                            && p.options["speculative"] == model.external_spec()
                    }))
                    && model.draft.is_none()
                {
                    return Err("草稿不可用，请检查文件".into());
                }
                let options = if let Some(shared) = &req.shared {
                    shared.validate(&model, model.managed(&self.dir))?;
                    if shared.draft_revision.is_some()
                        && shared.draft_revision != self.draft_revision(&model)
                    {
                        return Err("无法核对已安装的草稿版本，请重新检查配置。".into());
                    }
                    shared.options.clone()
                } else if s.draft.is_some() {
                    json!({"speculative":model.external_spec()})
                } else {
                    json!({})
                };
                let mut intent: planner::Intent = parse(json!({"id":req.id,"options":options}))?;
                intent.single = req.shared.as_ref().is_some_and(Shared::single);
                let result = self.planner.begin(
                    self.home.clone(),
                    intent,
                    model,
                    program,
                    path,
                    None,
                    self.media.reservations(),
                )?;
                s.stage = Stage::Planning(parse(result["plan_id"].clone())?);
            }
            Stage::Planning(key) => {
                let v = self.planner.read(key)?;
                if v["status"] == "planning" {
                    return Ok(false);
                }
                if v["plans"][0].is_null() {
                    let gpu = v["gpu_short_mib"].as_u64().unwrap_or_default();
                    let host = v["host_short_mib"].as_u64().unwrap_or_default();
                    let mut reasons = Vec::new();
                    if gpu > 0 {
                        reasons.push(format!("每卡显存还需 {gpu} MiB"));
                    }
                    if host > 0 {
                        reasons.push(format!("主存还需 {host} MiB"));
                    }
                    if reasons.is_empty() {
                        reasons.push("没有满足当前参数的方案".into());
                    }
                    return Err(format!("{}。请在启动配置中调整。", reasons.join("，")));
                }
                let candidate = if let Some(shared) = &req.shared {
                    v["plans"]
                        .as_array()
                        .and_then(|plans| plans.iter().position(|p| shared.matches(p)))
                        .ok_or(
                            "本机可行方案与分享配置不一致，已保留文件。请在启动配置中确认差异。",
                        )?
                } else {
                    0
                };
                self.start_engine(
                    Start {
                        id: req.id.clone(),
                        plan_id: Some(key.clone()),
                        candidate: Some(candidate),
                        preset: None,
                        context: None,
                    },
                    Some(s.token.clone()),
                )?;
                return Ok(true);
            }
            Stage::Failed(_) => {}
        }
        Ok(false)
    }
}
