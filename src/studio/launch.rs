//! Shared vocabulary for CLI flags, node presets and reproducible GUI commands.
//! Keep the set of keys and accepted values in the public control schema.
use crate::catalog::Result;
use serde_json::{json, Value};
use std::sync::OnceLock;

fn schema() -> &'static Value {
    static SCHEMA: OnceLock<Value> = OnceLock::new();
    SCHEMA.get_or_init(|| {
        serde_json::from_str(include_str!("../../spec/request.v1.schema.json"))
            .expect("request schema")
    })
}
fn fields() -> &'static serde_json::Map<String, Value> {
    schema()["definitions"]["launchOptions"]["properties"]
        .as_object()
        .unwrap()
}
fn units(key: &str) -> (&'static str, &'static str) {
    match key {
        "gpu_mib" | "host_mib" => ("M", "G"),
        "context" | "chunk" | "resident" => ("K", "M"),
        _ => ("", ""),
    }
}
fn number(key: &str, s: &str) -> Result<u64> {
    if s == "auto" {
        return Ok(0);
    }
    let raw = s.to_ascii_uppercase();
    let (small, big) = units(key);
    let (digits, scale) = if !small.is_empty() {
        let v = if small == "M" {
            raw.strip_suffix("IB")
                .or_else(|| raw.strip_suffix('B'))
                .unwrap_or(&raw)
        } else {
            &raw
        };
        if let Some(num) = v.strip_suffix(big) {
            (num, if small == "M" { 1024 } else { 1048576 })
        } else if let Some(num) = v.strip_suffix(small) {
            (num, if small == "M" { 1 } else { 1024 })
        } else {
            (raw.as_str(), 1)
        }
    } else {
        (raw.as_str(), 1)
    };
    digits
        .parse::<u64>()
        .ok()
        .and_then(|x| x.checked_mul(scale))
        .ok_or_else(|| format!("无效数值 {s}"))
}
fn flag_name(k: &str) -> String {
    match k {
        "gpu_mib" => "gpu-memory".into(),
        "host_mib" => "host-memory".into(),
        _ => k.replace('_', "-"),
    }
}
fn valid(v: &Value, rule: &Value) -> bool {
    if let Some(a) = rule["enum"].as_array() {
        return a.contains(v);
    }
    if let Some(c) = rule.get("const") {
        return c == v;
    }
    if let Some(a) = rule["anyOf"].as_array() {
        return a.iter().any(|r| valid(v, r));
    }
    match rule["type"].as_str() {
        Some("boolean") => v.is_boolean(),
        Some("array") => v.as_array().is_some_and(|a| {
            a.len() <= 2
                && (a.len() != 2 || a[0] != a[1])
                && a.iter().all(|n| valid(n, &rule["items"]))
        }),
        Some("integer") => v.as_u64().is_some_and(|n| {
            n >= rule["minimum"].as_u64().unwrap() && n <= rule["maximum"].as_u64().unwrap()
        }),
        _ => false,
    }
}
pub fn validate(options: &Value) -> Result<()> {
    let map = options.as_object().ok_or("启动参数必须是对象")?;
    for (k, v) in map {
        let rule = fields().get(k).ok_or_else(|| format!("未知启动参数 {k}"))?;
        if !valid(v, rule) {
            return Err(format!("--{} 的值无效 · {v}", flag_name(k)));
        }
    }
    if options["vision"] == "on"
        && (options["concurrency"].as_u64().unwrap_or(0) > 1
            || options["prefix_cache"] == "on"
            || options["draft_tokens"].as_u64().unwrap_or(0) > 0
            || options["threshold"].as_str().is_some_and(|v| v != "auto")
            || options["speculative"]
                .as_str()
                .is_some_and(|v| !matches!(v, "off" | "auto")))
    {
        return Err("图片输入需要单槽，且需关闭前缀缓存和推测解码".into());
    }
    if options["speculative"] == "dfly"
        && (options["parallel"] == "pp"
            || options["concurrency"].as_u64().unwrap_or(0) > 1
            || options["draft_tokens"].as_u64().unwrap_or(0) > 7
            || options["engine"]
                .as_str()
                .is_some_and(|v| !matches!(v, "auto" | "fasthy4flash")))
    {
        return Err("DFly2.1 仅用于混元单槽，最多 7 个草稿，支持单卡或双卡 TP。".into());
    }
    if options["speculative"] == "off"
        && (options["draft_tokens"].as_u64().unwrap_or(0) > 0
            || options["threshold"].as_str().is_some_and(|v| v != "auto"))
    {
        return Err("关闭推测解码时不能指定草稿长度或阈值".into());
    }
    if let (Some(c), Some(r)) = (options["context"].as_u64(), options["resident"].as_u64()) {
        if c != 0 && r > c {
            return Err("常驻 KV 长度超过上下文".into());
        }
    }
    Ok(())
}
/// Parse *only* launch options. Control flags are handled by the caller.
pub fn insert(options: &mut Value, flag: &str, raw: &str) -> Result<()> {
    insert_flag(options, flag, raw, false)
}

pub fn insert_media(options: &mut Value, flag: &str, raw: &str) -> Result<()> {
    insert_flag(options, flag, raw, true)
}

fn insert_flag(options: &mut Value, flag: &str, raw: &str, media: bool) -> Result<()> {
    let name = flag
        .strip_prefix("--")
        .ok_or_else(|| format!("应为 --参数，收到 {flag}"))?;
    // Presets, shared commands and Launch v1 keep one canonical field.
    let name = match name {
        "kvmem" if !media => "resident",
        _ => name,
    };
    let rules = if media {
        schema()["definitions"]["mediaEntry"]["properties"]["options"]["properties"]
            .as_object()
            .unwrap()
    } else {
        fields()
    };
    let (key, rule) = rules
        .iter()
        .find(|(k, _)| flag_name(k) == name)
        .ok_or_else(|| format!("未知参数 {flag}"))?;
    if options.get(key).is_some() {
        return Err(format!("参数重复 {flag}"));
    }
    let rule = if rule.get("$ref").is_some() {
        &fields()[key]
    } else {
        rule
    };
    let v = if key == "profile" && raw == "speed" {
        json!("auto")
    } else if key == "devices" {
        if raw == "auto" {
            json!([])
        } else {
            let ids = raw
                .split(',')
                .map(|x| {
                    x.parse::<u32>()
                        .map_err(|_| "设备编号格式应为 0 或 0,1".to_string())
                })
                .collect::<Result<Vec<_>>>()?;
            json!(ids)
        }
    } else if rule["type"] == "boolean" {
        match raw {
            "on" | "true" => json!(true),
            "off" | "false" => json!(false),
            _ => return Err(format!("{flag} 请选择 on 或 off")),
        }
    } else if media && rule["enum"].is_array() && raw == "auto" {
        Value::Null
    } else if rule["enum"].is_array() {
        json!(raw.to_ascii_lowercase())
    } else {
        json!(number(key, &raw.to_ascii_lowercase())?)
    };
    if !valid(&v, rule) {
        return Err(format!("参数无效 {flag} {raw}"));
    }
    options[key] = v;
    Ok(())
}

// Parse data only. Never run a shell or pass arbitrary arguments to an engine.
pub(super) fn parse_args(id: &str, text: &str, media: bool) -> Result<Value> {
    if text.chars().count() > 4096 {
        return Err("启动参数最多 4096 个字符。".into());
    }
    let mut args = text.split_whitespace().peekable();
    let full = !media && args.peek() == Some(&"fastllm-hub");
    if full {
        args.next();
        if !matches!(args.next(), Some("serve" | "run"))
            || args.next().is_none_or(|name| model_id(name) != id)
        {
            return Err("请粘贴当前模型的启动命令，或只填写 -- 开头的参数。".into());
        }
    }
    let mut options = json!({});
    let mut port = false;
    while let Some(word) = args.next() {
        let (flag, value) = match word.split_once('=') {
            None if !media && word == "--gguf-a8" => ("--precision", "a8"),
            Some(pair) => pair,
            None => (word, args.next().unwrap_or_default()),
        };
        if value.is_empty() || value.starts_with("--") {
            return Err(format!("{flag} 缺少参数值"));
        }
        // Hub's exported command contains a standalone server port. The GUI owns its port.
        if full && flag == "--port" && !port && value.parse::<u16>().is_ok_and(|p| p > 0) {
            port = true;
            continue;
        }
        insert_flag(&mut options, flag, value, media)?;
    }
    if !media {
        validate(&options)?;
    }
    Ok(options)
}

pub fn alias(id: &str) -> &str {
    match id {
        "fastq4" => "qwen4-35b-nvfp4",
        "fastq4-fp8" => "qwen4-35b-fp8",
        "fastq4-bf16" => "qwen4-35b-bf16",
        "fastnano" => "nano",
        "fastdsv41" => "deepseek-v41",
        "fasthy4flash" => "hy4.1-flash",
        "muse-1.5-fp8" => "muse-glimmer",
        other => other,
    }
}
pub fn model_id(name: &str) -> String {
    let s = name.to_ascii_lowercase();
    match s.as_str() {
        "qwen4-dflash2" => "fastq4-dflash2".into(),
        "muse-dflash2" => "muse-1.5-dflash2".into(),
        "qwen4" | "qwen4-35b" | "qwen4-35b-nvfp4" | "qwen4-35b-a3b-nvfp4" => "fastq4".into(),
        "qwen4-fp8" | "qwen4-35b-fp8" | "qwen4-35b-a3b-fp8" => "fastq4-fp8".into(),
        "qwen4-bf16" | "qwen4-35b-bf16" | "qwen4-35b-a3b-bf16" => "fastq4-bf16".into(),
        "nano" | "nemo-nano" => "fastnano".into(),
        "muse" | "muse-glimmer" => "muse-1.5-fp8".into(),
        "muse-glimmer-30b" | "muse-glimmer-30b-fp8-block" => "fastmuse".into(),
        "deepseek-v41" | "deepseek-v4.1-flash" => "fastdsv41".into(),
        "hy4.1-flash" | "hy4.1-flash-int4" | "hy4flash" => "fasthy4flash".into(),
        _ => s,
    }
}
fn display(k: &str, v: &Value) -> Option<String> {
    if let Some(s) = v.as_str() {
        return (s != "auto").then(|| s.to_string());
    }
    if let Some(items) = v.as_array() {
        return (!items.is_empty()).then(|| {
            items
                .iter()
                .map(Value::to_string)
                .collect::<Vec<_>>()
                .join(",")
        });
    }
    let n = v.as_u64()?;
    if n == 0 {
        return None;
    }
    let (small, big) = units(k);
    if small == "M" && n % 1024 == 0 {
        return Some(format!("{}{big}", n / 1024));
    }
    if small == "M" {
        return Some(format!("{n}M"));
    }
    if small == "K" && n == 1048576 {
        return Some("1M".into());
    }
    if small == "K" && n % 1024 == 0 {
        return Some(format!("{}K", n / 1024));
    }
    Some(n.to_string())
}
// Resolve the chosen alternative into portable flags. Never export node paths,
// credentials, raw engine arguments, or automatically detected memory limits.
pub(super) fn command(id: &str, kind: &str, options: &Value, p: &Value) -> Result<String> {
    if !crate::catalog::token(id) {
        return Err("模型 ID 无效".into());
    }
    let mut flags = options.clone();
    if p["engram"] == "cpu" {
        flags["engram"] = json!("cpu");
    }
    for k in [
        "context",
        "concurrency",
        "draft_tokens",
        "speculative",
        "kv",
        "precision",
        "memory",
        "parallel",
        "chunk",
        "resident",
        "threshold",
    ] {
        if p[k].is_null() || p[k] == "native" || p[k] == "single" {
            continue;
        }
        // For Muse a positive explicit width switches auto:N to a fixed window.
        if kind == "fastmuse" && k == "draft_tokens" && options[k].as_u64().unwrap_or(0) == 0 {
            continue;
        }
        flags[k] = p[k].clone();
    }
    flags["prefix_cache"] = json!(if p["prefix_cache"] == true {
        "on"
    } else {
        "off"
    });
    validate(&flags)?;
    let mut cmd = format!("fastllm-hub serve {} --port 8000", alias(id));
    for (k, v) in flags.as_object().unwrap() {
        if k == "threshold" && kind != "fastmuse" && p["draft_mode"] == "dynamic" && v == "auto" {
            cmd.push_str(" --threshold auto");
        } else if let Some(s) = display(k, v) {
            cmd.push_str(&format!(" --{} {s}", flag_name(k)))
        }
    }
    Ok(cmd)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn kvmem_shares_the_resident_field_and_limits() {
        let parse = |s| parse_args("fastq4", s, false);
        let opts = parse("--context 1M --kvmem=16k").unwrap();
        assert_eq!(opts, json!({"context":1048576,"resident":16384}));
        assert_eq!(opts, parse("--context 1M --resident 16384").unwrap());
        assert_eq!(parse("--kvmem auto").unwrap(), json!({"resident":0}));
        let cmd = command("fastq4", "fastq4", &opts, &json!({"prefix_cache":true})).unwrap();
        assert!(cmd.contains("--context 1M") && cmd.contains("--resident 16K"));
        assert_eq!(parse(&cmd).unwrap()["resident"], 16384);
        assert!(parse("--resident 16K --kvmem 8K").is_err());
        assert!(parse("--kvmem 128K --context 64K").is_err());
        assert!(parse("--kvmem 2M").is_err());
        assert!(parse_args("video", "--kvmem 16K", true).is_err());
    }

    #[test]
    fn manual_options_use_cli_units_and_only_accept_launch_flags() {
        let parse = |line| parse_args("fastq4", line, false);
        assert_eq!(parse("--profile speed").unwrap()["profile"], "auto");
        let plan = json!({"engram":"cpu","precision":"w4a4","prefix_cache":true});
        let line = command("fastq4", "fastq4", &json!({}), &plan).unwrap();
        let resolved = parse(&line).unwrap();
        assert_eq!(resolved["engram"], "cpu");
        assert_eq!(resolved["precision"], "w4a4");
        let opts = parse("--context=128K\n--devices 1,0 --gpu-memory 16GiB --threshold 0").unwrap();
        assert_eq!(
            opts,
            json!({"context":131072,"devices":[1,0],"gpu_mib":16384,"threshold":"0"})
        );
        let cmd = command("fastq4", "fastq4", &opts, &json!({"prefix_cache":true})).unwrap();
        assert_eq!(parse(&cmd).unwrap()["prefix_cache"], "on");
        assert_eq!(parse("").unwrap(), json!({}));
        for line in [
            "--context",
            "--context --kv fp8",
            "--context 4K --context 8K",
            "--devices 1,1",
            "--port 8000",
            "fastllm-hub serve nano --port 8000",
            "--speculative off --draft-tokens 2",
            "--kv fp8;echo",
            "--unknown 1",
        ] {
            assert!(parse(line).is_err(), "{line}");
        }
        let media = |line| parse_args("media-x", line, true);
        assert_eq!(media("--generate-only on --vae-precision bf16 --devices 0,1 --parallel sp --host-memory 4G").unwrap(),
            json!({"generate_only":true,"vae_precision":"bf16","devices":[0,1],"parallel":"sp","host_mib":4096}));
        assert!(media("--context 128K").is_err());
        assert!(media("--generate-only maybe").is_err());
    }
    #[test]
    fn gguf_activation_round_trip() {
        let parse = |s: &str| parse_args("muse-1.5-ista-iq3_s", s, false);
        assert_eq!(parse("--gguf-a8").unwrap(), json!({"precision":"a8"}));
        assert!(parse("--gguf-a8 --precision bf16").is_err());
        for precision in ["a8", "bf16"] {
            let p = json!({"precision":precision,"kv":"bf16","prefix_cache":true});
            let s = command("muse-1.5-ista-iq3_s", "fastmuse", &json!({}), &p).unwrap();
            assert_eq!(parse(&s).unwrap()["precision"], precision);
        }
    }
    #[test]
    fn muse_command_preserves_dynamic_window() {
        let plan = json!({"speculative":"dflash2", "draft_tokens":7});
        for (width, fixed) in [(0, false), (7, true)] {
            let cmd = command(
                "local-123",
                "fastmuse",
                &json!({"draft_tokens":width}),
                &plan,
            )
            .unwrap();
            assert!(cmd.contains("--speculative dflash2"));
            assert_eq!(cmd.contains("--draft-tokens 7"), fixed);
        }
    }
    #[test]
    fn cli_units_round_trip() {
        let mut opts = json!({});
        for (k, v) in [
            ("--context", "1M"),
            ("--gpu-memory", "16GiB"),
            ("--host-memory", "512M"),
            ("--devices", "7,6"),
            ("--draft-tokens", "3"),
            ("--threshold", "0.2"),
        ] {
            insert(&mut opts, k, v).unwrap();
        }
        assert_eq!(
            opts,
            json!({"context":1048576,"gpu_mib":16384,"host_mib":512,"devices":[7,6],"draft_tokens":3,"threshold":"0.2"})
        );
        let c = command(
            "fastq4",
            "fastq4",
            &opts,
            &json!({"context":65536,"prefix_cache":true,"speculative":"mtp"}),
        )
        .unwrap();
        assert!(c.starts_with("fastllm-hub serve qwen4-35b-nvfp4 --port 8000"));
        assert!(
            c.contains("--context 64K")
                && c.contains("--gpu-memory 16G")
                && c.contains("--devices 7,6")
                && c.contains("--prefix-cache on")
        );
        for (key, v) in [
            ("--context", "64G"),
            ("--context", "-1"),
            ("--devices", "1,1"),
            ("--gpu-memory", "18446744073709551615G"),
            ("--evil", "x"),
            ("--kv", "fp16;whoami"),
            ("--concurrency", "129"),
        ] {
            assert!(insert(&mut json!({}), key, v).is_err());
        }
    }
    #[test]
    fn hy_draft_and_vision_contract() {
        let plan = json!({"context":8192,"concurrency":1,"prefix_cache":false,"speculative":"dfly","draft_tokens":4});
        let line = command(
            "fasthy4flash",
            "fasthy4flash",
            &json!({"engine":"fasthy4flash"}),
            &plan,
        )
        .unwrap();
        assert!(line.contains("serve hy4.1-flash ") && line.contains("--speculative dfly"));
        for o in [
            json!({"speculative":"dfly","draft_tokens":8}),
            json!({"speculative":"dfly","parallel":"pp"}),
            json!({"vision":"on","concurrency":2}),
            json!({"vision":"on","speculative":"dfly"}),
        ] {
            assert!(validate(&o).is_err());
        }
        assert!(validate(&json!({"vision":"on","prefix_cache":"off","speculative":"off"})).is_ok());
    }
    #[test]
    fn aliases() {
        assert_eq!(model_id("muse"), "muse-1.5-fp8");
        assert_eq!(model_id("muse-dflash2"), "muse-1.5-dflash2");
        for id in [
            "fastq4",
            "fastq4-fp8",
            "fastnano",
            "fastdsv41",
            "fastmuse",
            "muse-1.5-fp8",
            "fasthy4flash",
        ] {
            assert_eq!(model_id(alias(id)), id)
        }
    }
}
