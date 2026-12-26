#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
use fastllm_hub::{
    control::{Request, MAX_REQUEST},
    relay::Relay,
    studio::{surface::Surface, Studio},
};
use serde_json::Value;
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

struct Workspace {
    transport: Transport,
    surface: Option<Surface>,
    port: Option<u16>,
}

enum Transport {
    Embedded(Arc<Mutex<Studio>>),
    Local(Relay),
}

#[tauri::command(async)]
fn rpc(
    message: Value,
    state: tauri::State<'_, Workspace>,
    app: tauri::AppHandle,
) -> Result<Value, String> {
    let body = message.to_string();
    if body.len() > MAX_REQUEST {
        return Err("request_too_large".into());
    }
    let req: Request = serde_json::from_value(message).map_err(|e| e.to_string())?;
    let probe = req.method == "studio.state" && std::env::args().any(|arg| arg == "--smoke-test");
    let overview = req.method == "agent.state";
    let local_storage = matches!(&state.transport, Transport::Embedded(_));
    let mut reply: Value = match &state.transport {
        Transport::Embedded(s) => s.lock().map_err(|_| "unavailable")?.reply(req),
        Transport::Local(client) => client.reply(&req, body.as_bytes(), false)?,
    };
    if reply["result"]["locations"].is_array() {
        reply["result"]["local_storage"] = local_storage.into();
        reply["result"]["node_port"] = state.port.into();
    }
    if overview && reply["result"]["web"].is_object() {
        if let Some(surface) = &state.surface {
            reply["result"]["surface_port"] = surface.port.into();
        }
    }
    if probe {
        app.exit(
            if reply["result"]["models"]
                .as_array()
                .is_some_and(|a| !a.is_empty())
            {
                0
            } else {
                1
            },
        );
    }
    Ok(reply)
}
#[tauri::command]
fn choose_folder(
    window: tauri::WebviewWindow,
    state: tauri::State<'_, Workspace>,
) -> Result<Option<String>, String> {
    if window.label() != "main" || !matches!(state.transport, Transport::Embedded(_)) {
        return Err("请在推理节点本机登记目录".into());
    }
    #[cfg(windows)]
    {
        use windows::Win32::{System::Com::*, UI::Shell::*};
        // The synchronous Tauri command runs on the WebView's STA thread.
        let pick = || -> windows::core::Result<Option<String>> {
            unsafe {
                let dialog: IFileOpenDialog =
                    CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
                dialog.SetOptions(
                    dialog.GetOptions()?
                        | FOS_PICKFOLDERS
                        | FOS_FORCEFILESYSTEM
                        | FOS_PATHMUSTEXIST,
                )?;
                if let Err(e) = dialog.Show(window.hwnd().ok()) {
                    if e.code().0 as u32 == 0x800704c7 {
                        return Ok(None);
                    }
                    return Err(e);
                }
                let path = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
                let value = path.to_string();
                CoTaskMemFree(Some(path.0.cast()));
                Ok(Some(value?))
            }
        };
        pick().map_err(|e| e.to_string())
    }
    #[cfg(target_os = "linux")]
    {
        use gtk::prelude::*;
        let parent = window.gtk_window().map_err(|e| e.to_string())?;
        let dialog = gtk::FileChooserNative::new(
            Some("选择模型目录"),
            Some(&parent),
            gtk::FileChooserAction::SelectFolder,
            Some("选择"),
            Some("取消"),
        );
        Ok((dialog.run() == gtk::ResponseType::Accept)
            .then(|| dialog.filename())
            .flatten()
            .and_then(|p| p.to_str().map(str::to_owned)))
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    Err("请填写模型目录的绝对路径".into())
}

#[tauri::command(async)]
fn connect_node(window: tauri::WebviewWindow, port: u16, open: bool) -> Result<Value, String> {
    if window.label() != "main" || port == 0 {
        return Err("无效的本地端口".into());
    }
    let relay = Relay::new(port);
    let query = |method: &str| -> Result<Value, String> {
        let body = serde_json::json!({"version":1,"request_id":format!("node-{}",std::process::id()),"method":method,"params":{}});
        let bytes = body.to_string();
        let req = serde_json::from_value(body).map_err(|e| e.to_string())?;
        let v = relay.reply(&req, bytes.as_bytes(), false)?;
        if !v["result"].is_object() {
            return Err("节点响应无效".into());
        }
        Ok(v["result"].clone())
    };
    let node = query("studio.state")?;
    if !node["models"].is_array() || !node["os"].is_string() {
        return Err("该端口不是可用的 Hub 节点".into());
    }
    if open {
        let mut cmd =
            std::process::Command::new(std::env::current_exe().map_err(|e| e.to_string())?);
        let mut child = cmd
            .arg("--connect")
            .arg(port.to_string())
            .spawn()
            .map_err(|e| e.to_string())?;
        std::thread::spawn(move || {
            let _ = child.wait();
        });
        return Ok(
            serde_json::json!({"os":node["os"],"version":node["version"],"free_bytes":node["free_bytes"]}),
        );
    }
    let mut hardware = query("metrics.recent")?["hardware"].clone();
    if hardware.is_null() {
        std::thread::sleep(Duration::from_millis(550));
        hardware = query("metrics.recent")?["hardware"].clone();
    }
    Ok(
        serde_json::json!({"os":node["os"],"version":node["version"],"free_bytes":node["free_bytes"],"gpus":hardware["gpus"]}),
    )
}
#[tauri::command]
fn add_storage(
    window: tauri::WebviewWindow,
    state: tauri::State<'_, Workspace>,
    path: String,
) -> Result<String, String> {
    if window.label() != "main" {
        return Err("无权登记目录".into());
    }
    match &state.transport {
        Transport::Embedded(s) => s
            .lock()
            .map_err(|_| "unavailable")?
            .register_storage(std::path::Path::new(&path)),
        Transport::Local(_) => Err("请在推理节点本机登记目录".into()),
    }
}
#[tauri::command]
fn save_benchmark(
    window: tauri::WebviewWindow,
    extension: String,
    data: Vec<u8>,
) -> Result<String, String> {
    use std::io::Write;
    use tauri::Manager;
    if window.label() != "main"
        || data.is_empty()
        || data.len() > 5 * 1024 * 1024
        || !match extension.as_str() {
            "png" => data.starts_with(b"\x89PNG\r\n\x1a\n"),
            "json" => serde_json::from_slice::<Value>(&data).is_ok_and(|v| {
                matches!(
                    v["schema"].as_str(),
                    Some("fastllm.bench.v1" | "fastllm.doctor.v1")
                )
            }),
            "md" => data.starts_with(b"**FastLLM Hub "),
            _ => false,
        }
    {
        return Err("无效的报告格式".into());
    }
    let dir = window.path().download_dir().map_err(|e| e.to_string())?;
    let time = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_millis();
    let name = format!("fastllm-{time}.{extension}");
    let path = dir.join(&name);
    let mut f = std::fs::File::create_new(&path).map_err(|e| e.to_string())?;
    if let Err(e) = f.write_all(&data) {
        drop(f);
        let _ = std::fs::remove_file(path);
        return Err(e.to_string());
    }
    Ok(name)
}

fn main() {
    if let Err(e) = fastllm_hub::studio::updates::launch_selected("fastllm-hub-desktop") {
        // Keep the original desktop usable to repair a damaged installation.
        eprintln!("FastLLM Hub · {e}");
    }
    let (transport, surface, port) =
        if let Some(index) = std::env::args().position(|x| x == "--connect") {
            let port = std::env::args()
                .nth(index + 1)
                .filter(|v| !v.starts_with('-'))
                .map(|v| v.parse::<u16>().expect("expected local port"))
                .unwrap_or(17861);
            let surface =
                Surface::listen(0, None, Some(port), Default::default()).expect("agent web relay");
            (
                Transport::Local(Relay::new(port)),
                Some(surface),
                Some(port),
            )
        } else {
            let mut svc = Studio::new().expect("initialise FastLLM Hub");
            let surface = svc.has_agents().then(|| {
                Surface::listen(0, None, None, svc.surface_route()).expect("agent web surface")
            });
            if !std::env::args().any(|arg| arg == "--smoke-test") {
                svc.enable_downloads();
            }
            let svc = Arc::new(Mutex::new(svc));
            let worker = Arc::downgrade(&svc);
            std::thread::spawn(move || loop {
                std::thread::sleep(Duration::from_millis(500));
                let Some(node) = worker.upgrade() else { break };
                if let Ok(mut studio) = node.try_lock() {
                    studio.tick();
                };
            });
            (Transport::Embedded(svc), surface, None)
        };
    let mut context = tauri::generate_context!();
    if let Some(p) = port {
        context.config_mut().app.windows[0].title = format!("FastLLM Hub · 127.0.0.1:{p}");
        context.config_mut().app.windows[0].data_directory = Some(format!("nodes/{p}").into());
    }
    let smoke = std::env::args().any(|arg| arg == "--smoke-test");
    if smoke {
        context.config_mut().app.windows[0].visible = false;
    }
    tauri::Builder::default()
        .setup(move |app| {
            if smoke {
                let handle = app.handle().clone();
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_secs(20));
                    handle.exit(2);
                });
            }
            Ok(())
        })
        .manage(Workspace {
            transport,
            surface,
            port,
        })
        .invoke_handler(tauri::generate_handler![
            rpc,
            save_benchmark,
            add_storage,
            choose_folder,
            connect_node
        ])
        .run(context)
        .expect("start FastLLM Hub");
}
