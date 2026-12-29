//! Loopback-only server for the embedded UI and the v1 control plane.
use fastllm_hub::{
    catalog::Result,
    control::{Request, MAX_CHAT_REQUEST, MAX_REQUEST, MAX_WORKBENCH_REQUEST},
    studio::Studio,
};
use std::io::{Read, Write};
#[cfg(target_os = "linux")]
use std::sync::atomic::{AtomicBool, Ordering};
use tiny_http::{Header, Method, Response, Server};
#[cfg(feature = "web")]
#[derive(rust_embed::RustEmbed)]
#[folder = "dist/"]
struct Web;

pub const MODE: &str = if cfg!(feature = "web") {
    "Web UI + API"
} else {
    "API only"
};

fn asset(url: &str) -> Option<(Vec<u8>, &'static str)> {
    #[cfg(feature = "web")]
    {
        let file = match url.split('?').next()? {
            "/" | "/index.html" => "index.html",
            name if name.starts_with("/assets/") => &name[1..],
            _ => return None,
        };
        let ty = if file.ends_with(".js") {
            "text/javascript"
        } else if file.ends_with(".css") {
            "text/css"
        } else if file.ends_with(".svg") {
            "image/svg+xml"
        } else if file.ends_with(".webp") {
            "image/webp"
        } else if file.ends_with(".mesh") {
            "application/octet-stream"
        } else {
            "text/html; charset=utf-8"
        };
        Some((Web::get(file)?.data.into_owned(), ty))
    }
    #[cfg(not(feature = "web"))]
    {
        let _ = url;
        None
    }
}
#[cfg(target_os = "linux")]
static STOPPING: AtomicBool = AtomicBool::new(false);
#[cfg(target_os = "linux")]
extern "C" fn on_stop(_: libc::c_int) {
    STOPPING.store(true, Ordering::Relaxed);
}

pub fn install_signals() -> Result<()> {
    #[cfg(target_os = "linux")]
    // Only signal the main thread here. It owns Studio and reaps its children.
    unsafe {
        for sig in [libc::SIGTERM, libc::SIGINT] {
            if libc::signal(sig, on_stop as *const () as libc::sighandler_t) == libc::SIG_ERR {
                return Err(std::io::Error::last_os_error().to_string());
            }
        }
    }
    Ok(())
}
pub fn stopping() -> bool {
    #[cfg(target_os = "linux")]
    {
        STOPPING.load(Ordering::Relaxed)
    }
    #[cfg(not(target_os = "linux"))]
    {
        false
    }
}
pub fn attach(port: u16, upstream: u16) -> Result<()> {
    if upstream == 0 || port == upstream {
        return Err("需要不同的引擎端口和 Hub 端口".into());
    }
    let mut studio = Studio::new()?;
    studio.attach(upstream)?;
    studio.listen(port);
    crate::model_cli::call_local(
        &mut studio,
        "api.configure",
        serde_json::json!({"enabled":true}),
    )?;
    listen(port, studio, None)
}
pub fn serve(port: u16) -> Result<()> {
    listen(port, Studio::new()?, None)
}
pub fn managed(
    port: u16,
    studio: Studio,
    request: serde_json::Value,
    api: bool,
    json: bool,
) -> Result<()> {
    listen(port, studio, Some((request, api, json)))
}
fn listen(
    port: u16,
    mut studio: Studio,
    launch: Option<(serde_json::Value, bool, bool)>,
) -> Result<()> {
    let multiplex = studio.has_agents();
    let server =
        Server::http(("127.0.0.1", if multiplex { 0 } else { port })).map_err(|e| e.to_string())?;
    let inner = server.server_addr().to_ip().ok_or("no TCP port")?.port();
    let surface = if multiplex {
        Some(fastllm_hub::studio::surface::Surface::listen(
            port,
            Some(inner),
            studio.surface_route(),
        )?)
    } else {
        None
    };
    let port = surface.as_ref().map_or(inner, |s| s.port);
    let host = format!("127.0.0.1:{port}");
    let localhost = format!("localhost:{port}");
    studio.listen(port);
    studio.enable_downloads();
    if !launch.as_ref().is_some_and(|l| l.2) {
        println!("FastLLM Hub {MODE} http://{host}/ (loopback only)");
    }
    install_signals()?;
    let mut starting = None;
    let mut last_progress = None;
    let mut machine = false;
    if let Some((request, enable_api, json)) = launch {
        machine = json;
        let id = request["id"].clone();
        crate::model_cli::call_local(&mut studio, "engine.start", request)?;
        if enable_api {
            crate::model_cli::call_local(
                &mut studio,
                "api.configure",
                serde_json::json!({"enabled":true}),
            )?;
        }
        starting = Some((id, enable_api));
    }
    loop {
        #[cfg(target_os = "linux")]
        if STOPPING.load(Ordering::Relaxed) {
            return Ok(());
        }
        studio.tick();
        if let Some((id, enabled)) = &starting {
            let state =
                crate::model_cli::call_local(&mut studio, "studio.state", serde_json::json!({}))?;
            if let Some(e) = state["error"].as_str() {
                return Err(e.into());
            }
            let e = &state["engine"];
            if e["id"] != *id || e["status"] == "stopping" {
                return Err("启动已取消".into());
            }
            crate::model_cli::report_startup(e, machine, &mut last_progress);
            if e["status"] == "ready" {
                if machine {
                    println!(
                        "{}",
                        serde_json::json!({"port":port,"api":enabled,"engine":e})
                    )
                } else {
                    crate::model_cli::show_engine(e, false);
                    if *enabled {
                        println!("API http://{host}/v1 · 使用 fastllm-hub api-key --connect {port} 读取本次密钥")
                    }
                }
                starting = None;
            }
        }
        let Some(mut req) = server
            .recv_timeout(std::time::Duration::from_millis(300))
            .map_err(|e| e.to_string())?
        else {
            continue;
        };
        let header = |k: &'static str| {
            req.headers()
                .iter()
                .find(|h| h.field.equiv(k))
                .map(|h| h.value.as_str())
        };
        let ok = header("Host").is_some_and(|name| {
            (name == host || name == localhost)
                && header("Origin").is_none_or(|v| v.strip_prefix("http://") == Some(name))
        });
        if ok && (req.url().starts_with("/v1/") || req.url() == "/health") {
            studio.handle_http(req);
            continue;
        }
        let workbench = req.url() == "/api/workbench";
        let chat = req.url() == "/api/chat";
        let streaming = req.url() == "/api/chat/stream";
        let limit = if workbench {
            MAX_WORKBENCH_REQUEST
        } else if chat {
            MAX_CHAT_REQUEST
        } else {
            MAX_REQUEST
        };
        let plain = |text: &str, status: u16| Response::from_string(text).with_status_code(status);
        let mut response = if !ok {
            plain("Only the local origin is accepted", 403)
        } else if req.method() == &Method::Get {
            match asset(req.url()) {
                Some((data, ty)) => Response::from_data(data)
                    .with_header(Header::from_bytes("Content-Type", ty).unwrap()),
                None => plain("Not found (build with --features web for UI)", 404),
            }
        } else if (!workbench && !chat && !streaming && req.url() != "/api/v1")
            || req.method() != &Method::Post
        {
            plain("Not found", 404)
        } else if header("X-FastLLM-Hub") != Some("1")
            || header("Content-Type") != Some("application/json")
        {
            // Stale pages may retry without reading the response body.
            plain("", 415)
        } else if req.body_length().is_none_or(|n| n > limit) {
            plain("Payload too large or missing length", 413)
        } else {
            let mut body = vec![];
            let parsed = req
                .as_reader()
                .take(limit as u64 + 1)
                .read_to_end(&mut body)
                .ok()
                .and_then(|_| serde_json::from_slice::<Request>(&body).ok())
                .filter(|msg| !workbench || msg.method == "workbench.generate")
                .filter(|msg| !chat || msg.method == "chat.send");
            match parsed {
                Some(msg) if streaming => {
                    let subscription = msg.params["id"]
                        .as_str()
                        .filter(|_| {
                            msg.version == fastllm_hub::PROTOCOL && msg.method == "chat.read"
                        })
                        .and_then(|id| studio.chat_stream(id).ok());
                    if let Some(stream) = subscription {
                        std::thread::spawn(move || {
                            let mut out = req.into_writer();
                            if out.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: application/x-ndjson\r\nTransfer-Encoding: chunked\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\n\r\n").is_err() {
                                return;
                            }
                            stream.forward(|frame| {
                                let data = frame.to_string();
                                write!(out, "{:x}\r\n{data}\n\r\n", data.len() + 1)
                                    .and_then(|_| out.flush())
                                    .is_ok()
                            });
                            let _ = out.write_all(b"0\r\n\r\n");
                            let _ = out.flush();
                        });
                        continue;
                    }
                    plain("Unknown or active subscription", 409)
                }
                Some(msg) => {
                    let reply = studio.reply(msg);
                    Response::from_string(reply.to_string()).with_header(
                        Header::from_bytes("Content-Type", "application/json").unwrap(),
                    )
                }
                None => plain("Invalid request", 400),
            }
        };
        let policy = "default-src 'self'; connect-src 'self' https://fastllm.com.cn/bench/api/v1/; img-src 'self' blob:; media-src 'self' blob:; style-src 'self' 'unsafe-inline'; frame-ancestors 'none'; base-uri 'none'; object-src 'none'";
        for (k, v) in [
            ("Cache-Control", "no-store"),
            ("X-Content-Type-Options", "nosniff"),
            ("Content-Security-Policy", policy),
        ] {
            response.add_header(Header::from_bytes(k, v).unwrap())
        }
        let _ = req.respond(response);
    }
}
