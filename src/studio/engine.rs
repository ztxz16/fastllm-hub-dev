use super::{
    err,
    native::{Capabilities, Probe, ROUTES},
    ChildGuard,
};
use crate::catalog::Result;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    fs::{self, File},
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};

#[derive(Clone)]
pub struct Launch {
    pub build: Value,
    pub setup_token: Option<String>,
    pub draft: Option<PathBuf>,
    pub kind: String,
    pub id: String,
    pub program: PathBuf,
    pub path: PathBuf,
    pub context: u32,
    pub log: PathBuf,
    pub plan: Option<super::planner::Selected>,
}
#[derive(Clone, Copy, Default)]
pub struct Endpoint {
    pub port: u16,
    // Attached services manage their own defaults.
    pub top_k: Option<u32>,
}
pub struct Engine {
    pub caps: Option<Capabilities>,
    pub reasoning_efforts: &'static [&'static str],
    pub native: Probe,
    pub child: Option<ChildGuard>,
    pub _weights: Vec<File>,
    pub endpoint: Endpoint,
    pub launch: Launch,
    pub instance: uuid::Uuid,
    pub loaded_ms: u64,
    pub device: String,
    pub kv: Option<serde_json::Value>,
}

// Advertise only distinct choices. Omission always preserves the engine default.
pub(super) fn reasoning_efforts(kind: &str, path: Option<&Path>) -> &'static [&'static str] {
    match kind {
        "fastmuse" if path.is_some_and(glimmer15) => &["none", "low", "medium", "high", "xhigh"],
        "fastmuse" => &["none", "low", "medium", "high"],
        "fastnano" => &["low", "high", "max"],
        "fastdsv41" => &["none", "low", "high", "max"],
        "fasthy4flash" => &["none", "high"],
        "fastq4" => match path {
            // Q4 maps medium to high with tiktoken and high to xhigh with HF.
            Some(p) if p.is_file() || p.join("tiktoken.model").is_file() => {
                &["none", "low", "high", "xhigh"]
            }
            Some(_) => &["none", "low", "medium", "xhigh"],
            None => &["none", "low", "high"],
        },
        _ => &[],
    }
}

fn glimmer15(path: &Path) -> bool {
    let dir = if path.is_file() {
        path.parent().unwrap_or(path)
    } else {
        path
    };
    let mut template = String::new();
    if File::open(dir.join("chat_template.jinja"))
        .and_then(|file| file.take(1 << 20).read_to_string(&mut template))
        .is_ok()
    {
        return template.contains("reasoning_effort_map") && template.contains("xhigh");
    }
    if let Ok(file) = File::open(dir.join("config.json")) {
        if let Ok(cfg) = serde_json::from_reader::<_, Value>(file.take(1 << 20)) {
            if let Some(limit) = cfg["text_config"]["max_position_embeddings"].as_u64() {
                return limit == 1_048_576;
            }
        }
    }
    // A standalone GGUF may have no sidecar files.
    path.file_name()
        .is_some_and(|s| s.to_string_lossy().contains("1.5"))
}

#[test]
fn muse_effort_uses_checkpoint_metadata_before_directory_name() {
    let dir = std::env::temp_dir().join(format!("muse-1.5-{}", uuid::Uuid::new_v4()));
    fs::create_dir(&dir).unwrap();
    let efforts = || reasoning_efforts("fastmuse", Some(&dir));
    assert!(efforts().contains(&"xhigh"));
    let config = dir.join("config.json");
    fs::write(&config, r#"{"text_config":{"max_position_embeddings":131072}}"#).unwrap();
    assert!(!efforts().contains(&"xhigh"));
    fs::write(&config, r#"{"text_config":{"max_position_embeddings":1048576}}"#).unwrap();
    assert!(efforts().contains(&"xhigh"));
    fs::write(dir.join("chat_template.jinja"), "legacy").unwrap();
    assert!(!efforts().contains(&"xhigh"));
    fs::remove_dir_all(dir).unwrap();
}

pub(super) fn client(seconds: u64) -> ureq::Agent {
    ureq::Agent::config_builder()
        .proxy(None)
        .max_redirects(0)
        .timeout_global(Some(Duration::from_secs(seconds)))
        .timeout_connect(Some(Duration::from_secs(2)))
        .timeout_per_read(Some(Duration::from_secs(seconds.min(90))))
        .build()
        .into()
}
impl Engine {
    pub fn validate_effort(&self, effort: Option<&str>) -> Result<()> {
        if effort.is_some_and(|value| !self.reasoning_efforts.contains(&value)) {
            return Err("当前模型不支持所选思考强度，请重新选择或使用默认值".into());
        }
        Ok(())
    }

    pub fn supports(&self, route: &str) -> bool {
        self.native_protocol(route)
            || (crate::protocol::translates(route) && self.native_protocol("chat/completions"))
    }
    pub fn native_protocol(&self, route: &str) -> bool {
        self.caps.as_ref().map_or_else(
            || ROUTES.contains(&route),
            |c| c.protocols.iter().any(|s| s == route),
        )
    }
}
impl Launch {
    fn spawn(&self, retry: bool) -> Result<(ChildGuard, u16)> {
        let mut cmd = super::models::engine_command(&self.program)?;
        if self.kind == "fastdsv41" {
            let home = self.log.parent().ok_or("缺少 Hub 数据目录")?;
            super::engram::prepare(&mut cmd, &self.path, home)?;
        }
        super::Model::set_draft(&mut cmd, &self.kind, self.draft.as_deref());
        super::hidden(&mut cmd);
        let listener = TcpListener::bind(("127.0.0.1", 0)).map_err(err)?;
        let port = listener.local_addr().map_err(err)?.port();
        let log = if retry {
            let mut log = fs::OpenOptions::new()
                .append(true)
                .open(&self.log)
                .map_err(err)?;
            let plan = self.plan.as_ref().ok_or("缺少重试方案")?;
            writeln!(
                log,
                "\nHub: retry after CUDA OOM, GPU budget {} MiB",
                plan.input["gpu_mib"]
            )
            .map_err(err)?;
            log
        } else {
            File::create(&self.log).map_err(err)?
        };
        cmd.stdin(Stdio::null())
            .stdout(log.try_clone().map_err(err)?)
            .stderr(log);
        if let Some(p) = &self.plan {
            cmd.stdin(Stdio::piped())
                .env("CUDA_VISIBLE_DEVICES", &p.visible)
                .args(["--config", "-"])
                .arg(&self.path)
                .arg(port.to_string())
                .arg(&self.id);
        } else {
            if super::models::variant_root(&self.program).is_some() {
                let card = super::planner::devices(None)?
                    .into_iter()
                    .find(|g| {
                        super::models::for_gpu(&self.program, &self.kind, g.sm).as_ref()
                            == Ok(&self.program)
                    })
                    .ok_or("绿色包所选显卡已不可用")?;
                cmd.env("CUDA_VISIBLE_DEVICES", card.uuid);
            }
            cmd.arg(&self.path)
                .arg("--context")
                .arg(self.context.to_string());
            match self.kind.as_str() {
                "fastq4" => {
                    cmd.arg("--serve").arg(port.to_string()).args([
                        "--model-name",
                        &self.id,
                        "--effort",
                        "off",
                    ]);
                }
                "fastmuse" => {
                    cmd.arg("--serve")
                        .arg(port.to_string())
                        .args(["--model-name", &self.id]);
                }
                "fastnano" => {
                    cmd.arg("--port").arg(port.to_string()).args([
                        "--model-name",
                        &self.id,
                        "--batch",
                        "1",
                    ]);
                }
                "fasthy4flash" => {
                    cmd.arg("--port").arg(port.to_string()).args([
                        "--model-name",
                        &self.id,
                        "--engram",
                        "mmap",
                        "--mla",
                        "native",
                    ]);
                }
                "fastdsv41" => {
                    cmd.arg("--port").arg(port.to_string()).args([
                        "--engram",
                        "mmap",
                        "--host-mb",
                        "8192",
                        "--device-mb",
                        "6144",
                    ]);
                }
                _ => return Err("没有匹配的启动适配器".into()),
            }
        }
        drop(listener);
        let mut child = ChildGuard::launch(&mut cmd).map_err(|e| format!("无法启动引擎：{e}"))?;
        if let Some(p) = &self.plan {
            writeln!(child.0.stdin.take().ok_or("配置通道不可用")?, "{}", p.input).map_err(err)?;
        }
        Ok((child, port))
    }

    pub fn start(
        mut self,
        cancel: Arc<AtomicBool>,
        weights: Vec<File>,
        progress: Arc<Mutex<super::startup::Progress>>,
        top_k: u32,
    ) -> Result<Engine> {
        let started = Instant::now();
        let device = self
            .plan
            .as_ref()
            .map(|p| p.devices.clone())
            .or_else(|| std::env::var("CUDA_VISIBLE_DEVICES").ok())
            .filter(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit() || c == ','))
            .map(|s| format!("CUDA · GPU {s}"))
            .unwrap_or_else(|| "CUDA".into());
        if cancel.load(Ordering::Relaxed) {
            return Err("已取消".into());
        }
        let (mut child, mut port) = self.spawn(false)?;
        let http = client(2);
        let mut health = format!("http://127.0.0.1:{port}/health");
        let mut next_sample = 0;
        let mut reader = File::open(&self.log).ok();
        let mut tail = super::startup::LogTail::default();
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err("已取消".into());
            }
            if let Some(code) = child.0.try_wait().map_err(err)? {
                let msg = fs::read_to_string(&self.log).unwrap_or_default();
                let last = msg
                    .lines()
                    .rev()
                    .find(|s| !s.trim().is_empty())
                    .unwrap_or("")
                    .chars()
                    .take(230)
                    .collect::<String>();
                if self.plan.as_mut().is_some_and(|p| {
                    p.retry_after_oom(
                        &last,
                        &self.program,
                        &self.kind,
                        &self.path,
                        self.draft.as_deref(),
                    )
                    .is_some()
                }) {
                    if cancel.load(Ordering::Relaxed) {
                        return Err("已取消".into());
                    }
                    (child, port) = self.spawn(true)?;
                    health = format!("http://127.0.0.1:{port}/health");
                    progress
                        .lock()
                        .unwrap()
                        .restart(started.elapsed().as_secs());
                    continue;
                }
                return Err(format!(
                    "启动失败 ({code})。{last} 请查看 {}",
                    self.log.display()
                ));
            }
            let seconds = started.elapsed().as_secs();
            if seconds >= next_sample {
                next_sample = seconds + 1;
                let log_bytes = fs::metadata(&self.log).map_or(0, |m| m.len());
                let read_bytes = super::startup::process_reads(&child.0);
                let lines = reader
                    .as_mut()
                    .map(|f| tail.lines(f, log_bytes))
                    .unwrap_or_default();
                let mut sample = progress.lock().unwrap();
                sample.observe(&self.kind, lines);
                if let Some(reason) = sample.sample(
                    seconds,
                    log_bytes,
                    read_bytes,
                    matches!(self.kind.as_str(), "fastdsv41" | "fasthy4flash"),
                ) {
                    return Err(format!("等待引擎就绪超时 · {reason}，已等待 {seconds} 秒。请检查存储速度、内存和日志 {}。", self.log.display()));
                }
            }
            if http
                .get(&health)
                .config()
                .max_redirects(0)
                .build()
                .call()
                .is_ok_and(|r| r.status() == 200)
            {
                progress.lock().unwrap().checking();
                let caps = Capabilities::discover(port, &self.kind, &self.id, self.context)?;
                if let Some(p) = &self.plan {
                    let c = caps.as_ref().ok_or("引擎未报告实际运行能力")?;
                    if p.options["vision"] == "on" && !c.image_input {
                        return Err("引擎未启用预览中指定的图片输入。".into());
                    }
                    if p.plan["concurrency"] != c.max_concurrent_requests
                        || p.plan["prefix_cache"] != c.prefix_cache
                    {
                        return Err(format!(
                            "运行参数与预览不符，实际并发 {}，前缀缓存 {}",
                            c.max_concurrent_requests, c.prefix_cache
                        ));
                    }
                }
                let native = Probe::initial(port, caps.as_ref());
                if let (Some(p), Some(sample)) = (&self.plan, native.current()) {
                    let method = &sample["speculative"]["method"];
                    if p.plan["speculative"] != *method
                        && !(method == "none" && p.plan["speculative"] == "off")
                    {
                        return Err("推测解码方式与启动预览不一致".into());
                    }
                }
                return Ok(Engine {
                    instance: uuid::Uuid::new_v4(),
                    reasoning_efforts: reasoning_efforts(&self.kind, Some(&self.path)),
                    caps,
                    native,
                    child: Some(child),
                    _weights: weights,
                    endpoint: Endpoint {
                        port,
                        top_k: Some(top_k),
                    },
                    device,
                    kv: fs::read_to_string(&self.log)
                        .ok()
                        .and_then(|s| super::hardware::kv_capacity(&s)),
                    launch: self,
                    loaded_ms: started.elapsed().as_millis() as u64,
                });
            }
            thread::sleep(Duration::from_millis(180));
        }
    }
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Message {
    pub role: String,
    pub content: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Generate {
    pub id: String,
    pub messages: Vec<Message>,
    pub temperature: f32,
    pub top_k: Option<u32>,
    pub reasoning_effort: Option<String>,
    pub max_tokens: u32,
}
impl Generate {
    pub fn validate(&self) -> Result<()> {
        if !(0.0..=2.0).contains(&self.temperature)
            || !(1..=65536).contains(&self.max_tokens)
            || self.messages.is_empty()
            || self.messages.len() > 80
            || self.messages.last().is_none_or(|m| m.role != "user")
            || self.messages.iter().enumerate().any(|(i, m)| {
                m.content.trim().is_empty()
                    || !(matches!(m.role.as_str(), "user" | "assistant")
                        || (m.role == "system" && i == 0))
            })
        {
            return Err("请检查对话内容和生成参数".into());
        }
        Ok(())
    }

    // The engines that validate prompt + max_tokens before prefill need
    // space for the chat template as well. Only reduce the requested ceiling.
    pub fn fit_context(&mut self, context: u32) {
        let reserve = 64
            + self
                .messages
                .iter()
                .map(|m| m.content.len() as u32 + 16)
                .sum::<u32>();
        self.max_tokens = self
            .max_tokens
            .min(context.saturating_sub(reserve).max(context / 8).max(1));
    }
}

#[derive(Default, Serialize, Clone)]
pub struct Output {
    pub queued: bool,
    pub text: String,
    pub reasoning: String,
    pub tokens: u64,
    pub prompt: u64,
    pub cached: u64,
    pub first_us: u64,
    pub last_us: u64,
    pub elapsed: u64,
    pub first_ms: u64,
    pub done: bool,
    pub error: Option<String>,
    pub finish: String,
}
impl Output {
    fn add(&mut self, v: &Value, micros: u64) {
        let delta = &v["choices"][0]["delta"];
        for (dest, field) in [
            (&mut self.text, "content"),
            (&mut self.reasoning, "reasoning_content"),
        ] {
            if let Some(piece) = delta[field].as_str().filter(|s| !s.is_empty()) {
                if self.first_us == 0 {
                    self.first_us = micros.max(1);
                    self.first_ms = (micros / 1000).max(1)
                }
                self.last_us = micros;
                dest.push_str(piece);
            }
        }
        self.elapsed = micros / 1000;
        if let Some(tokens) = v["usage"]["completion_tokens"].as_u64() {
            self.tokens = tokens;
            self.prompt = v["usage"]["prompt_tokens"].as_u64().unwrap_or(0);
            self.cached = v["usage"]["prompt_tokens_details"]["cached_tokens"]
                .as_u64()
                .unwrap_or(0);
        }
        if let Some(reason) = v["choices"][0]["finish_reason"].as_str() {
            self.finish = reason.into()
        }
    }
}
pub(super) fn stream(
    req: Generate,
    port: u16,
    progress: &super::chat::Progress,
    started: Instant,
) -> Result<()> {
    let mut body = json!({"model":req.id,"messages":req.messages,"temperature":req.temperature,"max_tokens":req.max_tokens,"stream":true,"stream_options":{"include_usage":true}});
    if let Some(k) = req.top_k {
        body["top_k"] = json!(k);
    }
    if let Some(effort) = req.reasoning_effort {
        body["reasoning_effort"] = json!(effort);
    }
    let request = client(3600)
        .post(format!("http://127.0.0.1:{port}/v1/chat/completions"))
        .header("Content-Type", "application/json");
    let mut resp = request
        .send(body.to_string().as_bytes())
        .map_err(|e| format!("模型请求失败：{e}。请尝试缩短对话或调整上下文。"))?;
    let reader = BufReader::new(resp.body_mut().as_reader().take(64 * 1024 * 1024));
    for line in reader.lines() {
        if progress.cancelled.load(Ordering::Relaxed) {
            return Ok(());
        }
        let line = line.map_err(err)?;
        let Some(s) = line.strip_prefix("data:").map(str::trim) else {
            continue;
        };
        if s == "[DONE]" {
            break;
        }
        let item: Value = serde_json::from_str(s).map_err(err)?;
        if let Some(e) = item.get("error") {
            return Err(e["message"].as_str().unwrap_or("推理失败").into());
        }
        let mut o = progress.output.lock().unwrap();
        if o.done {
            return Ok(());
        }
        o.add(&item, started.elapsed().as_micros() as u64);
        progress.changed.notify_one();
        if o.text.len() + o.reasoning.len() > 1024 * 1024 {
            return Err("回复已达到显示上限".into());
        }
    }
    let out = progress.output.lock().unwrap();
    if out.text.is_empty() && out.reasoning.is_empty() {
        return Err("模型没有返回内容，请重试".into());
    }
    if out.finish.is_empty() {
        return Err("推理连接意外中断，已保留部分回复".into());
    }
    Ok(())
}
