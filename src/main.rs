use fastllm_hub::catalog::Result;

#[cfg(feature = "release-tools")]
mod cli;
mod model_cli;
mod server;

fn help() -> String {
    let mode = server::MODE;
    let usage = format!("FastLLM Hub · protocol 1 · {mode}\n  serve [PORT] [--connect LOCAL_PORT]    localhost, default 17861, 0 selects an available port\n");
    let usage = usage + model_cli::HELP;
    #[cfg(feature = "release-tools")]
    let usage = usage + cli::HELP;
    usage
}

fn main() {
    if let Err(e) = run() {
        eprintln!("fastllm-hub: {e}");
        std::process::exit(1)
    }
}

fn run() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let refs: Vec<_> = args.iter().map(String::as_str).collect();
    match refs.as_slice() {
        [] | ["--help"] | ["help"] => println!("{}", help()),
        ["--version"] => println!("fastllm-hub {}", env!("CARGO_PKG_VERSION")),
        ["serve"] => server::serve(17861, None)?,
        ["serve", port] if port.bytes().all(|b| b.is_ascii_digit()) => {
            server::serve(port.parse().map_err(|_| "invalid port")?, None)?
        }
        ["serve", port, "--connect", peer] if port.bytes().all(|b| b.is_ascii_digit()) => {
            server::serve(
                port.parse().map_err(|_| "invalid port")?,
                Some(peer.parse().map_err(|_| "invalid local port")?),
            )?
        }
        ["run" | "serve" | "list" | "ps" | "stop" | "bench" | "pull" | "preset" | "api-key"
        | "--connect", ..] => model_cli::run(&refs)?,
        #[cfg(feature = "release-tools")]
        other => cli::run(other)?,
        #[cfg(not(feature = "release-tools"))]
        _ => return Err(help()),
    }
    Ok(())
}
