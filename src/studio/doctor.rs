//! On-demand node checks. Only constructed messages enter the downloadable report.
use super::{models, parse, planner, Id, Result, Studio};
use serde_json::{json, Value};
use std::{
    env,
    path::PathBuf,
    process::Command,
    thread::{self, JoinHandle},
};

#[derive(Default)]
pub(super) struct Doctor {
    worker: Option<(Option<String>, JoinHandle<Value>)>,
}

#[derive(Default)]
struct Report(Vec<Value>);
impl Report {
    fn add(&mut self, level: &str, title: &str, detail: impl AsRef<str>) {
        self.0
            .push(json!({"level":level,"title":title,"detail":detail.as_ref()}));
    }
    fn finish(self) -> Value {
        let status = ["error", "warning"]
            .into_iter()
            .find(|level| self.0.iter().any(|v| v["level"] == *level))
            .unwrap_or("ok");
        json!({"schema":"fastllm.doctor.v1","version":env!("CARGO_PKG_VERSION"),
            "os":env::consts::OS,"arch":env::consts::ARCH,"timestamp":crate::control::timestamp(),
            "status":status,"checks":self.0})
    }
}

fn hint(error: &str) -> &'static str {
    let e = error.to_ascii_lowercase();
    let has = |words: &[&str]| words.iter().any(|s| e.contains(s));
    if has(&["out of memory", "显存", "内存不足", "oom_kill"]) {
        "内存或显存不足。释放占用，降低上下文长度或并发后重新规划。"
    } else if has(&["no space", "磁盘", "空间不足"]) {
        "存储空间可能不足。检查下载队列和模型存储位置。"
    } else if has(&["分片", "校验", "权重", "不完整"]) {
        "权重可能不完整。请在模型库校验文件，必要时修复或重新导入。"
    } else if has(&["driver", "驱动", "no kernel image", "gpu 不匹配"]) {
        "检查 NVIDIA 驱动、GPU 可见性和引擎支持的 SM。"
    } else if has(&["运行库", "dll", "shared libraries", "launch v1"]) {
        "检查引擎及依赖版本，尝试在更新中心修复或回退。"
    } else if has(&["timeout", "超时"]) {
        "启动超时。检查存储读取速度、内存占用和运行管理中的加载进度。"
    } else {
        "请在运行管理查看原始错误，检查启动参数或回退最近更新。"
    }
}

fn gib(bytes: u64) -> String {
    format!("{:.1} GiB", bytes as f64 / (1u64 << 30) as f64)
}

impl Studio {
    pub(super) fn diagnose(&mut self, params: Value) -> Result<Value> {
        let id = if params == json!({}) {
            None
        } else {
            Some(parse::<Id>(params)?.id)
        };
        // Never wait on subprocesses while holding the node's control lock.
        if let Some((key, worker)) = &self.doctor.worker {
            if !worker.is_finished() {
                return if *key == id {
                    Ok(json!({"checking":true}))
                } else {
                    Err("节点正在诊断其他模型，请稍后重试".into())
                };
            }
            let (key, worker) = self.doctor.worker.take().unwrap();
            if key == id {
                let mut report = worker.join().map_err(|_| "节点诊断异常结束")?;
                // Discard abandoned results after closing or suspending the client.
                if crate::control::timestamp()
                    .saturating_sub(report["timestamp"].as_u64().unwrap_or_default())
                    < 5
                {
                    report["model"] = json!(key);
                    return Ok(report);
                }
            }
        }
        self.sync_storage()?;
        let model = id
            .as_ref()
            .map(|key| {
                self.models
                    .iter()
                    .find(|m| m.id == *key && m.is_text_target())
                    .ok_or("请指定模型库中的主模型")
            })
            .transpose()?;
        let mut report = Report::default();
        let reuse = models::Reuse::index(&self.dir, &self.models);
        let locations = self.storage_view(&reuse);
        let location = model.map_or(self.storage.default_id(), |m| {
            self.storage.location(m, &self.dir)
        });
        let target = locations
            .iter()
            .find(|d| d["id"] == location)
            .filter(|_| !model.is_some_and(|m| m.local()));
        if let Some(disk) = target {
            let reserved = disk["reserved"].as_u64().unwrap_or_default();
            let free = disk["free_bytes"].as_u64();
            let title = if model.is_some() {
                "模型存储"
            } else {
                "模型库文件夹"
            };
            if disk["online"] != true {
                report.add("error", title, "目录离线，请连接存储设备或更换目录。");
            } else if let Some(free) = free {
                report.add(
                    if free <= reserved { "warning" } else { "ok" },
                    title,
                    if reserved > 0 {
                        format!("可用 {}，排队下载预计还需 {}。", gib(free), gib(reserved))
                    } else {
                        format!("可用 {}。", gib(free))
                    },
                );
            } else {
                report.add("warning", title, "无法读取可用空间，请检查目录权限。");
            }
        }
        if let Some(m) = model {
            let path = m.path(&self.dir);
            if self.downloads.pending(&m.id) {
                report.add(
                    "warning",
                    "模型文件",
                    "下载或校验尚未完成，请查看下载管理。",
                );
            } else if self.failed_checks.contains_key(&m.id) || (m.imported && !m.contained(&path))
            {
                report.add(
                    "error",
                    "模型文件",
                    "校验失败或导入目录已变化，请修复或重新导入。",
                );
            } else if m.installed(&path) {
                report.add(
                    "ok",
                    "模型文件",
                    if self.verified.contains(&m.id) {
                        "文件已校验。"
                    } else {
                        "文件已就绪，本次诊断未进行哈希校验。"
                    },
                );
            } else if m.local() || path.exists() {
                report.add("error", "模型文件", "文件不完整，请校验或重新导入。");
            } else {
                let disk = self
                    .storage
                    .root(&self.dir, self.storage.location(m, &self.dir))?;
                let needed = m
                    .pending(&self.dir)
                    .saturating_sub(reuse.estimate(&self.dir, m, disk).1);
                if target.is_some_and(|d| {
                    d["free_bytes"].as_u64().is_some_and(|n| {
                        n.saturating_sub(d["reserved"].as_u64().unwrap_or_default()) < needed
                    })
                }) {
                    report.add(
                        "error",
                        "模型文件",
                        format!("扣除排队任务后空间不足，模型预计还需 {}。", gib(needed)),
                    );
                } else {
                    report.add(
                        "warning",
                        "模型文件",
                        format!("请在模型库完成下载，预计还需 {}。", gib(needed)),
                    );
                }
            }
        }
        let setup = self.setup.as_ref().map(super::setup::Setup::view);
        if let Some(e) = setup
            .as_ref()
            .and_then(|s| s["error"].as_str())
            .or(self.engine_error.as_deref())
        {
            report.add("warning", "节点最近一次启动错误", hint(e));
        }
        let mut engines = vec![];
        for kind in models::ENGINES {
            if model.is_some_and(|m| m.kind() != kind) {
                continue;
            }
            let Some(m) = self
                .models
                .iter()
                .find(|m| m.is_text_target() && m.kind() == kind)
            else {
                continue;
            };
            if let Some(program) = self.programs.get(kind) {
                engines.push((kind, program.clone(), m.family.clone()));
            } else if model.is_some() {
                report.add(
                    "error",
                    kind,
                    "未找到对应引擎，请在更新中心检查安装和依赖。",
                );
            }
        }
        if model.is_none() && engines.is_empty() {
            report.add(
                "warning",
                "推理引擎",
                "未检测到已安装的引擎。请在模型库选择模型或前往更新中心。",
            );
        }
        let media = if model.is_none() {
            self.agents.media_probe()
        } else {
            None
        };
        self.doctor.worker = Some((
            id,
            thread::spawn(move || {
                if let Some(check) = media {
                    match check.and_then(|(mut cmd, allowed)| probe_tools(&mut cmd, &allowed)) {
                        Ok(tools) => report.add("ok", "FastPlugin · 可用工具", tools),
                        Err(e) => report.add("warning", "FastPlugin", e),
                    }
                }
                probe(report, engines)
            }),
        ));
        Ok(json!({"checking":true}))
    }
}

fn probe_tools(cmd: &mut Command, allowed: &[String]) -> Result<String> {
    let tools: Vec<Value> = planner::run(cmd, None)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .ok_or("工具发现失败，请检查运行账户、Node.js、引擎服务和路由配置")?;
    let names = tools
        .iter()
        .filter_map(|t| t["name"].as_str())
        .filter(|name| allowed.iter().any(|s| s == name))
        .collect::<Vec<_>>();
    if names.is_empty() {
        return Err("未发现已授权的媒体工具，请检查本机服务及 allow 设置".into());
    }
    Ok(names.join(" · "))
}

fn probe(mut report: Report, engines: Vec<(&'static str, PathBuf, String)>) -> Value {
    let devices = planner::devices(None).ok();
    let host = planner::host_budget().ok();
    if let Some(devices) = &devices {
        for gpu in devices {
            let name = gpu.name.as_str();
            let name = if name.len() <= 96
                && name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b" ._-+()".contains(&b))
            {
                name
            } else {
                "NVIDIA"
            };
            report.add(
                if gpu.available() == 0 {
                    "warning"
                } else {
                    "ok"
                },
                "NVIDIA GPU",
                format!(
                    "{} · SM{} · 显存 {} MiB，当前规划预算 {} MiB",
                    name,
                    gpu.sm,
                    gpu.total,
                    gpu.available()
                ),
            );
        }
    } else {
        report.add(
            "error",
            "NVIDIA GPU",
            "未找到可见设备。检查 nvidia-smi、CUDA_VISIBLE_DEVICES 和设备权限。",
        );
    }
    if let Some(host) = host {
        report.add(
            if host == 0 { "warning" } else { "ok" },
            "系统内存",
            format!("当前规划预算 {host} MiB"),
        );
    } else {
        report.add(
            "error",
            "系统内存",
            "无法读取可用内存，请检查系统资源和权限。",
        );
    }
    let drivers = planner::run(
        Command::new("nvidia-smi").args([
            "--query-gpu=driver_version",
            "--format=csv,noheader,nounits",
        ]),
        None,
    );
    match drivers
        .as_deref()
        .ok()
        .and_then(|s| s.lines().next())
        .map(str::trim)
        .filter(|s| {
            !s.is_empty() && s.len() <= 32 && s.bytes().all(|c| c.is_ascii_digit() || c == b'.')
        }) {
        Some(version) => report.add("ok", "NVIDIA 驱动", version),
        None => report.add(
            "warning",
            "NVIDIA 驱动",
            "无法读取驱动版本，请检查 nvidia-smi。",
        ),
    }
    if models::curl()
        .and_then(|curl| planner::run(Command::new(curl).args(["-q", "--version"]), None))
        .is_ok()
    {
        report.add("ok", "下载工具", "curl 可用。");
    } else {
        report.add(
            "warning",
            "下载工具",
            "未找到可用的 curl，请安装后再下载模型。",
        );
    }
    for (kind, program, family) in engines {
        let probe = match &devices {
            Some(cards) => planner::choose_program(&program, kind, cards, &[], false, false),
            None => Ok(program),
        };
        match probe.and_then(|program| planner::describe(&program, kind, &family)) {
            Err(_) => report.add(
                "error",
                kind,
                "无法读取 Launch v1 能力。检查运行库或在更新中心修复引擎。",
            ),
            Ok(desc) => match &devices {
                Some(devices) if planner::capacity(&desc, devices, host.unwrap_or(0)).is_err() => {
                    report.add(
                        "error",
                        kind,
                        "引擎与可见 GPU 的 SM 不匹配，请更换引擎包或节点。",
                    )
                }
                Some(_) => report.add("ok", kind, "支持 Launch v1，声明的架构与可见 GPU 匹配。"),
                None => report.add("warning", kind, "支持 Launch v1，未确认 GPU 架构匹配。"),
            },
        }
    }
    report.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn doctor_sanitizes_failures_and_preserves_severity() {
        let mut report = Report::default();
        report.add("error", "GPU", hint("CUDA out of memory /private/secret"));
        report.add("warning", "节点", hint("token=secret"));
        report.add("ok", "存储", "正常");
        let result = report.finish();
        assert_eq!(result["status"], "error");
        assert!(!result.to_string().contains("secret"));
        assert!(result["checks"][0]["detail"]
            .as_str()
            .unwrap()
            .contains("显存"));
    }
}
