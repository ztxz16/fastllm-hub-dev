//! One stdio server per turn, with a stable local profile for thread recovery.
use super::*;
use crate::studio::ChildGuard;
use std::sync::mpsc::{self, RecvTimeoutError};

pub(super) fn valid(id: &str) -> bool {
    uuid::Uuid::parse_str(id).is_ok_and(|u| u.to_string() == id)
}

fn send(w: &mut impl Write, value: Value) -> Result<()> {
    writeln!(w, "{value}")
        .and_then(|_| w.flush())
        .map_err(|_| "Codex 通信中断".into())
}

fn update(r: &mut Report, method: &str, p: &Value) {
    match method {
        "turn/started" => r.phase = Some("正在处理"),
        "item/started" if p["item"]["type"] == "agentMessage" => {
            r.phase = Some("正在生成");
            r.text.clear();
        }
        "item/agentMessage/delta" => {
            if let Some(delta) = p["delta"].as_str() {
                r.text.extend(
                    delta
                        .chars()
                        .take(32000usize.saturating_sub(r.text.chars().count())),
                );
            }
        }
        "item/completed" if p["item"]["type"] == "agentMessage" => {
            if let Some(s) = p["item"]["text"].as_str() {
                r.text = s.chars().take(32000).collect();
            }
        }
        "thread/tokenUsage/updated" => {
            if let Some(n) = p["tokenUsage"]["last"]["outputTokens"].as_u64() {
                r.tokens = n;
            }
        }
        _ => (),
    }
}

struct Policy(PathBuf);
impl Drop for Policy {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

impl Job {
    pub(super) fn codex(
        &self,
        mut cmd: Command,
        home: &Path,
        bin: PathBuf,
        endpoint: &str,
        prompt: &str,
        resume: Option<String>,
    ) -> Result<()> {
        let config = include_str!("codex.toml")
            .replace("{endpoint}", endpoint)
            .replace("{model}", &self.model)
            .replace("{context}", &self.context.to_string());
        write_policy(&home.join("config.toml"), &config)?;
        write_policy(
            &home.join("INSTRUCTIONS.md"),
            if self.project.is_some() {
                "You are Codex in FastLLM Hub. Use the provided file tools on relative paths in the selected project. Read relevant files before changing them, save requested edits, and check the result. You cannot execute commands. Never claim to have run tests. Respond in the user's language."
            } else {
                include_str!("codex-instructions.md")
            },
        )?;
        cmd.arg(bin)
            .args(["app-server", "--strict-config", "--listen", "stdio://"]);
        let data = self
            .root
            .join(format!("codex-{}-{}", self.version, self.model));
        if !data.is_dir() {
            private_dir(&data, 0, 0o711)?;
        }
        let work = self
            .project
            .clone()
            .unwrap_or_else(|| data.join("workspace"));
        if self.project.is_none() && !work.is_dir() {
            private_dir(&work, 0, 0o755)?;
        }
        // The Codex index stores absolute rollout paths. Keep CODEX_HOME stable
        // across jobs and replace policy files atomically from the staging dir.
        let profile = if self.project.is_some() {
            use sha2::{Digest, Sha256};
            data.join(format!(
                "profile-{:x}",
                Sha256::digest(work.as_os_str().as_encoded_bytes())
            ))
        } else {
            data.join("profile")
        };
        if !profile.is_dir() {
            private_dir(&profile, RUNNER, 0o700)?;
        }
        for name in ["config.toml", "INSTRUCTIONS.md"] {
            fs::rename(home.join(name), profile.join(name)).map_err(err)?;
        }
        let _policy = Policy(profile.join("config.toml"));
        cmd.current_dir(&work)
            .env("CODEX_HOME", &profile)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        self.report.lock().unwrap().phase = Some(if resume.is_some() {
            "正在恢复会话"
        } else {
            "正在启动 Codex"
        });
        let mut child = ChildGuard::launch(&mut cmd)?;
        let started = self.report.lock().unwrap().started;
        self.report.lock().unwrap().spawn_ms = Some(now().saturating_sub(started));
        let mut input = child.0.stdin.take().unwrap();
        let output = child.0.stdout.take().unwrap();
        let (tx, rx) = mpsc::sync_channel(64);
        thread::spawn(move || {
            let mut reader = BufReader::new(output);
            loop {
                let mut line = String::new();
                let Ok(n) = reader.by_ref().take(8 * 1024 * 1024).read_line(&mut line) else {
                    break;
                };
                if n == 0 || !line.ends_with('\n') {
                    break;
                }
                if let Ok(v) = serde_json::from_str::<Value>(&line) {
                    if tx.send(v).is_err() {
                        break;
                    }
                }
            }
        });
        send(
            &mut input,
            json!({"id":1,"method":"initialize","params":{
                "capabilities":{"experimentalApi":true},
                "clientInfo":{"name":"fastllm-hub","title":"FastLLM Hub","version":env!("CARGO_PKG_VERSION")}
            }}),
        )?;
        let start = Instant::now();
        let mut id = String::new();
        let mut turn = String::new();
        loop {
            if self.cancelled() || start.elapsed().as_secs() >= 240 {
                if !turn.is_empty() {
                    let _ = send(
                        &mut input,
                        json!({"id":4,"method":"turn/interrupt","params":{"threadId":id,"turnId":turn}}),
                    );
                    let until = Instant::now() + Duration::from_millis(500);
                    while let Ok(msg) =
                        rx.recv_timeout(until.saturating_duration_since(Instant::now()))
                    {
                        if msg["id"] == 4
                            || msg["method"] == "turn/completed"
                            || Instant::now() >= until
                        {
                            break;
                        }
                    }
                }
                return Err("执行超时或已停止".into());
            }
            let msg = match rx.recv_timeout(Duration::from_millis(80)) {
                Ok(msg) => msg,
                Err(RecvTimeoutError::Timeout) => continue,
                Err(_) => return Err("Codex 服务退出，请检查节点依赖与版本".into()),
            };
            self.report.lock().unwrap().last_event_ms = Some(now().saturating_sub(started));
            let method = msg["method"].as_str().unwrap_or_default();
            let p = &msg["params"];
            if !method.is_empty() {
                if msg.get("id").is_some() {
                    if method == "item/tool/call"
                        && !id.is_empty()
                        && p["threadId"] == id
                        && self.project.is_some()
                    {
                        let result = workspace::call(&self.root, &work, p);
                        let ok = result.is_ok();
                        let text = result.unwrap_or_else(|e| e);
                        {
                            let mut r = self.report.lock().unwrap();
                            if r.tools.len() < 64 {
                                r.tools
                                    .push(p["tool"].as_str().unwrap_or_default().to_owned());
                            }
                        }
                        send(
                            &mut input,
                            json!({"id":msg["id"],"result":{"success":ok,"contentItems":[{"type":"inputText","text":text}]}}),
                        )?;
                        continue;
                    }
                    send(
                        &mut input,
                        json!({"id":msg["id"],"error":{"code":-32601,"message":"Unavailable in read-only mode"}}),
                    )?;
                    continue;
                }
                if id.is_empty() || p["threadId"] != id {
                    continue;
                }
                if method == "turn/started" {
                    turn = p["turn"]["id"].as_str().unwrap_or_default().to_owned();
                }
                if method == "turn/completed" {
                    if p["turn"]["status"] != "completed" || self.cancelled() {
                        return Err("Codex 未能完成任务，请检查模型状态或缩短上下文。".into());
                    }
                    let mut r = self.report.lock().unwrap();
                    if r.text.trim().is_empty() {
                        return Err("Codex 未返回可显示的结果".into());
                    }
                    r.thread = Some(id);
                    return Ok(());
                }
                update(&mut self.report.lock().unwrap(), method, p);
                continue;
            }
            if msg.get("error").is_some() {
                return Err(match msg["id"].as_u64() {
                    Some(2) if resume.is_some() => "无法恢复 Codex 会话，请从原消息创建分支",
                    Some(2) => "Codex 无法创建会话，请检查节点配置",
                    Some(3) => "Codex 无法发送消息，请检查上下文",
                    _ => "Codex 初始化失败，请检查版本",
                }
                .into());
            }
            match msg["id"].as_u64() {
                Some(1) => {
                    send(&mut input, json!({"method":"initialized","params":{}}))?;
                    let mut params = json!({"model":self.model,"modelProvider":"fastllm-hub","cwd":work,
                        "approvalPolicy":"never","sandbox":"read-only"});
                    let method = if let Some(prev) = &resume {
                        params["threadId"] = json!(prev);
                        "thread/resume"
                    } else {
                        if self.project.is_some() {
                            params["dynamicTools"] = workspace::tools();
                        }
                        "thread/start"
                    };
                    send(&mut input, json!({"id":2,"method":method,"params":params}))?;
                }
                Some(2) => {
                    id = msg["result"]["thread"]["id"]
                        .as_str()
                        .filter(|s| valid(s))
                        .ok_or("Codex 会话标识无效")?
                        .to_owned();
                    if resume.as_ref().is_some_and(|prev| prev != &id) {
                        return Err("Codex 会话不匹配".into());
                    }
                    send(
                        &mut input,
                        json!({"id":3,"method":"turn/start","params":{
                            "threadId":id,"input":[{"type":"text","text":prompt,"text_elements":[]}]
                        }}),
                    )?;
                }
                Some(3) => {
                    turn = msg["result"]["turn"]["id"]
                        .as_str()
                        .unwrap_or_default()
                        .to_owned()
                }
                _ => (),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_public_text_is_streamed_and_finalized() {
        let mut r = Report::default();
        update(
            &mut r,
            "item/reasoning/textDelta",
            &json!({"delta":"private"}),
        );
        update(&mut r, "item/agentMessage/delta", &json!({"delta":"ok"}));
        assert_eq!(r.text, "ok");
        update(
            &mut r,
            "item/completed",
            &json!({"item":{"type":"agentMessage","text":"ok!"}}),
        );
        update(
            &mut r,
            "thread/tokenUsage/updated",
            &json!({"tokenUsage":{"last":{"outputTokens":9}}}),
        );
        assert_eq!((r.text.as_str(), r.tokens), ("ok!", 9));
        assert!(!valid("sessions/path"));
        assert!(valid(&uuid::Uuid::new_v4().to_string()));
    }
}
