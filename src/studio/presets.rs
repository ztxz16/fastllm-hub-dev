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
    previous: Option<String>,
}

pub(super) fn check_name(name: &str) -> Result<()> {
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
                previous,
            } = parse(params)?;
            let model = models
                .iter()
                .find(|m| m.id == id && m.is_text_target())
                .ok_or("未找到模型")?;
            check_name(&name)?;
            launch::validate(&options)?;
            model.check_activation(options["precision"].as_str())?;
            if let Some(previous) = previous {
                if previous != name && entries.iter().any(|e| e.id == id && e.name == name) {
                    return Err("该模型已有同名启动项，请更换名称。".into());
                }
                let existing = entries
                    .iter_mut()
                    .find(|e| e.id == id && e.name == previous)
                    .ok_or("启动项已更改或删除，请刷新。")?;
                existing.name = name;
                existing.options = options;
            } else if let Some(existing) = entries.iter_mut().find(|e| e.id == id && e.name == name)
            {
                if !replace {
                    return Err("该模型已有同名启动项，请更换名称。".into());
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
// Check the selected row before stopping any live engine. A client may
// have edited or deleted the preset since the planner was invoked.
pub(super) fn verify_launch(
    home: &Path,
    models: &[Model],
    id: &str,
    name: &str,
    options: &Value,
) -> Result<()> {
    let list = manage(home, models, "preset.list", json!({"id":id}))?;
    let same = list["presets"]
        .as_array()
        .unwrap()
        .iter()
        .any(|p| p["name"] == name && super::planner::same_options(&p["options"], options));
    if !same {
        return Err("启动项已变化，请刷新后重试。".into());
    }
    Ok(())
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
        let change =
            json!({"id":"fastq4","previous":"双并发","name":"工作","options":{"context":2048}});
        let updated = call("preset.save", change.clone()).unwrap();
        assert_eq!(
            updated["presets"],
            json!([{"id":"fastq4","name":"工作","options":{"context":2048}}])
        );
        assert!(call("preset.save", change).is_err());
        assert!(verify_launch(
            &home,
            &models,
            "fastq4",
            "工作",
            &json!({"context":2048,"gpu_mib":0})
        )
        .is_ok());
        assert!(verify_launch(&home, &models, "fastq4", "工作", &json!({"context":4096})).is_err());
        call("preset.delete", json!({"id":"fastq4","name":"工作"})).unwrap();
        assert_eq!(
            call("preset.list", json!({})).unwrap()["presets"],
            json!([])
        );
        fs::remove_dir_all(home).unwrap();
    }
}
