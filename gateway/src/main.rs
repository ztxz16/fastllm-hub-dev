//! API-only companion for independently deployed engines. No control endpoint.
use fastllm_hub::{
    catalog::Result,
    studio::{acceptance, Studio},
};
use tiny_http::{Response, Server};

const USAGE: &str =
    "fastllm-gateway serve ENGINE_PORT [--port PORT]   use FASTLLM_GATEWAY_KEY (32+ chars)
fastllm-gateway probe ENGINE_PORT                 validate the native service
fastllm-gateway check GATEWAY_PORT                exercise every advertised route";

fn main() {
    if let Err(e) = run() {
        eprintln!("fastllm-gateway: {e}");
        std::process::exit(1);
    }
}
fn port(s: &str) -> Result<u16> {
    s.parse::<u16>()
        .ok()
        .filter(|&n| n != 0)
        .ok_or("invalid port".into())
}
fn key() -> Result<String> {
    std::env::var("FASTLLM_GATEWAY_KEY")
        .ok()
        .filter(|s| (32..=256).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_graphic()))
        .ok_or("set FASTLLM_GATEWAY_KEY to a private 32-256 character API key".into())
}
fn run() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let refs: Vec<_> = args.iter().map(String::as_str).collect();
    match refs.as_slice() {
        [] | ["help" | "--help"] => println!("{USAGE}"),
        ["--version"] => println!("fastllm-gateway {}", env!("CARGO_PKG_VERSION")),
        ["probe", p] => println!("{}", acceptance::probe(port(p)?, None)?),
        ["check", p] => println!("{}", acceptance::probe(port(p)?, Some(&key()?))?),
        ["serve", p, options @ ..] => {
            let engine = port(p)?;
            let listen = match options {
                [] => 17863,
                ["--port", s] => s.parse().map_err(|_| "invalid listen port")?,
                _ => return Err(USAGE.into()),
            };
            let key = key()?;
            let server = Server::http(("127.0.0.1", listen)).map_err(|e| e.to_string())?;
            let listen = server.server_addr().to_ip().unwrap().port();
            let mut node = Studio::gateway_only(engine, listen, key)?;
            let host = format!("127.0.0.1:{listen}");
            println!("FastLLM Gateway http://{host}/ (loopback only)");
            for req in server.incoming_requests() {
                let header = |name: &'static str| {
                    req.headers()
                        .iter()
                        .find(|h| h.field.equiv(name))
                        .map(|h| h.value.as_str())
                };
                if header("Host") != Some(host.as_str()) || header("Origin").is_some() {
                    let _ = req.respond(Response::empty(403));
                } else {
                    node.handle_http(req);
                }
            }
        }
        _ => return Err(USAGE.into()),
    }
    Ok(())
}
