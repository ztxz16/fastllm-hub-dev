#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
use fastllm_hub::{
    control::{Request, MAX_REQUEST},
    relay::Relay,
    studio::Studio,
};
use serde_json::Value;
use std::{sync::Mutex, time::Duration};

enum Transport {
    Embedded(Box<Mutex<Studio>>),
    Local(Relay),
}

#[tauri::command(async)]
fn rpc(
    message: Value,
    state: tauri::State<'_, Transport>,
    app: tauri::AppHandle,
) -> Result<Value, String> {
    let body = message.to_string();
    if body.len() > MAX_REQUEST {
        return Err("request_too_large".into());
    }
    let req: Request = serde_json::from_value(message).map_err(|e| e.to_string())?;
    let probe = req.method == "studio.state" && std::env::args().any(|arg| arg == "--smoke-test");
    let reply: Value = match state.inner() {
        Transport::Embedded(s) => s.lock().map_err(|_| "unavailable")?.reply(req),
        Transport::Local(client) => client.reply(&req, body.as_bytes(), false)?,
    };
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
fn main() {
    let transport = if let Some(index) = std::env::args().position(|x| x == "--connect") {
        let port = std::env::args()
            .nth(index + 1)
            .filter(|v| !v.starts_with('-'))
            .map(|v| v.parse::<u16>().expect("expected local port"))
            .unwrap_or(17861);
        Transport::Local(Relay::new(port))
    } else {
        Transport::Embedded(Box::new(Mutex::new(
            Studio::new().expect("initialise FastLLM Hub"),
        )))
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
        .manage(transport)
        .invoke_handler(tauri::generate_handler![rpc])
        .run(context)
        .expect("start FastLLM Hub");
}
