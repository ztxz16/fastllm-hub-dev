#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
use fastllm_hub::{
    control::{Request, MAX_REQUEST},
    relay::Relay,
    studio::{surface::Surface, Studio},
};
use serde_json::Value;
use std::{sync::Mutex, time::Duration};

struct Workspace {
    transport: Transport,
    surface: Option<Surface>,
}

enum Transport {
    Embedded(Box<Mutex<Studio>>),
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
    let mut reply: Value = match &state.transport {
        Transport::Embedded(s) => s.lock().map_err(|_| "unavailable")?.reply(req),
        Transport::Local(client) => client.reply(&req, body.as_bytes(), false)?,
    };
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
            "json" => serde_json::from_slice::<Value>(&data)
                .is_ok_and(|v| v["schema"] == "fastllm.bench.v1"),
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
    let (transport, surface) = if let Some(index) = std::env::args().position(|x| x == "--connect")
    {
        let port = std::env::args()
            .nth(index + 1)
            .filter(|v| !v.starts_with('-'))
            .map(|v| v.parse::<u16>().expect("expected local port"))
            .unwrap_or(17861);
        let surface =
            Surface::listen(0, None, Some(port), Default::default()).expect("agent web relay");
        (Transport::Local(Relay::new(port)), Some(surface))
    } else {
        let svc = Studio::new().expect("initialise FastLLM Hub");
        let surface = svc.has_agents().then(|| {
            Surface::listen(0, None, None, svc.surface_route()).expect("agent web surface")
        });
        (Transport::Embedded(Box::new(Mutex::new(svc))), surface)
    };
    let mut context = tauri::generate_context!();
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
        .manage(Workspace { transport, surface })
        .invoke_handler(tauri::generate_handler![rpc, save_benchmark])
        .run(context)
        .expect("start FastLLM Hub");
}
