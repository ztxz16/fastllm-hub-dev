//! End user commands use the same Studio protocol as the desktop and Web UI.
use crate::{server, service_client::ServiceClient};
use fastllm_hub::{
    bench,
    catalog::Result,
    control::{Request, MAX_REQUEST},
    studio::{launch, Studio},
    PROTOCOL,
};
use serde_json::{json, Value};
use std::{
    io::{self, Write},
    net::TcpStream,
    path::Path,
    thread,
    time::Duration,
};

mod deploy;

pub const HELP: &str = r#"
  help cli | help run | help media   查看离线手册、文本调参或媒体部署
  help --chunk                       按参数名查说明，例如 help --gpu-memory

快速启动
  fastllm-hub doctor --model qwen4
  fastllm-hub pull qwen4
  fastllm-hub run qwen4 --profile speed --dry-run
  fastllm-hub serve qwen4 --port 8000
  fastllm-hub ps --connect 8000

模型和下载
  list [text|draft|media|all]        文本模型（默认）、草稿、媒体权重或全部
  doctor [--model MODEL] [--json]    检查引擎、硬件、权重与磁盘
  pull MODEL                         前台下载或续传
  storage library DIR | import PATH | detach MODEL
  storage list | add DIR | default ID | remove ID
  storage scan ID | import ID KEY
  downloads list                     查看后台任务
  downloads add MODEL [--with-draft] 加入队列，可同时下载配套草稿
  downloads pause|resume|next|cancel MODEL
  model verify|repair MODEL          校验或修复受管文件
  model remove|discard MODEL confirm 删除已下载权重或丢弃续传文件
  update status | check | all | install PACKAGE | rollback NAME | pin NAME | unpin NAME

启动与调参
  run MODEL|DIR|FILE.gguf [OPTIONS]  复用已有节点或前台启动，默认端口 17861
  run MODEL --prompt TEXT            单次提问，--max-tokens 1～4096，默认 512
  serve MODEL|DIR [--port 8000]      启动独立模型服务和带密钥的推理 API
  preset list [MODEL]                查看已保存的启动项
  preset save NAME [MODEL] [OPTIONS] [--replace]
  preset delete NAME [MODEL]
  --connect PORT                     连接本机运行中的服务
  --dry-run                          只预览方案和启动命令
  --json                             输出结构化结果
  --candidate 0|1|2                  选择预览方案，默认 0
  --preset NAME                      先应用预设，再覆盖显式参数

文本启动选项（未指定的项自动规划）
  --profile speed|long|api           高速（默认）、长上下文、多并发
  --engine auto|fastq4|fastnano|fastdsv41|fastmuse|fasthy4flash
  --devices auto|0|0,1               --parallel auto|tp|pp
  --context 64K                      每请求上下文，--concurrency 4 设置同时请求数
  --gpu-memory 16G                   每卡预算，--host-memory 128G 为整机预算
  --vision auto|on|off               混元图片输入
  --prefix-cache auto|on|off         --offload auto|allow|deny
  --speculative auto|off|mtp|dflash2|dspark|dfly
  --draft-tokens 3                   --threshold auto|0|0.1|0.2|0.3|0.5
  --kv auto|fp16|bf16|fp8|fp4       --precision auto|w4a4|w4a8|fp8|bf16|a8
  --gguf-a8                          Muse GGUF 的 --precision a8 简写
  --chunk 4096                       预填充分块
  --kvmem 16K                        GPU 常驻 KV 长度，同 --resident 16K
  --memory auto|strict|pooled        --engram auto|cpu|mmap
  --threads 16                       引擎主机线程数

服务与测速
  ps | stop                          查看或卸载文本模型
  bench | bench card --json          单轮测速或导出四轮数据
  metrics                            最近请求的首字耗时、Prefill、Decode 与缓存
  api status|on|off|rotate           查看、开启、关闭或轮换推理 API 密钥
  api-key                            读取当前密钥，请勿写入共享日志
  probe ENGINE_PORT                  检查本机 Engine API
  attach ENGINE_PORT [--port PORT]   将外部引擎接入 Hub

媒体部署与 Agent
  media sources | list               查看可用媒体权重或已保存的启动项
  media plan SOURCE|NAME [OPTIONS]   预览图片、视频或世界模型的资源计划
  media save NAME SOURCE|NAME [OPTIONS] [--replace]
  media start|stop NAME              在运行中的 Hub 上启动或停止媒体服务
  media remove NAME confirm          删除媒体启动项，保留权重
  --devices 0,1 --gpu-memory 24G --host-memory 64G --generate-only on|off
  --parallel auto|tp|sp --vae-precision auto|bf16|fp16|fp32
  agent list | plugins | install NAME VERSION | select NAME VERSION
  agent browser install [CHROME_ZIP VENDOR_TGZ]
  agent open | state | threads | send TEXT | diff | interrupt | close

"#;

// The embedded guide and the published CLI reference share one source.
const GUIDE: &str = include_str!("../spec/CLI_V1.md");

pub(super) fn guide(topic: &str) -> Result<&'static str> {
    let section = match topic {
        "cli" => return Ok(GUIDE),
        "run" => "启动参数",
        "serve" | "api" => "服务和端口",
        "list" | "model" | "storage" | "downloads" | "pull" => "模型和下载",
        "media" => "媒体部署",
        "preset" => "预设和复现",
        "agent" => "Agent",
        "metrics" | "bench" | "doctor" => "测速和排查",
        "update" => "环境与更新",
        _ => return Err("请使用 help cli、help run、help media 或 help --参数名".into()),
    };
    let (_, rest) = GUIDE
        .split_once(&format!("\n## {section}"))
        .ok_or("未找到手册章节")?;
    Ok(rest.split("\n## ").next().unwrap_or_default().trim())
}

pub(super) fn option_help(flag: &str) -> Result<String> {
    let key = format!("`{flag}`");
    let mut section = "";
    let mut lines = Vec::new();
    for line in GUIDE.lines() {
        if let Some(heading) = line.strip_prefix("## ") {
            section = heading;
        } else if line.starts_with("| `--")
            && line
                .split('|')
                .nth(1)
                .is_some_and(|cell| cell.contains(&key))
        {
            lines.push(format!(
                "{section} · {}",
                line.trim_matches('|')
                    .trim()
                    .replace('`', "")
                    .replace(" | ", " · ")
            ));
        }
    }
    if lines.is_empty() {
        return Err(format!("未找到 {flag}，请查看 fastllm-hub --help"));
    }
    Ok(lines.join("\n"))
}

const DEFAULT: u16 = 17861;
#[derive(Default)]
struct Args {
    model: Option<String>,
    draft: bool,
    connect: Option<u16>,
    port: Option<u16>,
    preset: Option<String>,
    prompt: Option<String>,
    max_tokens: Option<u32>,
    candidate: Option<usize>,
    dry: bool,
    json: bool,
    replace: bool,
    words: Vec<String>,
    options: Value,
}
impl Args {
    fn parse(args: &[&str]) -> Result<Self> {
        let mut a = Self {
            options: json!({}),
            ..Default::default()
        };
        let mut iter = args.iter().copied();
        let mut seen = std::collections::HashSet::new();
        while let Some(arg) = iter.next() {
            if arg == "--" {
                a.words.extend(iter.map(String::from));
                break;
            }
            if !arg.starts_with("--") {
                a.words.push(arg.into());
                continue;
            }
            let (flag, value) = arg
                .split_once('=')
                .map_or((arg, None), |(k, v)| (k, Some(v)));
            if !seen.insert(flag) {
                return Err(format!("参数重复 {flag}"));
            }
            if flag == "--with-draft" && value.is_none() {
                a.draft = true;
                continue;
            }
            if flag == "--gguf-a8" && value.is_none() {
                if a.words.first().is_some_and(|s| s == "media") {
                    return Err("--gguf-a8 仅用于 FastMuse GGUF 文本模型".into());
                }
                launch::insert(&mut a.options, "--precision", "a8")?;
                continue;
            }
            if matches!(flag, "--dry-run" | "--json" | "--replace") {
                if value.is_some() {
                    return Err(format!("{flag} 不接受参数"));
                }
                match flag {
                    "--dry-run" => a.dry = true,
                    "--json" => a.json = true,
                    _ => a.replace = true,
                }
                continue;
            }
            let value = value
                .or_else(|| iter.next().filter(|s| !s.starts_with("--")))
                .filter(|s| !s.is_empty())
                .ok_or_else(|| format!("{flag} 缺少参数"))?;
            match flag {
                "--model" => a.model = Some(launch::model_id(value)),
                "--connect" => {
                    a.connect = Some(
                        value
                            .parse()
                            .ok()
                            .filter(|n| *n != 0)
                            .ok_or("无效的连接端口")?,
                    )
                }
                "--port" => a.port = Some(value.parse().map_err(|_| "无效的监听端口")?),
                "--candidate" => {
                    a.candidate = Some(
                        value
                            .parse()
                            .ok()
                            .filter(|n| *n <= 2)
                            .ok_or("候选编号应为 0、1 或 2")?,
                    )
                }
                "--preset" => a.preset = Some(value.into()),
                "--prompt" => a.prompt = Some(value.into()),
                "--max-tokens" => {
                    a.max_tokens = Some(
                        value
                            .parse()
                            .ok()
                            .filter(|n| (1..=4096).contains(n))
                            .ok_or("输出上限应为 1 到 4096")?,
                    )
                }
                _ if a.words.first().is_some_and(|s| s == "media") => {
                    launch::insert_media(&mut a.options, flag, value)?
                }
                _ => launch::insert(&mut a.options, flag, value)?,
            }
        }
        let verb = a.words.first().map(String::as_str).ok_or("缺少命令")?;
        if a.draft && !(verb == "downloads" && a.words.get(1).is_some_and(|s| s == "add")) {
            return Err("仅 downloads add 支持 --with-draft".into());
        }
        let starting = matches!(verb, "run" | "serve");
        let save =
            matches!(verb, "preset" | "media") && a.words.get(1).is_some_and(|s| s == "save");
        let media_plan = verb == "media" && a.words.get(1).is_some_and(|s| s == "plan");
        if (a.port.is_some() && (!starting || a.connect.is_some()))
            || (a.model.is_some() && verb != "doctor")
            || (a.connect.is_some() && verb == "serve")
            || (a.replace && !save)
            || (a.prompt.is_some() && (verb != "run" || a.dry || a.port.is_some()))
            || (a.max_tokens.is_some() && a.prompt.is_none())
            || (!starting
                && (a.dry
                    || a.candidate.is_some()
                    || a.preset.is_some()
                    || (!save && !media_plan && a.options != json!({}))))
        {
            return Err("参数组合无效，参见 fastllm-hub --help".into());
        }
        Ok(a)
    }
}
enum Node {
    Local(Box<Studio>),
    Service(ServiceClient),
}
enum Target<'a> {
    Local(&'a mut Studio),
    Service(&'a ServiceClient),
}
fn rpc(target: Target<'_>, method: &str, params: Value) -> Result<Value> {
    let req = Request {
        version: PROTOCOL,
        request_id: uuid::Uuid::new_v4().to_string(),
        method: method.into(),
        params,
    };
    let msg = serde_json::to_vec(&req).map_err(|e| e.to_string())?;
    if msg.len() > MAX_REQUEST {
        return Err("控制请求超过大小上限".into());
    }
    let mut r = match target {
        Target::Local(studio) => studio.reply(req),
        Target::Service(client) => client.reply(&req, &msg)?,
    };
    if let Some(e) = r["error"].as_str() {
        return Err(e.into());
    }
    r.get_mut("result")
        .map(Value::take)
        .ok_or_else(|| "无效的节点响应".into())
}
impl Node {
    fn call(&mut self, method: &str, params: Value) -> Result<Value> {
        match self {
            Self::Service(r) => rpc(Target::Service(r), method, params),
            Self::Local(s) => rpc(Target::Local(s), method, params),
        }
    }
    fn state(&mut self) -> Result<Value> {
        self.call("studio.state", json!({}))
    }
    fn preview(&mut self, id: &str, options: &Value) -> Result<Value> {
        launch::validate(options)?;
        let ticket = self.call("engine.plan", json!({"id":id,"options":options}))?;
        loop {
            pause(120)?;
            let p = self.call("engine.plan.read", json!({"id":ticket["plan_id"]}))?;
            if p["status"] == "ready" {
                return Ok(p);
            }
        }
    }
    fn answer(
        &mut self,
        id: &str,
        question: Option<&str>,
        limit: u32,
        as_json: bool,
    ) -> Result<()> {
        self.generate(id, question, limit, as_json, false).map(drop)
    }
    fn generate(
        &mut self,
        id: &str,
        question: Option<&str>,
        limit: u32,
        as_json: bool,
        quiet: bool,
    ) -> Result<Value> {
        let ticket = if let Some(prompt) = question {
            self.call("chat.send",json!({"id":id,"temperature":0.65,"messages":[{"role":"user","content":prompt}],"max_tokens":limit}))?
        } else {
            self.call("bench.run", json!({"id":id}))?
        };
        let mut written = 0;
        loop {
            if let Err(e) = pause(80) {
                let _ = self.call("chat.cancel", ticket.clone());
                return Err(e);
            }
            let mut out = self.call("chat.read", ticket.clone())?;
            if let Some(err) = out["error"].as_str() {
                return Err(err.into());
            }
            if !as_json && question.is_some() {
                let s = text(&out["text"]);
                if let Some(delta) = s.get(written..) {
                    print!("{delta}");
                    io::stdout().flush().map_err(|e| e.to_string())?;
                    written = s.len();
                }
            }
            if out["done"] != true {
                continue;
            }
            if question.is_none() {
                let n = out["tokens"].as_u64().unwrap_or_default();
                let first = out["first_us"].as_u64().unwrap_or_default();
                let last = out["last_us"].as_u64().unwrap_or_default();
                let prompt = out["prompt"].as_u64().unwrap_or_default();
                let cached = out["cached"].as_u64().unwrap_or_default();
                out["decode_tps"] = json!(bench::decode(n, first, last));
                out["prefill_tps"] = json!(bench::prefill(prompt, cached, first));
                if !as_json {
                    let speed =
                        |v: &Value| v.as_f64().map_or_else(|| "—".into(), |v| format!("{v:.1}"));
                    println!("{id} · TTFT {:.1} ms · Prefill ≈ {} tok/s · Decode {} tok/s · cached {}/{} · output {n}", first as f64/1000.,speed(&out["prefill_tps"]),speed(&out["decode_tps"]),out["cached"],out["prompt"])
                }
            } else if !as_json {
                if written == 0 {
                    print!("{}", text(&out["reasoning"]))
                }
                println!()
            }
            if as_json && !quiet {
                println!("{out}")
            }
            return Ok(out);
        }
    }
}
fn select(v: &Value, keys: &[&str]) -> Value {
    let mut out = json!({});
    for k in keys {
        out[*k] = v[*k].clone()
    }
    out
}
fn pause(ms: u64) -> Result<()> {
    if server::stopping() {
        return Err("已取消".into());
    }
    thread::sleep(Duration::from_millis(ms));
    Ok(())
}
fn text(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}
fn active(s: &Value) -> Result<&str> {
    s["engine"]["id"]
        .as_str()
        .ok_or_else(|| "没有正在运行的模型".into())
}
pub(super) fn call_local(studio: &mut Studio, method: &str, params: Value) -> Result<Value> {
    rpc(Target::Local(studio), method, params)
}
fn startup_status(e: &Value) -> String {
    let label = match (text(&e["status"]), text(&e["stage"])) {
        ("stopping", _) => "正在取消启动",
        (_, "weights") => "加载模型",
        (_, "experts") => "注册专家权重",
        (_, "warmup") => "预热与准备推理",
        (_, "checking") => "检查推理服务",
        _ => "初始化引擎",
    };
    let mut line = format!(
        "{} · {label} · {:.1} s",
        text(&e["id"]),
        e["elapsed"].as_u64().unwrap_or(0) as f64 / 1000.
    );
    if e["status"] == "loading" {
        if let Some(p) = e["stage_percent"].as_u64() {
            line.push_str(&format!(" · 本阶段 {p}%"));
        } else if let Some(p) = e["read_percent"].as_u64() {
            line.push_str(&format!(" · 读取参考 {p}%"));
        }
        if let Some(n) = e["read_bytes"].as_u64().filter(|n| *n > 0) {
            line.push_str(&format!(" · 进程已读取 {:.2} GiB", n as f64 / 1073741824.));
        }
    }
    line
}

pub(super) fn report_startup(e: &Value, machine: bool, last: &mut Option<(String, u64)>) {
    if machine || e["status"] != "loading" {
        return;
    }
    let stage = text(&e["stage"]);
    let ms = e["elapsed"].as_u64().unwrap_or(0);
    if last
        .as_ref()
        .is_none_or(|(s, t)| s != stage || ms.saturating_sub(*t) >= 5000)
    {
        eprintln!("{}", startup_status(e));
        *last = Some((stage.into(), ms));
    }
}
pub(super) fn show_engine(e: &Value, as_json: bool) {
    if as_json {
        println!("{e}")
    } else if let Some(id) = e["id"].as_str() {
        if e["status"] != "ready" {
            println!("{}", startup_status(e));
            return;
        }
        println!(
            "{id} · {} · {} · context {} · concurrency {} · PID {}",
            text(&e["status"]),
            text(&e["device"]),
            e["context"],
            e["concurrency"],
            e["pid"]
        )
    } else {
        println!("没有正在运行的模型")
    }
}
// CLI overrides are applied to the user's intent, never the resolved plan.
fn overlay(base: &mut Value, flags: &Value) -> Result<()> {
    let map = base.as_object_mut().ok_or("预设无效")?;
    if flags["speculative"] == "off" {
        map.remove("draft_tokens");
        map.remove("threshold");
    }
    map.extend(flags.as_object().ok_or("启动参数无效")?.clone());
    launch::validate(base)
}
fn presets(node: &mut Node, args: &Args, words: &[&str]) -> Result<()> {
    let state = node.state()?;
    let (op, name, model) = match words {
        ["list"] => ("list", None, None),
        ["list", model] => ("list", None, Some(launch::model_id(model))),
        [op @ ("save" | "delete"), name] => (*op, Some(*name), Some(active(&state)?.into())),
        [op @ ("save" | "delete"), name, model] => {
            (*op, Some(*name), Some(launch::model_id(model)))
        }
        _ => return Err("使用 preset list [MODEL] 或 preset save|delete NAME [MODEL]".into()),
    };
    let mut p = json!({});
    if let Some(id) = &model {
        p["id"] = json!(id)
    }
    if let Some(name) = name {
        p["name"] = json!(name)
    }
    if op == "save" {
        let mut opts = if words.len() == 2 {
            let engine = &state["engine"];
            if engine["status"] != "ready" {
                return Err("模型尚未就绪".into());
            }
            if engine["options"].is_object() {
                engine["options"].clone()
            } else {
                json!({"context":engine["context"]})
            }
        } else {
            json!({})
        };
        overlay(&mut opts, &args.options)?;
        p["options"] = opts;
        p["replace"] = json!(args.replace);
    }
    let result = node.call(&format!("preset.{op}"), p)?;
    if args.json {
        println!("{result}")
    } else if op == "list" {
        for item in result["presets"].as_array().ok_or("预设列表无效")? {
            let mut opts = item["options"].clone();
            opts.as_object_mut()
                .ok_or("预设无效")?
                .retain(|_, v| v != 0 && v != "auto" && v.as_array().is_none_or(|a| !a.is_empty()));
            println!(
                "{}  {}  {opts}",
                launch::alias(text(&item["id"])),
                text(&item["name"])
            );
        }
    } else {
        println!(
            "{} · {}",
            if op == "save" {
                "已保存"
            } else {
                "已删除"
            },
            name.unwrap()
        )
    }
    Ok(())
}
fn inventory(state: &Value) -> impl Iterator<Item = &Value> {
    ["models", "assets", "drafts"]
        .into_iter()
        .filter_map(|k| state[k].as_array())
        .flatten()
}
fn find_item<'a>(state: &'a Value, id: &str) -> Result<&'a Value> {
    inventory(state)
        .find(|m| m["id"] == id)
        .ok_or_else(|| "未找到模型或草稿".into())
}
fn storage(node: &mut Node, words: &[&str], as_json: bool) -> Result<()> {
    let scan = |node: &mut Node, id: &str| -> Result<Value> {
        node.call("storage.scan", json!({"id":id}))?;
        loop {
            pause(120)?;
            let data = node.call("storage.results", json!({"id":id}))?;
            if data["scanning"] != true {
                return Ok(data["items"].clone());
            }
        }
    };
    let result = match words {
        ["list"] => node.state()?["locations"].clone(),
        [op @ ("add" | "library" | "import"), path] => {
            let Node::Local(s) = node else {
                return Err("请在运行 Hub 的机器上选择文件夹。".into());
            };
            let dir = Path::new(path);
            match *op {
                "library" => json!({"directory":s.set_library(dir)?["directory"]}),
                "import" => {
                    let item = s.inspect_import(dir)?;
                    node.call("storage.import", json!({"id":item["key"]}))?;
                    json!({"imported":item["id"],"path":item["path"]})
                }
                _ => json!({"id":s.register_storage(dir)?,"path":path}),
            }
        }
        ["scan", id] => scan(node, id)?,
        ["import", id, key] => {
            let entries = scan(node, id)?;
            if !entries
                .as_array()
                .is_some_and(|v| v.iter().any(|m| m["key"] == *key))
            {
                return Err("扫描结果已变化".into());
            }
            node.call("storage.import", json!({"id":key}))?;
            json!({"imported":key})
        }
        [op @ ("default" | "remove" | "detach"), id] => {
            let key = if *op == "detach" {
                launch::model_id(id)
            } else {
                id.to_string()
            };
            let result = node.call(&format!("storage.{op}"), json!({"id":key}))?;
            result["locations"].clone()
        }
        _ => return Err(crate::help()),
    };
    if as_json {
        println!("{result}")
    } else {
        println!(
            "{}",
            serde_json::to_string_pretty(&result).map_err(|e| e.to_string())?
        )
    }
    Ok(())
}
fn pull(node: &mut Node, id: &str, as_json: bool) -> Result<()> {
    let mut state = node.state()?;
    let mut started = false;
    loop {
        let m = find_item(&state, id)?;
        match text(&m["status"]) {
            "installed" => {
                if as_json {
                    println!("{m}")
                } else {
                    println!("{id} · 已就绪 · {}", text(&m["file"]))
                }
                return Ok(());
            }
            "queued" | "downloading" | "verifying" => {
                if m["status"] == "queued" && !started && matches!(node, Node::Local(_)) {
                    state = node.call("model.download", json!({"id":id}))?;
                    started = true;
                    continue;
                }
                if m["task"]["action"]
                    .as_str()
                    .is_some_and(|a| a != "download")
                {
                    return Err("该模型有校验或修复任务，使用 downloads list 查看".into());
                }
                if !as_json {
                    eprint!(
                        "\r{id}  {}  {} / {} MiB   ",
                        text(&m["status"]),
                        m["bytes"].as_u64().unwrap_or(0) >> 20,
                        m["size"].as_u64().unwrap_or(0) >> 20
                    )
                }
                if let Err(e) = pause(600) {
                    if started {
                        let _ = node.call("model.pause", json!({"id":id}));
                    }
                    return Err(e);
                }
                state = node.state()?;
            }
            "available" | "paused" | "failed" if !started => {
                if !as_json {
                    loop {
                        let check = node.call("model.preflight", json!({"id":id}))?;
                        if check["checking"] != true {
                            if let Some(reason) = check["warning"].as_str() {
                                eprintln!("仅下载权重到 {}。{reason}", text(&state["directory"]));
                            }
                            break;
                        }
                        pause(250)?;
                    }
                }
                state = node.call("model.download", json!({"id":id}))?;
                started = true;
            }
            _ => {
                return Err(m["error"]
                    .as_str()
                    .unwrap_or("下载已停止或当前模型目录无效")
                    .into())
            }
        }
    }
}
fn kvmem_note(p: &Value, index: usize) -> Option<String> {
    let plan = &p["plans"][index];
    let resident = plan["resident"].as_u64().filter(|&n| n > 0)?;
    let mut note = format!("KVMem · GPU 常驻 {resident} tokens");
    if p["engine"] == "fastq4" && plan["memory"] == "pooled" {
        note += " · Qwen4 使用内存池，严格模式关闭";
    }
    let impact = &p["kvmem"][index];
    if let (Some(saved), Some(host)) = (
        impact["kv_saved_mib"].as_u64(),
        impact["host_delta_mib"].as_i64(),
    ) {
        note += &format!(
            " · 相比同配置全量 KV，每卡 KV 显存预计节省 {saved} MiB，整机主存 {host:+} MiB"
        );
    } else {
        note += &format!(
            " · 每卡 KV 预计 {} MiB，整机主存预计 {} MiB，无匹配的全量 KV 方案",
            plan["estimate_mib"]["kv"], plan["estimate_mib"]["host"]
        );
    }
    Some(note)
}

fn print_preview(p: &Value, as_json: bool) {
    if as_json {
        println!("{p}");
        return;
    }
    println!(
        "{} · GPU {} · 每卡预算 {} MiB · 主存预算 {} MiB",
        text(&p["engine"]),
        p["devices"],
        p["gpu_mib"],
        p["host_mib"]
    );
    if let Some(plans) = p["plans"].as_array() {
        for (i, plan) in plans.iter().enumerate() {
            let draft = match plan["draft_mode"].as_str() {
                Some("dynamic") => "动态 ≤",
                Some("threshold") => "固定阈值 ≤",
                Some("limited") => "动态受限 ×",
                Some("fixed") => "固定 ×",
                _ => "×",
            };
            println!("[{i}] {} · {} · context {} · concurrency {} · prefix {} · {} {draft} {} · KV {} · precision {} · peak {} MiB / GPU · host {} MiB",
                text(&plan["mode"]),text(&plan["parallel"]),plan["context"],plan["concurrency"],plan["prefix_cache"],text(&plan["speculative"]),plan["draft_tokens"],text(&plan["kv"]),text(&plan["precision"]),plan["estimate_mib"]["peak"],plan["estimate_mib"]["host"]);
            if let Some(note) = kvmem_note(p, i) {
                println!("    {note}");
            }
            if let Some(command) = p["commands"][i].as_str() {
                println!("    {command}");
            }
        }
    }
}
fn is_directory(model: &str) -> bool {
    if model.contains(['\\', '/']) || matches!(model, "." | "..") {
        return true;
    }
    let id = launch::model_id(model);
    launch::alias(&id) == id && (Path::new(model).is_dir() || model.ends_with(".gguf"))
}
fn start(mut node: Node, mut a: Args, model: &str, serve: bool) -> Result<()> {
    let path = Path::new(model);
    let id = if is_directory(model) {
        match &mut node {
            Node::Local(s) => s.mount(path)?,
            Node::Service(_) => {
                return Err("管理运行中的服务时只接受模型 ID，请在启动时指定模型目录".into())
            }
        }
    } else {
        launch::model_id(model)
    };
    let state = node.state()?;
    let found = state["models"]
        .as_array()
        .and_then(|list| list.iter().find(|m| m["id"] == id))
        .ok_or("模型未登记，请运行 fastllm-hub list 或传入本机模型目录")?;
    if found["status"] != "installed" {
        return Err(format!(
            "权重未就绪，请检查模型目录或运行 fastllm-hub pull {}",
            launch::alias(&id)
        ));
    }
    if !a.dry
        && !serve
        && state["engine"]["status"] == "ready"
        && state["engine"]["id"] == id
        && a.options == json!({})
        && a.preset.is_none()
        && a.candidate.is_none()
    {
        if a.prompt.is_none() {
            show_engine(&state["engine"], a.json);
            return Ok(());
        }
        return node.answer(
            &id,
            a.prompt.as_deref(),
            a.max_tokens.unwrap_or(512),
            a.json,
        );
    }
    let exact_preset = a.options == json!({}) && a.candidate.unwrap_or(0) == 0;
    if let Some(name) = &a.preset {
        let saved = node.call("preset.list", json!({"id":id}))?;
        let mut o = saved["presets"]
            .as_array()
            .and_then(|items| items.iter().find(|p| p["name"] == *name))
            .ok_or("该模型没有这个预设")?["options"]
            .clone();
        overlay(&mut o, &a.options)?;
        a.options = o;
    }
    let p = node.preview(&id, &a.options)?;
    if a.dry {
        print_preview(&p, a.json)
    }
    let index = a.candidate.unwrap_or(0);
    let Some(plan) = p["plans"].get(index) else {
        if p["plans"].get(0).is_some() {
            return Err("候选方案不存在".into());
        }
        return Err(format!(
            "预算不足，每卡还需 {} MiB，主存还需 {} MiB",
            p["gpu_short_mib"], p["host_short_mib"]
        ));
    };
    if a.dry {
        return Ok(());
    }
    if !a.json {
        eprintln!(
            "{} · GPU {} · {} · context {} · concurrency {} · {}",
            text(&p["engine"]),
            p["devices"],
            text(&plan["mode"]),
            plan["context"],
            plan["concurrency"],
            text(&plan["speculative"])
        );
        if let Some(note) = kvmem_note(&p, index) {
            eprintln!("{note}");
        }
    }
    let mut req = json!({"id":id,"plan_id":p["plan_id"],"candidate":index});
    if exact_preset && a.preset.is_some() {
        req["preset"] = json!(a.preset);
    }
    if let Node::Local(s) = node {
        if a.prompt.is_none() {
            return server::managed(
                a.port.unwrap_or(if serve { 8000 } else { DEFAULT }),
                *s,
                req,
                serve,
                a.json,
            );
        }
        node = Node::Local(s);
    }
    node.call("engine.start", req)?;
    let mut last_progress = None;
    loop {
        pause(220)?;
        let state = node.state()?;
        if let Some(e) = state["error"].as_str() {
            return Err(e.into());
        }
        let e = &state["engine"];
        if e["id"] != id || e["status"] == "stopping" {
            return Err("启动已取消或模型已切换".into());
        }
        report_startup(e, a.json, &mut last_progress);
        if e["status"] == "ready" {
            if a.prompt.is_some() {
                return node.answer(
                    &id,
                    a.prompt.as_deref(),
                    a.max_tokens.unwrap_or(512),
                    a.json,
                );
            }
            show_engine(e, a.json);
            return Ok(());
        }
    }
}

fn agent(node: &mut Node, words: &[&str], port: u16) -> Result<()> {
    if !matches!(node, Node::Service(_)) {
        return Err("请先启动 Hub 服务或用 --connect 指定本机端口".into());
    }
    let state = node.call("agent.state", json!({}))?;
    match words {
        ["plugins"] => {
            let plugins = state.get("fastplugin").ok_or("请先升级节点上的 Hub")?;
            println!("{plugins}");
            return Ok(());
        }
        ["list"] => {
            println!("{state}");
            return Ok(());
        }
        [action @ ("install" | "select"), name, version] => {
            let reply = node.call(
                &format!("agent.{action}"),
                json!({"agent":name,"version":version}),
            )?;
            if *action == "install" {
                loop {
                    pause(200)?;
                    let job = node.call("agent.read", json!({"id":reply["id"]}))?;
                    match text(&job["status"]) {
                        "running" | "cancelling" => continue,
                        "done" => break,
                        _ => return Err(job["error"].as_str().unwrap_or("安装失败").to_owned()),
                    }
                }
            }
            println!("{name} {version}");
            return Ok(());
        }
        _ => {}
    }
    if !matches!(
        words,
        ["open"] | ["state"] | ["threads"] | ["send", _] | ["interrupt"] | ["diff"] | ["close"]
    ) {
        return Err("请参阅 fastllm-hub --help 中的 agent 命令".into());
    }
    let fastagent = |s: &Value| {
        s["webs"]
            .as_array()
            .and_then(|list| list.iter().find(|w| w["agent"] == "fastagent"))
            .or_else(|| (s["web"]["agent"] == "fastagent").then_some(&s["web"]))
            .cloned()
            .unwrap_or_default()
    };
    let mut web = fastagent(&state);
    if matches!(words, ["open"] | ["send", _]) && web.is_null() {
        let version = state["agents"]
            .as_array()
            .and_then(|a| a.iter().find(|v| v["id"] == "fastagent"))
            .and_then(|a| a["current"].as_str())
            .ok_or("请先安装 FastAgent")?;
        let engine = node.state()?;
        web = node.call(
            "agent.web.open",
            json!({"agent":"fastagent","model":active(&engine)?,"version":version}),
        )?;
    }
    if web["agent"] != "fastagent" {
        return Err("请先打开 FastAgent 工作区".into());
    }
    let id = uuid::Uuid::parse_str(text(&web["id"])).map_err(|_| "无效的工作区标识")?;
    if words == ["close"] {
        node.call("agent.web.close", json!({"id":id.to_string()}))?;
        return Ok(());
    }
    let path = format!("/_fastagent/{id}/");
    for _ in 0..50 {
        if web["path"] == path {
            break;
        }
        pause(100)?;
        web = fastagent(&node.call("agent.state", json!({}))?);
        if web["id"] != id.to_string() {
            return Err("工作区启动失败或已切换".into());
        }
    }
    if web["path"] != path {
        return Err("工作区尚未就绪".into());
    }
    let origin = format!("http://127.0.0.1:{port}");
    if words == ["open"] {
        println!("{origin}/#agents/fastagent");
        return Ok(());
    }
    let client: ureq::Agent = ureq::Agent::config_builder()
        .proxy(None)
        .max_redirects(0)
        .timeout_global(Some(Duration::from_secs(12)))
        .build()
        .into();
    let send = |request: Value| -> Result<Value> {
        let bytes = client
            .post(format!("{origin}{path}api/call"))
            .header("Origin", &origin)
            .header("Content-Type", "application/json")
            .header("X-Fast-Agent-UI", "1")
            .send(request.to_string().as_bytes())
            .map_err(|e| e.to_string())?
            .body_mut()
            .with_config()
            .limit(16 * 1024 * 1024)
            .read_to_vec()
            .map_err(|e| e.to_string())?;
        let mut v: Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
        if let Some(err) = v["error"].as_str() {
            return Err(err.into());
        }
        Ok(v["result"].take())
    };
    let s = send(json!({"method":"snapshot","params":{},"list":false}))?;
    let answer = match words {
        ["state"] => s,
        ["threads"] => send(json!({"method":"threads","params":{}}))?,
        _ => {
            let (method, params) = match words {
                ["send", prompt] => (
                    "begin",
                    json!({"text":prompt,"permission":"review","effort":"adaptive","web_mode":"off","model_revision":s["connection"]["revision"]}),
                ),
                ["diff"] => ("diff", json!({})),
                ["interrupt"] => ("interrupt", json!({"permission":s["thread"]["permission"]})),
                _ => unreachable!(),
            };
            send(
                json!({"method":method,"params":params,"project":s["thread"]["project"],"thread":s["thread"]["id"],"run":s["run"]}),
            )?
        }
    };
    println!("{answer}");
    Ok(())
}

pub fn run(input: &[&str]) -> Result<()> {
    if input.contains(&"--help") {
        println!("{}", crate::help());
        return Ok(());
    }
    let mut a = Args::parse(input)?;
    let words = std::mem::take(&mut a.words);
    let refs = words.iter().map(String::as_str).collect::<Vec<_>>();
    let v = refs[0];
    let adding = matches!(
        refs.as_slice(),
        ["storage", "add" | "library" | "import", _]
    );
    if adding && a.connect.is_some() {
        return Err("请在本机直接登记目录，无需指定端口".into());
    }
    let local_only = adding
        || v == "serve"
        || a.port.is_some()
        || v == "run" && refs.get(1).is_some_and(|m| is_directory(m));
    let port = a.connect.unwrap_or(DEFAULT);
    let use_service = a.connect.is_some()
        || (!local_only
            && TcpStream::connect_timeout(
                &([127, 0, 0, 1], port).into(),
                Duration::from_millis(500),
            )
            .is_ok());
    let mut node = if use_service {
        // Identify the control service before sending prompts or changing state.
        let mut service = Node::Service(ServiceClient::new(port));
        let hello = service.call("hello", json!({}))?;
        if hello["mode"] != "studio" || hello["inference"] != true {
            return Err(format!("端口 {port} 未提供 FastLLM Hub 推理服务"));
        }
        service
    } else {
        Node::Local(Box::new(Studio::new()?))
    };
    server::install_signals()?;
    match refs.as_slice() {
        ["doctor"] => {
            let params = a.model.map_or_else(|| json!({}), |id| json!({"id":id}));
            let start = std::time::Instant::now();
            let report = loop {
                let response = node.call("node.doctor", params.clone())?;
                if response["checking"] != true {
                    break response;
                }
                if start.elapsed() >= Duration::from_secs(100) {
                    return Err("环境诊断超时，请检查节点是否可用".into());
                }
                pause(350)?;
            };
            if a.json {
                println!("{report}");
            } else {
                println!(
                    "FastLLM Hub {} · {} {} · {}",
                    text(&report["version"]),
                    text(&report["os"]),
                    text(&report["arch"]),
                    text(&report["status"])
                );
                for check in report["checks"].as_array().ok_or("无效的诊断报告")? {
                    println!(
                        "[{}] {} · {}",
                        text(&check["level"]),
                        text(&check["title"]),
                        text(&check["detail"])
                    );
                }
            }
        }
        ["update", args @ ..] => {
            let mut v = match args {
                ["status"] => node.call("release.state", json!({}))?,
                [action @ ("check" | "all")] => node.call("release.run", json!({"action":action}))?,
                [action @ ("install" | "rollback" | "pin" | "unpin"), id] => {
                    node.call("release.run", json!({"action":action,"id":id}))?
                }
                _ => return Err(crate::help()),
            };
            let job = v["job"].clone();
            while v["busy"] == true {
                pause(250)?;
                v = node.call("release.state", json!({}))?;
                if v["job"] != job {
                    return Err("更新任务已改变，请检查 update status".into());
                }
            }
            if a.json {
                println!("{v}")
            } else {
                println!("{}", serde_json::to_string_pretty(&v).unwrap())
            }
            if *args != ["status"] {
                if let Some(e) = v["error"].as_str() {
                    return Err(e.to_string());
                }
            }
        }
        ["storage", args @ ..] => return storage(&mut node, args, a.json),
        ["agent", args @ ..] => return agent(&mut node, args, port),
        ["media", args @ ..] => return deploy::media(&mut node, args, &a),
        ["api", op] => return deploy::api(&mut node, op, a.json),
        ["metrics"] => return deploy::metrics(&mut node, a.json),
        ["run" | "serve", model] => return start(node, a, model, v == "serve"),
        ["list"] => return deploy::list(&node.state()?, "text", a.json),
        ["list", group] => return deploy::list(&node.state()?, group, a.json),
        ["pull", model] => return pull(&mut node, &launch::model_id(model), a.json),
        ["downloads", "list"] => {
            let state = node.state()?;
            let mut tasks=inventory(&state)
                .filter(|m|m["task"].is_object()||m["status"]=="paused")
                .map(|m|json!({"id":m["id"],"status":m["status"],"bytes":m["bytes"],"size":m["size"],"speed":m["speed"],"task":m["task"],"error":m["error"]}))
                .collect::<Vec<_>>();
            tasks.sort_by_key(|m| {
                m["task"]["position"].as_u64().unwrap_or(
                    if matches!(text(&m["status"]), "downloading" | "verifying" | "pausing") {
                        0
                    } else {
                        u64::MAX
                    },
                )
            });
            if a.json {
                println!("{}", json!({"downloads":state["downloads"],"tasks":tasks}))
            } else {
                if let Some(e) = state["downloads"]["error"].as_str() {
                    eprintln!("{e}")
                }
                if tasks.is_empty() {
                    println!("暂无下载任务")
                }
                for m in tasks {
                    let task = &m["task"];
                    let status = task["status"].as_str().unwrap_or(text(&m["status"]));
                    let done = if status == "verifying" {
                        &task["checked"]
                    } else {
                        &m["bytes"]
                    };
                    println!(
                        "{}  {}  {status}  {} / {} MiB  {}",
                        text(&m["id"]),
                        text(&task["action"]),
                        done.as_u64().unwrap_or(0) >> 20,
                        m["size"].as_u64().unwrap_or(0) >> 20,
                        text(&m["error"])
                    );
                }
            }
        }
        ["downloads", action @ ("add" | "pause" | "resume" | "next" | "cancel"), model] => {
            if !matches!(node, Node::Service(_)) {
                return Err(
                    "后台队列需要运行中的 Hub 服务，可用 --connect 指定端口。前台下载用 pull"
                        .into(),
                );
            }
            let mut id = launch::model_id(model);
            let op = match *action {
                "add" => "model.download",
                "pause" => "model.pause",
                "resume" => "model.resume",
                "next" => "model.prioritize",
                _ => "model.cancel",
            };
            let state = if *action == "add" && a.draft {
                let state = node.state()?;
                let m = find_item(&state, &id)?;
                let mut data = json!({"id":id,"revision":m["revision"]});
                if m["status"] == "installed" {
                    let draft = find_item(&state, m["draft_id"].as_str().ok_or("不支持外置草稿")?)?;
                    if draft["status"] == "installed" {
                        if a.json {
                            println!("{draft}")
                        } else {
                            println!("主模型和草稿均已就绪")
                        }
                        return Ok(());
                    }
                    id = text(&draft["id"]).to_string();
                    data = json!({"id":id,"revision":draft["revision"]});
                }
                if m["status"] != "installed" {
                    let draft = find_item(&state, m["draft_id"].as_str().ok_or("不支持外置草稿")?)?;
                    if draft["status"] != "installed" {
                        data["draft_revision"] = draft["revision"].clone();
                    }
                }
                node.call("model.install", data)?
            } else {
                node.call(op, json!({"id":id}))?
            };
            let m = find_item(&state, &id)?;
            if a.json {
                println!("{m}")
            } else {
                println!(
                    "{id} · {}",
                    m["task"]["status"].as_str().unwrap_or(text(&m["status"]))
                )
            }
        }
        ["model", action @ ("verify" | "repair"), model] => {
            let id = launch::model_id(model);
            if *action == "repair" {
                let s = node.state()?;
                let m = find_item(&s, &id)?;
                node.call("model.repair", json!({"id":id,"revision":m["revision"]}))?;
            } else {
                node.call("model.verify", json!({"id":id}))?;
            }
            loop {
                let state = node.state()?;
                let m = find_item(&state, &id)?;
                if m["verified"] == true {
                    println!(
                        "{}",
                        if a.json {
                            m.to_string()
                        } else {
                            format!("{id} · SHA-256 OK")
                        }
                    );
                    break;
                }
                if !matches!(text(&m["status"]), "queued" | "verifying" | "downloading") {
                    return Err(m["error"]
                        .as_str()
                        .unwrap_or("verification interrupted")
                        .into());
                }
                if let Err(e) = pause(450) {
                    let _ = node.call("model.pause", json!({"id":id}));
                    return Err(e);
                }
            }
        }
        ["model", action @ ("remove" | "discard"), model, "confirm"] => {
            let id = launch::model_id(model);
            let state = node.state()?;
            let m = find_item(&state, &id)?;
            let s = node.call(
                "model.remove",
                json!({"id":id,"revision":m["revision"],"partial":*action=="discard"}),
            )?;
            if a.json {
                println!("{s}")
            } else {
                println!("{id} · 已移除")
            }
        }
        ["ps"] => show_engine(&node.state()?["engine"], a.json),
        ["stop"] => {
            let state = node.state()?;
            let id = active(&state)?;
            let s = node.call("engine.stop", json!({"id":id}))?;
            if a.json {
                println!("{}", s["engine"])
            } else {
                println!("{id} · {}", text(&s["engine"]["status"]))
            }
        }
        ["bench", "card"] => {
            let s = node.state()?;
            let e = &s["engine"];
            let id = active(&s)?;
            let model = s["models"]
                .as_array()
                .and_then(|all| all.iter().find(|m| m["id"] == id))
                .ok_or("unknown model")?;
            if e["instance"].is_null() || e["plan"].is_null() {
                return Err("请用 Hub 启动模型再测速".into());
            }
            let mut rounds = vec![];
            let _ = node.call("metrics.recent", json!({}))?;
            for _ in 0..bench::ROUNDS {
                let out = node.generate(id, None, 0, true, true)?;
                if node.state()?["engine"]["instance"] != e["instance"]
                    || out["decode_tps"].is_null()
                    || !matches!(out["finish"].as_str(), Some("stop" | "length" | "eos"))
                {
                    return Err("模型切换或测试未完成".into());
                }
                rounds.push(select(
                    &out,
                    &[
                        "tokens", "cached", "prompt", "first_us", "last_us", "finish", "done",
                    ],
                ));
            }
            let hw = node.call("metrics.recent", json!({}))?;
            let selected = text(&e["gpus"])
                .split(',')
                .map(|id| {
                    hw["hardware"]["gpus"]
                        .as_array()
                        .and_then(|rows| rows.iter().find(|r| r["index"] == id))
                        .map(|r| select(r, &["name", "driver", "total", "sm"]))
                })
                .collect::<Vec<_>>();
            let mut m = select(
                model,
                &["id", "engine", "quant", "revision", "managed", "local"],
            );
            if model["local"] != true {
                m["name"] = model["name"].clone()
            }
            let mut engine = select(
                e,
                &["id", "context", "concurrency", "prefix_cache", "build"],
            );
            if !text(&e["command"]).contains(" --devices ") {
                engine["command"] = e["command"].clone();
            }
            engine["plan"] = select(
                &e["plan"],
                &[
                    "speculative",
                    "draft_tokens",
                    "mode",
                    "precision",
                    "kv",
                    "memory",
                    "chunk",
                    "parallel",
                    "engram",
                    "threshold",
                    "resident",
                ],
            );
            engine["plan"]["estimate_mib"] = select(&e["plan"]["estimate_mib"], &["peak", "host"]);
            engine["options"] = select(
                &e["options"],
                &[
                    "gpu_mib",
                    "host_mib",
                    "profile",
                    "offload",
                    "threads",
                    "engram",
                    "vision",
                    "draft_tokens",
                ],
            );
            println!(
                "{}",
                json!({"schema":"fastllm.capture.v1","os":s["os"],"version":s["version"],"timestamp":fastllm_hub::control::timestamp(),"model":m,"engine":engine,"gpus":selected,"ram":hw["hardware"]["total"],"rounds":rounds})
            );
        }
        ["bench"] => {
            let state = node.state()?;
            return node.answer(active(&state)?, None, 0, a.json);
        }
        ["api-key"] => {
            let key = node.call("api.key", json!({}))?;
            if a.json {
                println!("{key}")
            } else {
                println!("{}", text(&key["key"]))
            }
        }
        ["preset", rest @ ..] => return presets(&mut node, &a, rest),
        _ => return Err(crate::help()),
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn guide_covers_launch_schema_and_command_topics() {
        let schema: Value =
            serde_json::from_str(include_str!("../spec/request.v1.schema.json")).unwrap();
        for props in [
            &schema["definitions"]["launchOptions"]["properties"],
            &schema["definitions"]["mediaEntry"]["properties"]["options"]["properties"],
        ] {
            for key in props.as_object().unwrap().keys() {
                let flag = format!("--{}", key.replace("_mib", "_memory").replace('_', "-"));
                assert!(
                    option_help(&flag).is_ok_and(|s| s.contains(&flag)),
                    "{flag}"
                );
            }
        }
        for topic in [
            "cli",
            "run",
            "serve",
            "api",
            "media",
            "preset",
            "agent",
            "metrics",
            "downloads",
            "doctor",
        ] {
            assert!(!guide(topic).unwrap().is_empty());
        }
        assert!(option_help("--chunk").unwrap().contains("预填充"));
        assert_eq!(
            option_help("--kvmem").unwrap(),
            option_help("--resident").unwrap()
        );
        assert!(option_help("--does-not-exist").is_err());
        for flag in HELP
            .split_whitespace()
            .map(|v| v.trim_matches(['[', ']']))
            .filter(|v| v.starts_with("--"))
        {
            assert!(option_help(flag).is_ok(), "缺少参数说明 {flag}");
        }
    }
    #[test]
    fn deployment_options_are_scoped() {
        let a = Args::parse(&[
            "media",
            "save",
            "video",
            "source",
            "--devices",
            "0,1",
            "--parallel",
            "sp",
            "--gpu-memory=24GiB",
            "--host-memory",
            "64G",
            "--generate-only",
            "on",
            "--vae-precision",
            "auto",
            "--connect",
            "8000",
        ])
        .unwrap();
        assert_eq!(
            a.options,
            json!({"devices":[0,1],"parallel":"sp","gpu_mib":24576,
            "host_mib":65536,"generate_only":true,"vae_precision":null})
        );
        assert_eq!(a.connect, Some(8000));
        for bad in [
            &["media", "start", "video", "--devices", "0"][..],
            &["media", "plan", "img", "--replace"],
            &["media", "plan", "img", "--gguf-a8"],
            &["media", "plan", "img", "--parallel", "pp"],
            &["run", "qwen4", "--parallel", "sp"],
            &["api", "on", "--context", "8K"],
        ] {
            assert!(Args::parse(bad).is_err(), "{bad:?}");
        }
    }
    #[test]
    fn doctor_arguments() {
        let a = Args::parse(&["doctor", "--model", "qwen4", "--json"]).unwrap();
        assert_eq!(a.model.as_deref(), Some("fastq4"));
        assert!(a.json);
        assert!(Args::parse(&["doctor", "--context", "64K"]).is_err());
        assert!(Args::parse(&["list", "--model", "qwen4"]).is_err());
    }
    #[test]
    fn turn_off_drafts() {
        let mut opts =
            json!({"speculative":"mtp","draft_tokens":3,"threshold":"0.2","context":16384});
        overlay(&mut opts, &json!({"speculative":"off"})).unwrap();
        assert_eq!(opts, json!({"speculative":"off","context":16384}));
        assert!(overlay(&mut opts, &json!({"speculative":"off","draft_tokens":2})).is_err());
    }
    #[test]
    fn alias_or_directory() {
        assert!(!is_directory("fastq4"));
        assert!(!is_directory("nano"));
        assert!(is_directory("./fastq4"));
        assert!(is_directory(r"D:\models\qwen"));
    }
    #[test]
    fn parse_launch() {
        let kv = Args::parse(&["serve", "qwen4", "--kvmem=16K", "--context", "1M"]).unwrap();
        assert_eq!(kv.options, json!({"resident":16384,"context":1048576}));
        let a = Args::parse(&[
            "run",
            "nano",
            "--context",
            "64K",
            "--devices=1,0",
            "--dry-run",
            "--concurrency",
            "2",
        ])
        .unwrap();
        assert_eq!(
            a.options,
            json!({"context":65536,"devices":[1,0],"concurrency":2})
        );
        assert!(a.dry);
        for params in [
            &["run", "qwen4", "--bad", "x"][..],
            &["pull", "qwen4", "--context", "64K"],
            &["run", "nano", "--devices", "1,1"],
            &["run", "qwen4", "--preset"],
            &["run", "nano", "--context", "64K", "--context", "4K"],
            &["run", "nano", "--kvmem", "16K", "--resident", "8K"],
            &["serve", "nano", "--prompt", "test"],
            &["run", "nano", "--connect", "0"],
            &["serve", "17861", "--connect", "17862"],
            &["serve", "nano", "--connect", "17862", "--dry-run"],
        ] {
            assert!(Args::parse(params).is_err(), "{params:?}");
        }
    }
}
