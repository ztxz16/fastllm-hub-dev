//! Per-node model presets, shared by desktop, browser and CLI.
use super::{err, launch, parse, Model};
use crate::catalog::Result;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    fs::{self, File},
    io::Write,
    path::Path,
};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Preset {
    id: String,
    name: String,
    options: Value,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct List {
    id: Option<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Key {
    id: String,
    name: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Save {
    id: String,
    name: String,
    options: Value,
    #[serde(default)]
    replace: bool,
}

fn check(models: &[Model], id: &str, name: &str) -> Result<()> {
    if !models.iter().any(|m| m.id == id && !m.is_draft()) {
        return Err("未找到模型".into());
    }
    if name.is_empty()
        || name.trim() != name
        || name.chars().count() > 64
        || name.chars().any(char::is_control)
    {
        return Err("预设名应为 1 到 64 个字符，首尾不能有空格".into());
    }
    Ok(())
}

pub(super) fn manage(home: &Path, models: &[Model], method: &str, params: Value) -> Result<Value> {
    let path = home.join("presets-v1.json");
    fs::create_dir_all(home).map_err(err)?;
    // The embedded desktop process and external server can have the same data root.
    let lock = File::create(home.join("presets-v1.lock")).map_err(err)?;
    lock.lock().map_err(err)?;
    let mut entries: Vec<Preset> = match fs::read(&path) {
        Ok(raw) => serde_json::from_slice(&raw).map_err(err)?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(e) => return Err(err(e)),
    };
    let id = match method {
        "preset.list" => parse::<List>(params)?.id,
        "preset.save" => {
            let Save {
                id,
                name,
                options,
                replace,
            } = parse(params)?;
            check(models, &id, &name)?;
            launch::validate(&options)?;
            if let Some(existing) = entries.iter_mut().find(|e| e.id == id && e.name == name) {
                if !replace {
                    return Err("预设已存在，请更换名称或明确覆盖".into());
                }
                existing.options = options;
            } else {
                if entries.len() >= 512 {
                    return Err("节点预设已满".into());
                }
                entries.push(Preset {
                    id: id.clone(),
                    name,
                    options,
                });
            }
            Some(id)
        }
        "preset.delete" => {
            let Key { id, name } = parse(params)?;
            let i = entries
                .iter()
                .position(|e| e.id == id && e.name == name)
                .ok_or("预设不存在")?;
            entries.remove(i);
            Some(id)
        }
        _ => return Err("不支持的预设操作".into()),
    };
    if method != "preset.list" {
        let temp = path.with_extension("tmp");
        let mut f = File::create(&temp).map_err(err)?;
        f.write_all(&serde_json::to_vec_pretty(&entries).map_err(err)?)
            .map_err(err)?;
        f.sync_all().map_err(err)?;
        drop(f);
        fs::rename(temp, path).map_err(err)?;
    }
    entries.retain(|p| id.as_ref().is_none_or(|id| p.id == *id));
    Ok(json!({"presets":entries}))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shared_and_validated() {
        let home = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let models = Model::catalog(&home).unwrap();
        let call = |method, params| manage(&home, &models, method, params);
        let mut a = json!({"id":"fastq4","name":"双并发","options":{"concurrency":2}});
        call("preset.save", a.clone()).unwrap();
        assert!(call("preset.save", a.clone()).is_err());
        a["replace"] = json!(true);
        a["options"] = json!({"args":["--port"]});
        assert!(call("preset.save", a.clone()).is_err());
        a["options"] = json!({"context":131072});
        call("preset.save", a).unwrap();
        assert_eq!(
            call("preset.list", json!({})).unwrap()["presets"][0]["options"],
            json!({"context":131072})
        );
        assert_eq!(
            call("preset.list", json!({"id":"fastq4-fp8"})).unwrap()["presets"],
            json!([])
        );
        call("preset.delete", json!({"id":"fastq4","name":"双并发"})).unwrap();
        assert_eq!(
            call("preset.list", json!({})).unwrap()["presets"],
            json!([])
        );
        fs::remove_dir_all(home).unwrap();
    }
}
