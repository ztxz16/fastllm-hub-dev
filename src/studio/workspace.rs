//! A workspace is a node project, never a client-supplied absolute path.
use super::*;

pub(super) fn runtime(root: &Path) -> Option<PathBuf> {
    let dir = root.join("workspace-runtime");
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::MetadataExt;
        let meta = fs::symlink_metadata(&dir).ok()?;
        if unsafe { libc::geteuid() } == 0
            && meta.is_dir()
            && meta.uid() == 0
            && meta.mode() & 0o022 == 0
            && dir.join("bin/node").is_file()
            && dir.join("workspace").symlink_metadata().ok()?.is_dir()
        {
            return Some(dir);
        }
    }
    let _ = dir;
    None
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Create {
    pub name: String,
}

fn valid(name: &str) -> bool {
    !name.starts_with(['.', ' '])
        && !name.ends_with(' ')
        && !name.is_empty()
        && name.len() <= 160
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || "-_ .()".contains(c))
}
pub(super) fn list(dir: &Path) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| valid(n))
        .collect();
    names.sort();
    names
}

pub(super) fn project(root: &Path, name: &str, create: bool) -> Result<PathBuf> {
    if !valid(name) {
        return Err("请输入项目名，仅支持文字、数字、空格和 -_.()".into());
    }
    let path = runtime(root)
        .ok_or("此节点未配置工作区")?
        .join("workspace")
        .join(name);
    if create {
        if path.symlink_metadata().is_ok() {
            return Err("工作区已存在".into());
        }
        private_dir(&path, RUNNER, 0o700)?;
    } else if !path.symlink_metadata().is_ok_and(|m| m.is_dir()) {
        return Err("工作区不存在或已移走".into());
    }
    Ok(path)
}

// Start inside the staged filesystem. No host paths, shell commands or arguments
// are accepted from the UI. Drop privileges before loading any Agent package.
pub(super) fn isolated(runtime: &Path, cwd: &Path) -> Command {
    let mut cmd = Command::new("/usr/bin/setpriv");
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
        unsafe {
            cmd.pre_exec(|| {
                libc::umask(0o077);
                Ok(())
            });
        }
    }
    cmd.env_clear()
        .env("PATH", "/bin:/usr/bin")
        .env("LANG", "C.UTF-8")
        .env("NO_COLOR", "1")
        .env("HOME", "/workspace")
        .args(["--no-new-privs", "--pdeathsig", "KILL", "/usr/sbin/chroot"])
        .arg(format!("--userspec={RUNNER}:{RUNNER}"))
        .arg(format!("--groups={RUNNER}"))
        .arg(runtime)
        .args([
            "/bin/sh",
            "-c",
            r#"cd "$1" && shift && exec "$@""#,
            "fastllm-hub",
        ])
        .arg(cwd);
    cmd
}

pub(super) fn tools() -> Value {
    let mut tools = Vec::new();
    for (name, description, fields) in [
        (
            "list_files",
            "List a directory in the project. Use . for its root.",
            &["path"][..],
        ),
        (
            "read_file",
            "Read a UTF-8 project file by relative path.",
            &["path"][..],
        ),
        (
            "write_file",
            "Create or replace a UTF-8 project file. Supply its entire content.",
            &["path", "content"][..],
        ),
        (
            "edit_file",
            "Replace one exact, unique substring in a project file.",
            &["path", "old_text", "new_text"][..],
        ),
    ] {
        let mut properties = json!({});
        for key in fields {
            properties[*key] = json!({"type":"string"})
        }
        tools.push(json!({"name":name,"description":description,
            "inputSchema":{"type":"object","properties":properties,"required":fields,"additionalProperties":false},
            "deferLoading":false}));
    }
    json!(tools)
}

pub(super) fn call(root: &Path, project: &Path, p: &Value) -> Result<String> {
    let runtime = runtime(root).ok_or("工作区已关闭")?;
    let mut cmd = isolated(
        &runtime,
        &Path::new("/workspace").join(project.file_name().ok_or("未知工作区")?),
    );
    let mut child = cmd
        .args([
            "/bin/node",
            "--permission",
            "--allow-fs-read=.",
            "--allow-fs-write=.",
            "-e",
            include_str!("files.cjs"),
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(err)?;
    let mut input = child.stdin.take().unwrap();
    let sent = serde_json::to_writer(&mut input, &json!({"tool":p["tool"],"args":p["arguments"]}));
    drop(input);
    let out = child.wait_with_output().map_err(err)?;
    sent.map_err(err)?;
    let text = String::from_utf8(out.stdout).map_err(err)?;
    if out.status.success() {
        Ok(text)
    } else if text.is_empty() {
        Err("Workspace tool failed".into())
    } else {
        Err(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn project_is_a_single_visible_name() {
        for bad in [
            "",
            " ",
            "..",
            "../outside",
            "a/b",
            "/tmp",
            r"C:\windows",
            ".dsh",
            "x\n",
        ] {
            assert!(!valid(bad))
        }
        for ok in ["测试 - 1", "app.js", "lib_v2"] {
            assert!(valid(ok))
        }
    }
}
