//! Headless clients use the same control calls and reservations as the GUI.
use super::{inventory, launch, pause, text, Args, Node};
use fastllm_hub::{bench, catalog::Result};
use serde_json::{json, Value};

fn require_service(node: &Node) -> Result<()> {
    if matches!(node, Node::Service(_)) {
        Ok(())
    } else {
        Err("请先在另一终端运行 fastllm-hub serve 17861，或用 --connect 指定已有节点".into())
    }
}

pub(super) fn list(state: &Value, group: &str, machine: bool) -> Result<()> {
    let items: Vec<_> = match group {
        "text" => state["models"]
            .as_array()
            .ok_or("模型列表无效")?
            .iter()
            .collect(),
        "draft" => state["drafts"]
            .as_array()
            .ok_or("草稿列表无效")?
            .iter()
            .collect(),
        "media" => state["assets"]
            .as_array()
            .ok_or("媒体列表无效")?
            .iter()
            .filter(|m| matches!(text(&m["category"]), "image" | "video" | "world"))
            .collect(),
        "all" => inventory(state).collect(),
        _ => return Err("使用 list [text|draft|media|all]".into()),
    };
    if machine {
        println!("{}", json!(items));
    } else {
        for m in items {
            let id = text(&m["id"]);
            println!(
                "{:<24} {:<14} {:<12} {}",
                launch::alias(id),
                id,
                text(&m["status"]),
                text(&m["name"])
            );
        }
    }
    Ok(())
}

pub(super) fn api(node: &mut Node, op: &str, machine: bool) -> Result<()> {
    require_service(node)?;
    let s = match op {
        "status" => node.call("api.state", json!({}))?,
        "on" | "off" => node.call("api.configure", json!({"enabled":op=="on"}))?,
        "rotate" => node.call("api.rotate", json!({}))?,
        _ => return Err("使用 api status|on|off|rotate".into()),
    };
    if machine {
        println!("{s}");
    } else if s["enabled"] == true {
        println!(
            "http://127.0.0.1:{}/v1 · 在途 {}/{} · 端点 {}",
            s["port"], s["active"], s["capacity"], s["endpoints"]
        );
    } else {
        println!("推理 API 已关闭");
    }
    Ok(())
}

pub(super) fn metrics(node: &mut Node, machine: bool) -> Result<()> {
    require_service(node)?;
    let s = node.call("metrics.recent", json!({}))?;
    if machine {
        println!("{s}");
        return Ok(());
    }
    let rows = s["samples"].as_array().ok_or("无效的指标响应")?;
    if rows.is_empty() {
        println!("暂无请求记录");
    }
    for r in rows.iter().rev().take(10) {
        let val = |k: &str| r[k].as_u64().unwrap_or(0);
        if val("status") >= 400 || matches!(text(&r["finish"]), "error" | "cancelled") {
            println!(
                "{} · {} · {} · {}",
                text(&r["model"]),
                text(&r["source"]),
                r["status"],
                text(&r["finish"])
            );
            continue;
        }
        let (n, hit, first, dt) = (
            val("prompt"),
            val("cached"),
            val("first_us"),
            val("decode_us"),
        );
        let speed = |v: Option<f64>| v.map_or_else(|| "—".into(), |s| format!("{s:.1}"));
        let ttft = if first > 0 {
            format!("{:.1} ms", first as f64 / 1000.)
        } else {
            "—".into()
        };
        let prefill = speed(bench::prefill(n, hit, first));
        let decode = speed(bench::decode(val("tokens"), 0, dt));
        println!("{} · {} · {} · TTFT {ttft} · Prefill {prefill} tok/s · Decode {decode} tok/s · cached {hit}/{n} · output {}",
            text(&r["model"]), text(&r["source"]), r["status"], r["tokens"]);
    }
    Ok(())
}

fn entries(state: &Value) -> Result<&[Value]> {
    state["media"]["models"]
        .as_array()
        .map(Vec::as_slice)
        .ok_or_else(|| "节点不支持媒体启动项".into())
}

// A title can occur for more than one model. Never guess which instance to stop.
fn lookup<'a>(rows: &'a [Value], name: &str) -> Result<Option<&'a Value>> {
    let mut found = rows
        .iter()
        .filter(|e| e["id"] == name || e["title"] == name);
    let one = found.next();
    if found.next().is_some() {
        return Err("匹配到多个媒体启动项，请改用完整 ID".into());
    }
    Ok(one)
}

fn show_item(e: &Value) {
    println!(
        "{}  {}  {}  {}  {}",
        text(&e["id"]),
        text(&e["title"]),
        text(&e["group"]),
        text(&e["status"]),
        text(&e["file"])
    );
    if let Some(err) = e["error"].as_str() {
        eprintln!("{err}")
    }
    if e["pending_changes"] == true {
        eprintln!("配置已修改，重启后生效")
    }
}

fn media_plan(
    node: &mut Node,
    state: &Value,
    source: &str,
    title: Option<&str>,
    args: &Args,
) -> Result<()> {
    let saved = entries(state)?;
    let discovered;
    let (entry, new) = if let Some(item) = lookup(saved, source)? {
        (item, false)
    } else {
        discovered = node.call("media.sources", json!({}))?;
        let items = discovered["sources"]
            .as_array()
            .ok_or("无效的媒体来源列表")?;
        let item = lookup(items, source)?
            .ok_or("未找到媒体权重或启动项，请查看 media sources 和 media list")?;
        (item, true)
    };
    let mut opts = entry["options"].clone();
    opts.as_object_mut()
        .ok_or("媒体配置无效")?
        .extend(args.options.as_object().unwrap().clone());
    let mut request = json!({"id":entry["id"],"options":opts});
    if let Some(name) = title {
        let existing = saved
            .iter()
            .find(|m| m["title"] == name && m["source_id"] == entry["source_id"]);
        if let Some(target) = existing {
            if !args.replace {
                return Err("同名启动项已存在，覆盖时请加 --replace".into());
            }
            request["id"] = target["id"].clone();
        } else if args.replace {
            return Err("没有同一权重的同名启动项，创建时请去掉 --replace".into());
        } else {
            request["create"] = json!(true);
        }
        request["title"] = json!(name);
        let s = node.call("media.save", request)?;
        let saved = entries(&s)?
            .iter()
            .find(|m| m["title"] == name && m["source_id"] == entry["source_id"])
            .ok_or("请用 media list 核对保存结果")?;
        if args.json {
            println!("{saved}")
        } else {
            show_item(saved)
        }
    } else {
        request["create"] = json!(new);
        let plan = node.call("media.plan", request)?;
        if args.json {
            println!("{plan}")
        }
        if plan["plan"].is_null() {
            return Err(plan["error"]
                .as_str()
                .unwrap_or("当前没有可用的媒体方案")
                .into());
        }
        if !args.json {
            let p = &plan["plan"];
            println!(
                "{} · GPU {} · 每卡 {} MiB · 主存 {} MiB · 引擎已安装 {}",
                text(&entry["title"]),
                p["devices"],
                p["gpu_mib"],
                p["host_mib"],
                entry["supported"]
            );
        }
    }
    Ok(())
}

pub(super) fn media(node: &mut Node, words: &[&str], args: &Args) -> Result<()> {
    if !matches!(words, ["sources"] | ["list"] | ["plan", _]) {
        require_service(node)?
    }
    let state = node.state()?;
    match words {
        ["list"] | ["sources"] => {
            let v = if words == ["sources"] {
                node.call("media.sources", json!({}))?["sources"].take()
            } else {
                state["media"]["models"].clone()
            };
            let rows = v.as_array().ok_or("无效的媒体列表")?;
            if args.json {
                println!("{v}")
            } else if rows.is_empty() {
                println!("暂无条目。用 list media 查看可下载的模型，media sources 查看本地权重。")
            } else {
                for row in rows {
                    show_item(row)
                }
            }
        }
        ["plan", source] => return media_plan(node, &state, source, None, args),
        ["save", title, source] => return media_plan(node, &state, source, Some(title), args),
        ["start" | "stop", name] | ["remove", name, "confirm"] => {
            let op = words[0];
            let entry =
                lookup(entries(&state)?, name)?.ok_or("未找到媒体启动项，请先执行 media list")?;
            let id = text(&entry["id"]);
            let mut s = node.call(&format!("media.{op}"), json!({"id":id}))?;
            if op == "remove" {
                if args.json {
                    println!("{}", json!({"removed":id}))
                } else {
                    println!("已移除 {id}，保留权重")
                }
                return Ok(());
            }
            loop {
                let item = entries(&s)?
                    .iter()
                    .find(|m| m["id"] == id)
                    .ok_or("媒体启动项已变更")?;
                let status = text(&item["status"]);
                if (op == "start" && status == "loading") || (op == "stop" && status == "stopping")
                {
                    pause(500)?;
                    s = node.state()?;
                    continue;
                }
                if status != if op == "start" { "ready" } else { "idle" } {
                    return Err(item["error"]
                        .as_str()
                        .unwrap_or("媒体服务状态已变化，请执行 media list")
                        .into());
                }
                if args.json {
                    println!("{item}")
                } else {
                    show_item(item)
                }
                break;
            }
        }
        _ => {
            return Err(
                "使用 media sources|list|plan|save|start|stop 或 media remove NAME confirm".into(),
            )
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn media_selection_requires_unambiguous_title() {
        let rows = [
            json!({"id":"a","title":"test"}),
            json!({"id":"b","title":"test"}),
        ];
        assert!(lookup(&rows, "test").is_err());
        assert_eq!(lookup(&rows, "b").unwrap(), Some(&rows[1]));
        assert!(lookup(&rows, "missing").unwrap().is_none());
    }
}
