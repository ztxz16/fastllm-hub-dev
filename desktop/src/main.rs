#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
use fastllm_hub::{
    control::{Request, MAX_CHAT_REQUEST, MAX_REQUEST, MAX_WORKBENCH_REQUEST},
    studio::{surface::Surface, Studio},
};
use serde_json::Value;
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

struct Workspace {
    studio: Arc<Mutex<Studio>>,
    surface: Option<Surface>,
}

#[tauri::command(async)]
fn rpc(
    message: Value,
    state: tauri::State<'_, Workspace>,
    app: tauri::AppHandle,
) -> Result<Value, String> {
    let body = message.to_string();
    let limit = match message["method"].as_str() {
        Some("workbench.generate") => MAX_WORKBENCH_REQUEST,
        Some("chat.send") => MAX_CHAT_REQUEST,
        _ => MAX_REQUEST,
    };
    if body.len() > limit {
        return Err("request_too_large".into());
    }
    let req: Request = serde_json::from_value(message).map_err(|e| e.to_string())?;
    let probe = req.method == "studio.state" && std::env::args().any(|arg| arg == "--smoke-test");
    let overview = req.method == "agent.state";
    let mut reply = state.studio.lock().map_err(|_| "unavailable")?.reply(req);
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
#[tauri::command(async)]
fn chat_stream(
    id: String,
    events: tauri::ipc::Channel<Value>,
    state: tauri::State<'_, Workspace>,
) -> Result<(), String> {
    let stream = state
        .studio
        .lock()
        .map_err(|_| "unavailable")?
        .chat_stream(&id)?;
    std::thread::spawn(move || stream.forward(|frame| events.send(frame).is_ok()));
    Ok(())
}
#[tauri::command]
fn choose_model_path(window: tauri::WebviewWindow, gguf: bool) -> Result<Option<String>, String> {
    if window.label() != "main" {
        return Err("无权选择目录".into());
    }
    #[cfg(windows)]
    {
        use windows::Win32::{System::Com::*, UI::Shell::*};
        // The synchronous Tauri command runs on the WebView's STA thread.
        let pick = || -> windows::core::Result<Option<String>> {
            unsafe {
                let dialog: IFileOpenDialog =
                    CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
                let options = dialog.GetOptions()? | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST;
                if gguf {
                    dialog.SetFileTypes(&[Common::COMDLG_FILTERSPEC {
                        pszName: windows::core::w!("GGUF (*.gguf)"),
                        pszSpec: windows::core::w!("*.gguf"),
                    }])?;
                    dialog.SetOptions(options | FOS_FILEMUSTEXIST)?;
                } else {
                    dialog.SetOptions(options | FOS_PICKFOLDERS)?;
                }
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
            Some(if gguf {
                "选择 GGUF 文件"
            } else {
                "选择文件夹"
            }),
            Some(&parent),
            if gguf {
                gtk::FileChooserAction::Open
            } else {
                gtk::FileChooserAction::SelectFolder
            },
            Some("选择"),
            Some("取消"),
        );
        if gguf {
            let filter = gtk::FileFilter::new();
            filter.set_name(Some("GGUF (*.gguf)"));
            filter.add_pattern("*.gguf");
            dialog.add_filter(filter);
        }
        Ok((dialog.run() == gtk::ResponseType::Accept)
            .then(|| dialog.filename())
            .flatten()
            .and_then(|p| p.to_str().map(str::to_owned)))
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    Err("请填写模型目录的绝对路径".into())
}

#[tauri::command(async)]
fn model_folder(
    window: tauri::WebviewWindow,
    state: tauri::State<'_, Workspace>,
    path: String,
    importing: bool,
) -> Result<Value, String> {
    if window.label() != "main" {
        return Err("无权登记目录".into());
    }
    let mut studio = state.studio.lock().map_err(|_| "unavailable")?;
    let folder = std::path::Path::new(&path);
    if importing {
        studio.import_selected(folder)
    } else {
        studio.set_library(folder)
    }
}
#[tauri::command(async)]
fn save_work(
    window: tauri::WebviewWindow,
    state: tauri::State<'_, Workspace>,
    id: String,
) -> Result<String, String> {
    use tauri::Manager;
    if window.label() != "main" {
        return Err("无权下载作品".into());
    }
    let (mut source, ext) = state
        .studio
        .lock()
        .map_err(|_| "unavailable")?
        .open_work(&id)?;
    let name = format!("fastllm-{id}.{ext}");
    let path = window
        .path()
        .download_dir()
        .map_err(|e| e.to_string())?
        .join(&name);
    let mut dest = std::fs::File::create_new(&path).map_err(|e| e.to_string())?;
    if let Err(e) = std::io::copy(&mut source, &mut dest) {
        drop(dest);
        let _ = std::fs::remove_file(path);
        return Err(e.to_string());
    }
    Ok(name)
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
    let smoke = std::env::args().any(|arg| arg == "--smoke-test");
    let mut studio = Studio::new().expect("initialise FastLLM Hub");
    let surface = studio
        .has_agents()
        .then(|| Surface::listen(0, None, studio.surface_route()).expect("agent web surface"));
    if !smoke {
        studio.enable_downloads();
    }
    let studio = studio.desktop();
    let worker = Arc::downgrade(&studio);
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_millis(500));
        let Some(owner) = worker.upgrade() else { break };
        if let Ok(mut studio) = owner.try_lock() {
            studio.tick();
        };
    });
    let mut context = tauri::generate_context!();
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
        .manage(Workspace { studio, surface })
        .invoke_handler(tauri::generate_handler![
            rpc,
            chat_stream,
            save_work,
            save_benchmark,
            model_folder,
            choose_model_path
        ])
        .run(context)
        .expect("start FastLLM Hub");
}
