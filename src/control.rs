//! The release planner and simulated tool actions. Real inference lives in studio.
use crate::{
    catalog::{Catalog, Device, Result},
    PROTOCOL,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::time::{SystemTime, UNIX_EPOCH};
use uuid::Uuid;

pub const MAX_REQUEST: usize = 64 * 1024;
pub const MAX_CHAT_REQUEST: usize = 1024 * 1024;
// Two bounded JPEG keyframes or one PNG. Ordinary RPCs retain their original size limit.
pub const MAX_WORKBENCH_REQUEST: usize = 9 * 1024 * 1024;
pub fn timestamp() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub version: u32,
    pub request_id: String,
    pub method: String,
    pub params: Value,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PlanParams {
    device: Device,
    selected: Vec<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Submit {
    key: String,
    action: Action,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Decide {
    job_id: String,
    approval_id: String,
    allow: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct JobRef {
    job_id: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Cursor {
    after: u64,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    AgentDraft,
    CuaClick,
}
impl Action {
    fn preview(self) -> Value {
        match self {
            Self::AgentDraft => {
                json!({"provider":"agent","scope":"workspace.propose_write","target":"demo/summary.md","detail":"新增一份推理性能摘要草稿","risk":"write"})
            }
            Self::CuaClick => {
                json!({"provider":"cua","scope":"computer.propose_click","target":"demo://canvas/export","detail":"单击示例画布的「导出」按钮","risk":"input"})
            }
        }
    }
}
#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Status {
    Waiting,
    Simulated,
    Rejected,
    Cancelled,
    Expired,
}
#[derive(Serialize, Clone)]
struct Job {
    job_id: String,
    key: String,
    action: Action,
    preview: Value,
    approval_id: String,
    expires: u64,
    status: Status,
    simulation: bool,
}
#[derive(Serialize)]
struct Event {
    seq: u64,
    at: u64,
    job_id: String,
    status: Status,
}
fn new_id() -> String {
    Uuid::new_v4().to_string()
}
fn parse<T: serde::de::DeserializeOwned>(v: Value) -> Result<T> {
    serde_json::from_value(v).map_err(|e| e.to_string())
}

pub struct Service {
    catalog: Catalog,
    devices: [Device; 2],
    jobs: Vec<Job>,
    events: Vec<Event>,
}
impl Service {
    pub fn fixture() -> Result<Self> {
        let catalog: Catalog = serde_json::from_str(include_str!("../examples/catalog.json"))
            .map_err(|e| e.to_string())?;
        catalog.validate()?;
        if catalog.channel != "fixture" {
            return Err("expected fixture catalog".into());
        }
        Ok(Self {
            catalog,
            devices: [
                serde_json::from_str(include_str!("../examples/device.json"))
                    .map_err(|e| e.to_string())?,
                serde_json::from_str(include_str!("../examples/device-sm75.json"))
                    .map_err(|e| e.to_string())?,
            ],
            jobs: vec![],
            events: vec![],
        })
    }
    fn update(&mut self, index: usize, status: Status, now: u64) -> Value {
        let job = &mut self.jobs[index];
        job.status = status;
        self.events.push(Event {
            seq: self.events.len() as u64 + 1,
            at: now,
            job_id: job.job_id.clone(),
            status,
        });
        json!(job)
    }
    fn active(&self, id: &str) -> Result<usize> {
        let index = self
            .jobs
            .iter()
            .position(|j| j.job_id == id)
            .ok_or("unknown_job")?;
        if self.jobs[index].status != Status::Waiting {
            return Err("job_final".into());
        }
        Ok(index)
    }
    pub fn call(&mut self, req: Request, now: u64) -> Result<Value> {
        if req.version != PROTOCOL {
            return Err("unsupported_protocol".into());
        }
        if !crate::catalog::token(&req.request_id) {
            return Err("invalid_request_id".into());
        }
        if !req.params.is_object() {
            return Err("invalid_params".into());
        }
        if matches!(
            req.method.as_str(),
            "hello" | "catalog.inspect" | "job.list"
        ) && req.params != json!({})
        {
            return Err("invalid_params".into());
        }
        for i in 0..self.jobs.len() {
            if self.jobs[i].status == Status::Waiting && now >= self.jobs[i].expires {
                self.update(i, Status::Expired, now);
            }
        }
        match req.method.as_str() {
            "hello" => Ok(
                json!({"version":PROTOCOL,"mode":"fixture","live_execution":false,
                "capabilities":["catalog.inspect","update.plan","job.submit","job.list","approval.decide","job.cancel","events.list"],
                "providers":[{"id":"agent","action":"agent_draft","api":1,"simulation":true},{"id":"cua","action":"cua_click","api":1,"simulation":true}]}),
            ),
            "catalog.inspect" => Ok(json!({"catalog":self.catalog,"devices":self.devices})),
            "update.plan" => {
                let p: PlanParams = parse(req.params)?;
                Ok(json!(self.catalog.plan(&p.device, &p.selected)?))
            }
            "job.list" => Ok(json!(self.jobs)),
            "job.submit" => {
                let p: Submit = parse(req.params)?;
                if !crate::catalog::token(&p.key) {
                    return Err("invalid_key".into());
                }
                if let Some(job) = self.jobs.iter().find(|j| j.key == p.key) {
                    if p.action != job.action {
                        return Err("key_conflict".into());
                    }
                    return Ok(json!(job));
                }
                if self.jobs.len() >= 256 {
                    return Err("fixture_capacity".into());
                }
                let idx = self.jobs.len();
                self.jobs.push(Job {
                    job_id: new_id(),
                    key: p.key,
                    action: p.action,
                    approval_id: new_id(),
                    expires: now + 300,
                    status: Status::Waiting,
                    simulation: true,
                    preview: p.action.preview(),
                });
                Ok(self.update(idx, Status::Waiting, now))
            }
            "job.cancel" => {
                let p: JobRef = parse(req.params)?;
                let i = self.active(&p.job_id)?;
                Ok(self.update(i, Status::Cancelled, now))
            }
            "approval.decide" => {
                let p: Decide = parse(req.params)?;
                let i = self.active(&p.job_id)?;
                if self.jobs[i].approval_id != p.approval_id {
                    return Err("approval_mismatch".into());
                }
                Ok(self.update(
                    i,
                    if p.allow {
                        Status::Simulated
                    } else {
                        Status::Rejected
                    },
                    now,
                ))
            }
            "events.list" => {
                let p: Cursor = parse(req.params)?;
                if p.after > self.events.len() as u64 {
                    return Err("cursor_reset".into());
                }
                Ok(json!({"cursor":self.events.len(),"events":&self.events[p.after as usize..]}))
            }
            _ => Err("unsupported_method".into()),
        }
    }
    pub fn reply(&mut self, req: Request) -> Value {
        let id = req.request_id.clone();
        match self.call(req, timestamp()) {
            Ok(data) => json!({"version":PROTOCOL,"request_id":id,"result":data}),
            Err(reason) => json!({"version":PROTOCOL,"request_id":id,"error":reason}),
        }
    }
}
