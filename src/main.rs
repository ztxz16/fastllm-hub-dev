use fastllm_hub::catalog::Result;

#[cfg(feature = "release-tools")]
mod cli;
mod model_cli;
mod server;
mod service_client;

fn help() -> String {
    let mode = server::MODE;
    let usage = format!("FastLLM Hub · protocol 1 · {mode}\n  serve [PORT]                       空节点，默认本机 17861，0 自动选端口\n");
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
    // Keep repair, rollback and offline signing available even if the selected Hub is damaged.
    #[cfg(feature = "release-tools")]
    if !matches!(
        refs.as_slice(),
        [
            "update"
                | "sign"
                | "pack"
                | "compose"
                | "renew"
                | "check"
                | "verify"
                | "stage"
                | "digest"
                | "plan",
            ..
        ]
    ) {
        fastllm_hub::studio::updates::launch_selected("fastllm-hub")?;
    }
    match refs.as_slice() {
        ["agent", "browser", "install", archives @ ..] if matches!(archives.len(), 0 | 2) => {
            fastllm_hub::studio::browser_setup(archives)?
        }
        [] | ["--help"] | ["help"] => println!("{}", help()),
        ["help", flag] if flag.starts_with("--") => println!("{}", model_cli::option_help(flag)?),
        ["help", topic] => println!("{}", model_cli::guide(topic)?.trim_end()),
        [topic, "--help"] => match model_cli::guide(topic) {
            Ok(section) => println!("{section}"),
            Err(_) => println!("{}", help()),
        },
        ["--version"] => println!("fastllm-hub {}", env!("CARGO_PKG_VERSION")),
        #[cfg(feature = "release-tools")]
        ["update", "init", channel, key, repos @ ..] if repos.len() <= 2 => {
            use fastllm_hub::studio::updates::{init, GITHUB_RELEASES, MODELSCOPE_MIRROR};
            let (github, mirror) = match repos {
                [] => (GITHUB_RELEASES, Some(MODELSCOPE_MIRROR)),
                [github, rest @ ..] => (*github, rest.first().copied()),
            };
            init(channel, std::path::Path::new(key), github, mirror, None)?;
            println!(
                "Configured {channel} · {github}{}",
                mirror.map_or(String::new(), |s| format!(" · {s}"))
            )
        }
        #[cfg(feature = "release-tools")]
        ["update", "offline", channel, key, dir] => {
            fastllm_hub::studio::updates::init(
                channel,
                std::path::Path::new(key),
                fastllm_hub::studio::updates::GITHUB_RELEASES,
                None,
                Some(std::path::Path::new(dir)),
            )?;
            println!("Offline · {channel}")
        }
        #[cfg(feature = "release-tools")]
        ["update", "path", name] => println!(
            "{}",
            fastllm_hub::studio::updates::selected(name)?.display()
        ),
        #[cfg(feature = "release-tools")]
        ["update", "exec", name, args @ ..] => {
            let path = fastllm_hub::studio::updates::selected(name)?;
            if !matches!(
                *name,
                "fastllm-hub" | "fastllm-gateway" | "fastllm-hub-desktop" | "fastagent"
            ) {
                return Err("use run or serve for models".into());
            }
            let mut cmd = std::process::Command::new(path);
            cmd.args(args);
            #[cfg(unix)]
            {
                use std::os::unix::process::CommandExt;
                return Err(cmd.exec().to_string());
            }
            #[cfg(not(unix))]
            std::process::exit(cmd.status().map_err(|e| e.to_string())?.code().unwrap_or(1))
        }
        ["probe", port] => println!(
            "{}",
            fastllm_hub::studio::acceptance::probe(
                port.parse().map_err(|_| "invalid port")?,
                None
            )?
        ),
        ["attach", upstream] => {
            server::attach(17861, upstream.parse().map_err(|_| "invalid engine port")?)?
        }
        ["attach", upstream, "--port", port] => server::attach(
            port.parse().map_err(|_| "invalid Hub port")?,
            upstream.parse().map_err(|_| "invalid engine port")?,
        )?,
        ["serve"] => server::serve(17861)?,
        ["serve", port] if port.bytes().all(|b| b.is_ascii_digit()) => {
            server::serve(port.parse().map_err(|_| "invalid port")?)?
        }
        ["run" | "serve" | "list" | "ps" | "stop" | "bench" | "update" | "model" | "pull"
        | "doctor" | "downloads" | "storage" | "preset" | "agent" | "api-key" | "api" | "media"
        | "metrics" | "--connect", ..] => model_cli::run(&refs)?,
        #[cfg(feature = "release-tools")]
        other => cli::run(other)?,
        #[cfg(not(feature = "release-tools"))]
        _ => return Err(help()),
    }
    Ok(())
}
