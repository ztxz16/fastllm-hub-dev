use fastllm_hub::{
    catalog::{Catalog, Device, Result, LIMIT},
    control::timestamp,
    release::{self, err, read, read_json, write_new},
};
use std::path::Path;
pub const HELP: &str = r#"  update init CHANNEL PUBKEY [GITHUB_OWNER/REPO [MODELSCOPE_OWNER/REPO]]
  update offline CHANNEL PUBKEY DIRECTORY
  update path NAME | update exec NAME [ARGS...]
  check CATALOG                               validate structure only
  plan CATALOG DEVICE ID [ID ...]             offline untrusted preview
  digest FILE                                 JSON bytes and SHA-256
  pack FILE OBJECTS [BASE]                    JSON artifact descriptor
  compose BASE_OR_DASH CHANNEL EXPIRES OUT PACKAGE [PACKAGE ...]
  sign CATALOG CHANNEL SEED_FILE SIG_OUT      sign exact bytes, print public key
  verify CATALOG CHANNEL PUBKEY SIG FLOOR     verify with trusted key and sequence floor
  renew CATALOG CHANNEL PUBKEY SIG FLOOR SHA256 EXPIRES OUT
  stage CATALOG CHANNEL PUBKEY SIG FLOOR ID OBJECTS NEW_DIR [BASE_DIR]

Key files: hex Ed25519, seed/public 32 bytes, signature 64 bytes.
stage reconstructs one signed component, never activates or executes it."#;
fn number(s: &str) -> Result<u64> {
    s.parse::<u64>().map_err(err)
}
pub fn run(refs: &[&str]) -> Result<()> {
    let now = timestamp();
    let catalog = |path: &str| -> Result<Catalog> {
        let c: Catalog = read_json(Path::new(path))?;
        c.validate()?;
        Ok(c)
    };
    let load = |path: &str| read(Path::new(path), 4 * 1024 * 1024);
    let small = |path: &str| read(Path::new(path), 256);
    match refs {
        ["check", c] => {
            let c = catalog(c)?;
            println!(
                "{} · sequence {} · {} packages · structure only",
                c.channel,
                c.sequence,
                c.packages.len()
            )
        }
        ["digest", f] => println!(
            "{}",
            serde_json::json!(release::describe(&read(Path::new(f), LIMIT)?))
        ),
        ["plan", c, d, ids @ ..] => {
            let d: Device = read_json(Path::new(d))?;
            let names = ids.iter().map(|id| id.to_string()).collect::<Vec<_>>();
            println!(
                "{}",
                serde_json::to_string_pretty(&catalog(c)?.plan(&d, &names)?).map_err(err)?
            )
        }
        ["pack", f, o, base @ ..] if base.len() <= 1 => {
            let spec = release::pack(Path::new(f), Path::new(o), base.first().map(Path::new))?;
            println!("{}", serde_json::to_string_pretty(&spec).map_err(err)?)
        }
        ["compose", base, ch, expires, out, files @ ..] => {
            let expires = number(expires)?;
            if expires <= now {
                return Err("expiry must be in the future".into());
            }
            let previous = if *base == "-" {
                None
            } else {
                Some(catalog(base)?)
            };
            let changed = files
                .iter()
                .map(|p| read_json(Path::new(p)))
                .collect::<Result<Vec<_>>>()?;
            let feed = Catalog::compose(previous, ch, expires, changed)?;
            let bytes = serde_json::to_vec_pretty(&feed).map_err(err)?;
            if bytes.len() > 4 * 1024 * 1024 {
                return Err("catalog exceeds 4 MiB".into());
            }
            write_new(Path::new(out), &bytes)?;
            println!("unsigned {} sequence {}", ch, feed.sequence);
        }
        ["sign", c, ch, seed, out] => {
            let (pk, sig) = release::sign(&load(c)?, &small(seed)?, ch, now)?;
            write_new(Path::new(out), sig.as_bytes())?;
            println!("{pk}")
        }
        ["verify", c, ch, key, sig, min] => {
            let c = release::verify(&load(c)?, &small(key)?, &small(sig)?, ch, now, number(min)?)?;
            println!("verified {} sequence {}", ch, c.sequence)
        }
        ["renew", c, ch, key, sig, min, hash, expiry, out] => {
            let raw = load(c)?;
            let expires = number(expiry)?;
            if release::describe(&raw).sha256 != *hash || number(min)? == 0 {
                return Err("expected the last published catalog digest and sequence".into());
            }
            // Publisher-only recovery: authenticate the pinned snapshot even after expiry.
            // Never stage its files or accept it into client state.
            let old = release::verify(&raw, &small(key)?, &small(sig)?, ch, 0, number(min)?)?;
            if expires <= now.max(old.expires) {
                return Err("renewal must extend the validity window".into());
            }
            let next = Catalog::compose(Some(old), ch, expires, vec![])?;
            write_new(
                Path::new(out),
                &serde_json::to_vec_pretty(&next).map_err(err)?,
            )?;
        }
        ["stage", c, ch, key, sig, min, id, dir, out, rest @ ..] if rest.len() <= 1 => {
            let c = release::verify(&load(c)?, &small(key)?, &small(sig)?, ch, now, number(min)?)?;
            let p = c.package(id)?;
            let dest = Path::new(out);
            if dest.exists() {
                return Err("destination already exists".into());
            }
            let parent = dest
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or(Path::new("."));
            let tmp = parent.join(format!(".staging-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir(&tmp).map_err(err)?;
            let assemble = || -> Result<()> {
                for f in &p.files {
                    let base = rest.first().map(|p| Path::new(p).join(&f.file));
                    let (bytes, mode) = release::restore(f, Path::new(dir), base.as_deref())?;
                    write_new(&tmp.join(&f.file), &bytes)?;
                    println!("{} {} {}", f.file, mode, bytes.len());
                }
                if dest.exists() {
                    return Err("destination already exists".into());
                }
                std::fs::rename(&tmp, dest).map_err(err)
            };
            if let Err(e) = assemble() {
                for file in &p.files {
                    let _ = std::fs::remove_file(tmp.join(&file.file));
                }
                let _ = std::fs::remove_dir(&tmp);
                return Err(e);
            }
        }
        _ => return Err(super::help()),
    }
    Ok(())
}
