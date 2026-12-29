//! Only fixed loopback destinations. Never forward the API key to the engine.
use super::{
    engine::client,
    err,
    metrics::{Meter, Traffic},
    Studio,
};
use crate::catalog::Result;
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    io::{BufRead, BufReader, Read, Write},
    sync::{Arc, Mutex, Weak},
    thread,
};
use tiny_http::{Header, Method, Request, Response, Server};

const LIMIT: usize = 8 * 1024 * 1024;
// Managed engine profile. Only advertise implemented routes of the active adapter.
use super::native::ROUTES as ENDPOINTS;
#[derive(Default)]
struct Capacity {
    active: u32,
    limit: u32,
}
#[derive(Clone, Default)]
pub(super) struct Slot(Arc<std::sync::Mutex<Capacity>>);
pub(super) struct Permit(Arc<std::sync::Mutex<Capacity>>);
impl Drop for Permit {
    fn drop(&mut self) {
        self.0.lock().unwrap().active -= 1;
    }
}
impl Slot {
    pub fn new(limit: u32) -> Self {
        Self(Arc::new(std::sync::Mutex::new(Capacity {
            active: 0,
            limit,
        })))
    }
    pub fn acquire(&self) -> Option<Permit> {
        let mut cap = self.0.lock().unwrap();
        if cap.active >= cap.limit {
            return None;
        }
        cap.active += 1;
        Some(Permit(self.0.clone()))
    }
    // Retire this generation permanently. Older bridges cannot acquire permits
    // for a replacement engine, even if they still have a copy of the slot.
    pub fn close(&self, force: bool) -> Result<()> {
        let mut cap = self.0.lock().unwrap();
        if !force && cap.active > 0 {
            return Err("模型仍有运行中的请求，请稍后再试".into());
        }
        cap.limit = 0;
        Ok(())
    }
    pub fn capacity(&self) -> u32 {
        self.0.lock().unwrap().limit
    }
    fn active(&self) -> u32 {
        self.0.lock().unwrap().active
    }
}
#[test]
fn shared_capacity_and_retirement() {
    let s = Slot::new(2);
    let a = s.acquire().unwrap();
    let b = s.clone().acquire().unwrap();
    assert!(s.acquire().is_none());
    assert!(s.close(false).is_err());
    drop(a);
    assert!(s.acquire().is_some());
    drop(b);
    s.close(false).unwrap();
    assert!(s.acquire().is_none());
}
#[derive(Default)]
pub(super) struct Gateway {
    pub port: Option<u16>,
    desktop: Option<Weak<Mutex<Studio>>>,
    listener: Option<DesktopApi>,
    key: Option<String>,
    pub(super) slot: Slot,
    rejected: u64,
}
// Desktop exposes inference only. The control plane stays on Tauri IPC.
struct DesktopApi(Arc<Server>);
impl Drop for DesktopApi {
    fn drop(&mut self) {
        self.0.unblock();
    }
}
impl DesktopApi {
    fn open(owner: Weak<Mutex<Studio>>) -> Result<(Self, u16)> {
        let server = Server::http(("127.0.0.1", 17862))
            .or_else(|_| Server::http(("127.0.0.1", 0)))
            .map_err(|e| e.to_string())?;
        let port = server.server_addr().to_ip().ok_or("no TCP port")?.port();
        let host = format!("127.0.0.1:{port}");
        let localhost = format!("localhost:{port}");
        let server = Arc::new(server);
        let api = Self(server.clone());
        thread::Builder::new()
            .name("desktop-api".into())
            .spawn(move || {
                for req in server.incoming_requests() {
                    let Some(studio) = owner.upgrade() else { break };
                    let Ok(mut studio) = studio.lock() else { break };
                    if !studio
                        .gateway
                        .listener
                        .as_ref()
                        .is_some_and(|active| Arc::ptr_eq(&active.0, &server))
                    {
                        break;
                    }
                    let mut hosts = req.headers().iter().filter(|h| h.field.equiv("Host"));
                    let valid = hosts
                        .next()
                        .is_some_and(|h| h.value.as_str() == host || h.value.as_str() == localhost)
                        && hosts.next().is_none()
                        && !req.headers().iter().any(|h| h.field.equiv("Origin"));
                    if !valid || !(req.url().starts_with("/v1/") || req.url() == "/health") {
                        reject(req, 403, "Local inference API only");
                        continue;
                    }
                    studio.handle_http(req);
                }
            })
            .map_err(err)?;
        Ok((api, port))
    }
}
#[test]
fn desktop_api_is_local_authenticated_and_opt_in() {
    let studio = Studio::new().unwrap().desktop();
    let call = |method: &str, params| studio.lock().unwrap().call(method, params).unwrap();
    let status = call("api.state", json!({}));
    assert!(status["port"].is_null());
    let api = call("api.configure", json!({"enabled":true}));
    let port = api["port"].as_u64().unwrap();
    let key = call("api.key", json!({}));
    let check = |path: &str, auth: bool, origin: bool| {
        let mut req = client(3)
            .get(format!("http://127.0.0.1:{port}/{path}"))
            .config()
            .http_status_as_error(false)
            .build();
        if auth {
            req = req.header("x-api-key", key["key"].as_str().unwrap());
        }
        if origin {
            req = req.header("Origin", "https://example.org");
        }
        req.call().unwrap().status().as_u16()
    };
    assert_eq!(check("api/v1", true, false), 403);
    assert_eq!(check("v1/models", true, true), 403);
    assert_eq!(check("v1/models", false, false), 401);
    assert_eq!(check("v1/models", true, false), 200);
    call("api.rotate", json!({}));
    assert_eq!(check("v1/models", true, false), 401);
    let off = call("api.configure", json!({"enabled":false}));
    assert!(off["port"].is_null());
    assert_eq!(off["enabled"], false);
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Switch {
    enabled: bool,
}
impl Gateway {
    pub(super) fn enable(&mut self, key: String) {
        self.key = Some(key)
    }
    pub fn rejected(&self) -> u64 {
        self.rejected
    }
    pub fn busy(&self) -> bool {
        self.slot.active() > 0
    }
    pub fn manage(
        &mut self,
        method: &str,
        p: Value,
        protocols: Vec<&'static str>,
    ) -> Result<Value> {
        let rotate = || {
            format!(
                "flh-{}{}",
                uuid::Uuid::new_v4().simple(),
                uuid::Uuid::new_v4().simple()
            )
        };
        match method {
            "api.configure" => {
                let enable = super::parse::<Switch>(p)?.enabled;
                if enable && self.port.is_none() {
                    let owner = self.desktop.clone().ok_or("本机 API 监听端口不可用")?;
                    let (api, port) = DesktopApi::open(owner)?;
                    self.listener = Some(api);
                    self.port = Some(port);
                }
                if !enable {
                    self.key = None;
                    if self.listener.take().is_some() {
                        self.port = None;
                    }
                } else if self.key.is_none() {
                    self.key = Some(rotate())
                }
            }
            "api.state" if p == json!({}) => (),
            "api.key" if p == json!({}) => {
                return Ok(json!({"key":self.key.as_ref().ok_or("请先开启 API")?}))
            }
            "api.rotate" if p == json!({}) && self.key.is_some() => self.key = Some(rotate()),
            _ => return Err("请检查 API 状态与配置".into()),
        }
        let active = self.slot.active();
        Ok(json!({
            "port":self.port,"enabled":self.key.is_some(),
            "hint":self.key.as_ref().map(|k|&k[k.len()-6..]),
            "active":active,"capacity":self.slot.capacity(),"busy":active>0,"rejected":self.rejected,"endpoints":protocols
        }))
    }
}
fn reply(req: Request, status: u16, v: Value) {
    let mut r = Response::from_string(v.to_string())
        .with_status_code(status)
        .with_header(Header::from_bytes("Content-Type", "application/json").unwrap())
        .with_header(Header::from_bytes("Cache-Control", "no-store").unwrap());
    if status == 429 {
        r.add_header(Header::from_bytes("Retry-After", "1").unwrap())
    }
    let _ = req.respond(r);
}
fn reject(req: Request, status: u16, message: &str) {
    reply(
        req,
        status,
        json!({"error":{"message":message,"type":"request_error","code":status}}),
    )
}
fn credential(req: &Request) -> Option<&str> {
    req.headers().iter().find_map(|h| {
        if h.field.equiv("Authorization") {
            h.value.as_str().strip_prefix("Bearer ")
        } else if h.field.equiv("x-api-key") {
            Some(h.value.as_str())
        } else {
            None
        }
    })
}
impl Studio {
    pub(super) fn protocols(&self) -> Vec<&'static str> {
        ENDPOINTS
            .into_iter()
            .chain([crate::protocol::IMAGE_ROUTE])
            .filter(|route| {
                self.engine
                    .as_ref()
                    .map_or_else(|| ENDPOINTS.contains(route), |e| e.supports(route))
            })
            .collect()
    }
    fn capabilities(&self) -> Value {
        let native = self.engine.as_ref().map(|e| &e.native);
        let caps = self.engine.as_ref().and_then(|e| e.caps.as_ref());
        json!({
            "schema":1, "engine":self.engine.as_ref().map(|e| &e.launch.kind),
            "instance":caps.map(|c| &c.instance), "engine_max_concurrent_requests":caps.map(|c|c.max_concurrent_requests),
            "context":self.engine.as_ref().map(|e|e.launch.context), "prefix_cache":caps.map(|c|c.prefix_cache),
            "model":self.engine.as_ref().map(|e|&e.launch.id),
            "ready":self.engine.is_some(), "image_input":caps.is_some_and(|c| c.image_input),
            "protocols":self.protocols(), "native_protocols":caps.map(|c| &c.protocols),
            "translated_protocols":self.protocols().into_iter().filter(|p|self.engine.as_ref().is_some_and(|e|!e.native_protocol(p))).collect::<Vec<_>>(), "stream":self.engine.as_ref().is_none_or(|e| e.supports("chat/completions")), "max_concurrent_requests":self.gateway.slot.capacity(),
            "usage":{"input":true,"output":true,"cached":true},
            "telemetry":{"url":"/v1/metrics","schema":1,"timing":"stream",
                "native_schema":caps.map(|_|1),
                "kv_capacity":self.engine.as_ref().is_some_and(|e|e.kv.is_some()) || native.is_some_and(|s|s.supports("kv","capacity_tokens")),
                "kv_live":native.is_some_and(|s|s.supports("kv","active_tokens")),
                "speculative_acceptance":native.is_some_and(|s|s.supports("speculative","proposed"))}
        })
    }
    /// Allow an embedded desktop session to open the inference API on demand.
    pub fn desktop(self) -> Arc<Mutex<Self>> {
        Arc::new_cyclic(|owner| {
            let mut studio = self;
            studio.gateway.desktop = Some(owner.clone());
            Mutex::new(studio)
        })
    }
    pub fn listen(&mut self, port: u16) {
        self.gateway.port = Some(port)
    }
    pub fn handle_http(&mut self, req: Request) {
        let Some(key) = &self.gateway.key else {
            return reject(req, 403, "API disabled");
        };
        if credential(&req) != Some(key.as_str()) {
            return reject(req, 401, "API key required");
        }
        self.tick();
        let path = req.url().split('?').next().unwrap_or_default().to_owned();
        if req.method() == &Method::Get {
            match path.as_str() {
                "/health" => {
                    let ok = self.engine.is_some();
                    reply(
                        req,
                        if ok { 200 } else { 503 },
                        json!({"status":if ok{"ok"}else{"unavailable"}}),
                    )
                }
                "/v1/models" => {
                    let list: Vec<_> = self
                        .engine
                        .iter()
                        .map(|e| {
                            json!({
                                "id":e.launch.id,"object":"model","owned_by":e.launch.kind,"created":0
                            })
                        })
                        .collect();
                    reply(req, 200, json!({"object":"list","data":list}))
                }
                "/v1/capabilities" => reply(req, 200, self.capabilities()),
                "/v1/metrics" => reply(req, 200, self.metrics()),
                _ => reject(req, 404, "Unknown route"),
            }
            return;
        }
        let Some(api) = path
            .strip_prefix("/v1/")
            .filter(|a| crate::protocol::known(a))
        else {
            return reject(req, 404, "Unknown route");
        };
        if req.method() != &Method::Post {
            return reject(req, 405, "POST required");
        }
        if req.body_length().is_none_or(|n| n > LIMIT) {
            return reject(req, 413, "Missing length or payload too large");
        }
        let Some(engine) = self.engine.as_ref() else {
            return reject(req, 503, "Start a model first");
        };
        if !engine.supports(api) {
            return reject(req, 404, "Protocol unavailable on this engine");
        }
        let Some(slot) = self.gateway.slot.acquire() else {
            self.gateway.rejected += 1;
            return reject(req, 429, "Model busy");
        };
        let endpoint = engine.endpoint;
        let traffic = Traffic {
            totals: None,
            history: self.history.clone(),
            context: engine.launch.context,
            model: engine.launch.id.clone(),
            source: "api".into(),
        };
        let native = engine.native_protocol(api);
        let images = engine.caps.as_ref().is_some_and(|c| c.image_input);
        let chat = engine.native_protocol("chat/completions");
        let api = api.to_owned();
        thread::spawn(move || {
            let mut req = req;
            let Ok(mut body) =
                serde_json::from_reader::<_, Value>(req.as_reader().take(LIMIT as u64 + 1))
            else {
                return reject(req, 400, "Invalid JSON");
            };
            if !body.is_object() {
                return reject(req, 400, "Expected object");
            }
            if !body["model"].is_null() && body["model"] != traffic.model {
                return reject(req, 404, "Unknown model");
            }
            let native = match crate::protocol::images(&api, &body) {
                Err(_) => return reject(req, 400, "Expected valid inline JPEG or PNG user input"),
                Ok(true) if !images => {
                    return reject(req, 400, "Image input is not enabled for this model")
                }
                Ok(true) if chat && crate::protocol::translates(&api) => false,
                _ => native,
            };
            body["model"] = json!(traffic.model);
            let _ = forward(
                req,
                (&api, native),
                endpoint,
                body,
                &traffic,
                Some(slot),
                |_| true,
            );
        });
    }
}
pub(super) fn forward(
    req: Request,
    (api, native): (&str, bool),
    endpoint: super::engine::Endpoint,
    mut body: Value,
    traffic: &Traffic,
    slot: Option<Permit>,
    mut preview: impl FnMut(&Value) -> bool,
) -> Result<()> {
    let stream = body["stream"] == true;
    if api == crate::protocol::IMAGE_ROUTE
        && (stream || body["prompt"].as_str().is_none_or(|s| s.trim().is_empty()))
    {
        reject(
            req,
            400,
            "Image generation requires a prompt and non-streaming JSON",
        );
        return Ok(());
    }
    let hide_usage = stream
        && matches!(api, "chat/completions" | "completions")
        && body["stream_options"]["include_usage"] != true;
    if hide_usage {
        if !body["stream_options"].is_null() && !body["stream_options"].is_object() {
            reject(req, 400, "Invalid stream_options");
            return Ok(());
        }
        body["stream_options"]["include_usage"] = json!(true)
    }
    let upstream = if native {
        api
    } else {
        match crate::protocol::to_chat(api, &body) {
            Ok(v) => body = v,
            Err(e) => {
                reject(req, 400, &e);
                return Ok(());
            }
        }
        "chat/completions"
    };
    let port = endpoint.port;
    if crate::protocol::ROUTES.contains(&upstream) && body.get("top_k").is_none() {
        if let Some(k) = endpoint.top_k {
            body["top_k"] = json!(k);
        }
    }
    let meter = traffic.begin(api, stream);
    let response = client(600)
        .post(format!("http://127.0.0.1:{port}/v1/{upstream}"))
        .config()
        .http_status_as_error(false)
        .build()
        .header("Content-Type", "application/json")
        .send(body.to_string().as_bytes());
    if !native && response.as_ref().is_ok_and(|r| r.status().is_success()) {
        let codec = crate::protocol::Projection::new(
            api,
            &traffic.model,
            &uuid::Uuid::new_v4().simple().to_string(),
            super::metrics::now() / 1000,
        );
        return projected(
            req,
            response.unwrap(),
            codec,
            meter,
            slot,
            &mut preview,
            (stream, api == "completions"),
        );
    }
    deliver(req, response, Some((meter, slot)), hide_usage, &mut preview)
}

fn deliver(
    req: Request,
    response: std::result::Result<ureq::http::Response<ureq::Body>, ureq::Error>,
    mut meter: Option<(Meter, Option<Permit>)>,
    hide_usage: bool,
    preview: &mut impl FnMut(&Value) -> bool,
) -> Result<()> {
    let Ok(mut resp) = response else {
        reject(req, 502, "Inference engine unavailable");
        return Err("推理引擎连接失败".into());
    };
    let status = resp.status().as_u16();
    let sse = resp
        .headers()
        .get("content-type")
        .is_some_and(|v| v.as_bytes().starts_with(b"text/event-stream"));
    let mut input = BufReader::new(resp.body_mut().as_reader().take(32 * 1024 * 1024));
    if !sse || status != 200 {
        let Ok(v) = serde_json::from_reader::<_, Value>(input) else {
            reject(req, 502, "Invalid engine response");
            return Err("无效推理响应".into());
        };
        if let Some((mut m, _slot)) = meter.take() {
            m.observe(&v, false);
            m.complete(status)
        }
        reply(req, status, v);
        return Ok(());
    }
    let mut out = req.into_writer();
    out.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\nCache-Control: no-store\r\n\r\n").map_err(err)?;
    let mut line = String::new();
    let mut suppressed = false;
    loop {
        line.clear();
        if input.read_line(&mut line).map_err(err)? == 0 {
            break;
        }
        if suppressed && line.trim().is_empty() {
            suppressed = false;
            continue;
        }
        if let Some((m, _)) = meter.as_mut() {
            if let Some(data) = line.strip_prefix("data:") {
                let done = data.trim() == "[DONE]";
                if let Ok(v) = serde_json::from_str::<Value>(data) {
                    m.observe(&v, true);
                    if !preview(&v) {
                        m.complete(499);
                        return Ok(());
                    }
                    if hide_usage
                        && v["usage"].is_object()
                        && v["choices"].as_array().is_some_and(Vec::is_empty)
                    {
                        suppressed = true;
                        continue;
                    }
                    // Some engines attach usage to the finish event. Keep that
                    // event intact for clients which opted out of usage.
                    if hide_usage && v["usage"].is_object() {
                        let mut visible = v;
                        if let Some(obj) = visible.as_object_mut() {
                            obj.remove("usage");
                        }
                        line = format!("data: {visible}\n");
                    }
                }
                // Some clients submit the next request immediately on the terminal event.
                if done || m.final_event() {
                    m.complete(status);
                    meter.take();
                }
            }
        }
        if write!(out, "{:x}\r\n{}\r\n", line.len(), line)
            .and_then(|_| {
                if line.trim().is_empty() {
                    out.flush()
                } else {
                    Ok(())
                }
            })
            .is_err()
        {
            if let Some((mut m, _slot)) = meter.take() {
                m.complete(499)
            }
            return Err("客户端已断开".into());
        }
    }
    if let Some((mut m, _slot)) = meter.take() {
        m.complete(status)
    }
    out.write_all(b"0\r\n\r\n").map_err(err)?;
    out.flush().map_err(err)
}

// Only synthesized routes use this path. Native routes remain byte-for-byte
// streams.
fn projected(
    req: Request,
    mut response: ureq::http::Response<ureq::Body>,
    mut codec: crate::protocol::Projection,
    mut meter: Meter,
    mut slot: Option<Permit>,
    preview: &mut impl FnMut(&Value) -> bool,
    (stream, completion): (bool, bool),
) -> Result<()> {
    let sse = response
        .headers()
        .get("content-type")
        .is_some_and(|v| v.as_bytes().starts_with(b"text/event-stream"));
    let mut input = BufReader::new(response.body_mut().as_reader().take(32 * 1024 * 1024));
    if !stream {
        let result = serde_json::from_reader::<_, Value>(input)
            .map_err(err)
            .and_then(|v| {
                codec.push(&v)?;
                codec.finish().map(|(v, _)| v)
            });
        match result {
            Ok(v) => {
                meter.observe(&v, false);
                meter.complete(200);
                drop(slot);
                reply(req, 200, v)
            }
            Err(e) => {
                meter.complete(502);
                reject(req, 502, &e)
            }
        }
        return Ok(());
    }
    if !sse {
        reject(req, 502, "Expected SSE from engine");
        return Ok(());
    }
    let mut out = req.into_writer();
    out.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\nCache-Control: no-store\r\n\r\n").map_err(err)?;
    let mut send = |s: String| {
        write!(out, "{:x}\r\n{}\r\n", s.len(), s)
            .and_then(|_| out.flush())
            .map_err(err)
    };
    let process = (|| -> Result<()> {
        let mut event = |v: Value| -> Result<()> {
            meter.observe(&v, true);
            if !preview(&v) {
                return Err("cancelled".into());
            }
            if meter.final_event() || (completion && !v["choices"][0]["finish_reason"].is_null()) {
                slot.take();
            }
            let head = v["type"]
                .as_str()
                .map_or_else(String::new, |kind| format!("event: {kind}\n"));
            send(format!("{head}data: {v}\n\n")).map_err(|_| "cancelled".to_string())
        };
        let mut line = String::new();
        loop {
            line.clear();
            if input.read_line(&mut line).map_err(err)? == 0 {
                break;
            }
            let Some(raw) = line.strip_prefix("data:") else {
                continue;
            };
            if raw.trim() == "[DONE]" {
                break;
            }
            let chunk = serde_json::from_str(raw).map_err(|_| "Invalid Chat stream")?;
            for v in codec.push(&chunk)? {
                event(v)?
            }
        }
        let (_, tail) = codec.finish()?;
        for v in tail {
            event(v)?
        }
        Ok(())
    })();
    match process {
        Ok(()) => {
            meter.complete(200);
            if completion {
                send("data: [DONE]\n\n".into())?
            }
        }
        Err(s) if s == "cancelled" => {
            meter.complete(499);
            return Ok(());
        }
        Err(s) => {
            meter.complete(502);
            let v = json!({"type":"error","error":{"type":"api_error","message":s}});
            send(format!("event: error\ndata: {v}\n\n"))?;
        }
    }
    out.write_all(b"0\r\n\r\n").map_err(err)?;
    out.flush().map_err(err)
}
