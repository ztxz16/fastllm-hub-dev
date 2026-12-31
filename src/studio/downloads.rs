//! Node-owned queue. Only long-lived hosts may resume unattended work.
use super::{
    err,
    models::{self, Model, Progress},
    parse, Id, Studio, Task,
};
use crate::catalog::Result;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    fs::{self, File},
    io::Write,
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread,
    time::Instant,
};

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Action {
    Download,
    Verify,
    Repair,
}
#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Status {
    Queued,
    Paused,
    Failed,
    Done,
    Cancelled,
}
#[derive(Clone, Serialize, Deserialize)]
struct Entry {
    id: String,
    fingerprint: String,
    action: Action,
    status: Status,
    error: Option<String>,
}
impl Entry {
    fn matches(&self, m: &Model) -> bool {
        self.id == m.id && !m.local() && self.fingerprint == m.fingerprint()
    }
}
#[derive(Default)]
pub(super) struct Queue {
    jobs: Vec<Entry>,
    owner: Option<File>,
    pub(super) active: Option<Task<(), Arc<Progress>>>,
    background: bool,
    fault: Option<String>,
    rate: Option<(Instant, u64, u64)>,
}
const RECORD: &str = "downloads-v1.json";
impl Queue {
    pub(super) fn await_download(&self, m: &Model) -> Result<bool> {
        if let Some(error) = &self.fault {
            return Err(error.clone());
        }
        match self
            .jobs
            .iter()
            .find(|j| j.matches(m) && j.action == Action::Download)
        {
            Some(j) if j.status == Status::Done => Ok(true),
            Some(j) if j.status == Status::Queued => Ok(false),
            Some(j) if j.status == Status::Failed => {
                Err(j.error.clone().unwrap_or_else(|| "下载失败".into()))
            }
            _ => Err("任务已暂停或取消，恢复下载时请重新确认自动启动。".into()),
        }
    }

    pub(super) fn snapshot(dir: &Path, models: &[Model]) -> Self {
        let mut q = Self::default();
        match Self::read(dir) {
            Ok(mut jobs) => {
                jobs.retain(|j| models.iter().any(|m| j.matches(m)));
                q.jobs = jobs;
            }
            Err(e) => q.fault = Some(e),
        }
        q
    }
    fn read(dir: &Path) -> Result<Vec<Entry>> {
        let p = dir.join(RECORD);
        if !p.try_exists().map_err(err)? {
            return Ok(Vec::new());
        }
        if p.is_symlink() || p.metadata().map_err(err)?.len() > 1024 * 1024 {
            return Err("下载队列记录无效".into());
        }
        let jobs: Vec<Entry> = serde_json::from_slice(&fs::read(p).map_err(err)?).map_err(err)?;
        let mut ids = std::collections::BTreeSet::new();
        if jobs.len() > 130 || jobs.iter().any(|j| !ids.insert(&j.id)) {
            return Err("下载队列有重复或过多任务".into());
        }
        Ok(jobs)
    }
    pub(super) fn own(&mut self, dir: &Path, models: &[Model]) -> Result<()> {
        if self.owner.is_none() {
            fs::create_dir_all(dir).map_err(err)?;
            let lock = File::options()
                .create(true)
                .truncate(false)
                .write(true)
                .read(true)
                .open(dir.join("downloads-v1.lock"))
                .map_err(err)?;
            lock.try_lock()
                .map_err(|_| "下载队列由另一个 Hub 进程管理，请在该进程中管理下载或将其关闭")?;
            self.jobs = Self::read(dir)?;
            self.jobs.retain(|j| models.iter().any(|m| j.matches(m)));
            self.owner = Some(lock);
        }
        if self.fault.is_some() {
            self.save(dir)?
        }
        Ok(())
    }
    fn save(&mut self, dir: &Path) -> Result<()> {
        let tmp = dir.join(format!(".download-{}", uuid::Uuid::new_v4()));
        let write = || -> Result<()> {
            let mut file = File::create_new(&tmp).map_err(err)?;
            file.write_all(&serde_json::to_vec(&self.jobs).map_err(err)?)
                .map_err(err)?;
            file.sync_all().map_err(err)?;
            drop(file);
            fs::rename(&tmp, dir.join(RECORD)).map_err(err)?;
            #[cfg(unix)]
            File::open(dir).and_then(|f| f.sync_all()).map_err(err)?;
            Ok(())
        };
        let result = write();
        self.fault = result
            .as_ref()
            .err()
            .map(|e| format!("保存下载队列失败 · {e}"));
        if result.is_err() {
            let _ = fs::remove_file(tmp);
        }
        result
    }
    fn change(&mut self, dir: &Path, op: impl FnOnce(&mut Vec<Entry>)) -> Result<()> {
        let old = self.jobs.clone();
        op(&mut self.jobs);
        if let Err(e) = self.save(dir) {
            self.jobs = old;
            return Err(e);
        }
        Ok(())
    }
    pub(super) fn busy(&self) -> bool {
        self.active.is_some() || self.jobs.iter().any(|j| j.status == Status::Queued)
    }
    pub(super) fn pending(&self, id: &str) -> bool {
        self.active.as_ref().is_some_and(|t| t.id == id)
            || self
                .jobs
                .iter()
                .any(|j| j.id == id && j.status == Status::Queued)
    }
    pub(super) fn reserved(
        &self,
        dir: &Path,
        models: &[Model],
        except: &str,
        disk: &Path,
        reuse: &models::Reuse,
    ) -> u64 {
        self.jobs
            .iter()
            .filter(|j| {
                j.id != except && j.action == Action::Download && j.status == Status::Queued
            })
            .filter_map(|j| models.iter().find(|m| m.id == j.id))
            .filter(|m| super::storage::same_volume(m.base(dir), disk))
            .map(|m| reuse.needed(dir, m))
            .sum()
    }
    pub(super) fn forget(&mut self, dir: &Path, models: &[Model], id: &str) -> Result<()> {
        self.own(dir, models)?;
        self.change(dir, |jobs| jobs.retain(|j| j.id != id))
    }
    #[cfg(feature = "release-tools")]
    pub(super) fn refresh(&mut self, dir: &Path, models: &[Model]) -> Result<()> {
        if self.owner.is_some() {
            self.change(dir, |jobs| {
                jobs.retain(|j| models.iter().any(|m| j.matches(m)))
            })?
        }
        Ok(())
    }
    fn running(&self, id: &str) -> bool {
        self.active.as_ref().is_some_and(|t| t.id == id)
    }
    pub(super) fn describe(&self, list: &mut [Value]) -> Value {
        let mut order = 0;
        let mut reserved = 0u64;
        for job in &self.jobs {
            let Some(item) = list
                .iter_mut()
                .find(|m| m["id"] == job.id && m["local"] != true)
            else {
                continue;
            };
            if job.status == Status::Cancelled {
                if item["status"] == "paused" {
                    item["status"] = json!("available");
                }
                continue;
            }
            let mut status = json!(job.status);
            let mut current = None;
            let mut checked = 0;
            let mut count = 0;
            let mut speed = 0;
            let mut position = None;
            if let Some(task) = self.active.as_ref().filter(|t| t.id == job.id) {
                let p = &task.progress;
                checked = p.checked.load(Ordering::Relaxed);
                count = p.files.load(Ordering::Relaxed);
                current = Some(p.current.lock().unwrap().clone());
                let fetching = p.transferring.load(Ordering::Relaxed) > 0;
                if fetching {
                    speed = self.rate.map_or(0, |v| v.2);
                }
                status = json!(if task.cancelled() {
                    "pausing"
                } else if fetching || (job.action == Action::Download && count == 0 && checked == 0)
                {
                    "downloading"
                } else {
                    "verifying"
                });
            } else if job.status == Status::Queued {
                order += 1;
                position = Some(order);
            } else if job.status == Status::Done && item["status"] != "installed" {
                continue;
            }
            if job.status == Status::Queued && job.action == Action::Download {
                let linked = item["storage"]
                    .as_str()
                    .and_then(|id| item["reuse"]["links"][id].as_u64())
                    .unwrap_or_default();
                reserved += item["size"]
                    .as_u64()
                    .unwrap_or_default()
                    .saturating_sub(item["bytes"].as_u64().unwrap_or_default())
                    .saturating_sub(linked);
            }
            if job.status == Status::Queued
                || self.running(&job.id)
                || (job.action == Action::Download
                    && job.status != Status::Done
                    && item["status"] != "installed")
            {
                item["status"] = status.clone();
                item["verified"] = json!(false);
                item["error"] = Value::Null;
            }
            item["speed"] = json!(speed);
            if let Some(e) = &job.error {
                item["error"] = json!(e);
            }
            item["task"] = json!({"action":job.action,"status":status,"position":position,"checked":checked,"files":count,"current":current});
        }
        json!({"reserved":reserved,"error":self.fault,"background":self.background})
    }
}
impl Studio {
    /// Called only by the listening node or standalone desktop, never by a read-only CLI command.
    pub fn enable_downloads(&mut self) {
        self.downloads.background = true;
        if self.dir.join(RECORD).exists() {
            if let Err(e) = self.downloads.own(&self.dir, &self.models) {
                self.downloads.jobs.clear();
                self.downloads.fault = Some(e);
                return;
            }
            self.poll_downloads()
        }
    }

    pub fn poll_downloads(&mut self) {
        #[cfg(feature = "release-tools")]
        self.poll_update();
        let q = &mut self.downloads;
        if let Some(t) = &q.active {
            if !t.handle.is_finished() {
                if let Some((time, bytes, rate)) = q.rate {
                    let dt = time.elapsed().as_secs_f64();
                    if dt >= 0.5 {
                        if let Some(m) = self.models.iter().find(|m| m.id == t.id) {
                            let n = m
                                .progress(&self.dir)
                                .saturating_sub(t.progress.reused.load(Ordering::Relaxed));
                            let sample = (n.saturating_sub(bytes) as f64 / dt) as u64;
                            q.rate = Some((
                                Instant::now(),
                                n,
                                if rate == 0 {
                                    sample
                                } else {
                                    (sample + rate * 2) / 3
                                },
                            ));
                        }
                    }
                }
                return;
            }
            let t = q.active.take().unwrap();
            let id = t.id.clone();
            let cancelled = t.cancelled();
            let result = t.finish();
            let Some(entry) = q.jobs.iter_mut().find(|j| j.id == id) else {
                q.fault = Some("任务与模型清单不一致，请重新加载节点".into());
                return;
            };
            match result {
                Ok(()) => {
                    self.failed_checks.remove(&id);
                    self.verified.insert(id);
                    entry.status = Status::Done;
                    entry.error = None;
                }
                Err(_) if cancelled => entry.status = Status::Paused,
                Err(e) => {
                    if entry.action != Action::Download {
                        self.failed_checks.insert(id, e.clone());
                    }
                    entry.status = Status::Failed;
                    entry.error = Some(e);
                }
            }
            self.planner.invalidate();
            self.preflight = Default::default();
            if q.save(&self.dir).is_err() {
                return;
            }
        }
        if !q.background || q.owner.is_none() || q.fault.is_some() {
            return;
        }
        #[cfg(feature = "release-tools")]
        if self.updates.task.is_some() {
            return;
        }
        self.start_next(None)
    }
    fn start_next(&mut self, only: Option<&str>) {
        let q = &mut self.downloads;
        if q.active.is_some() {
            return;
        }
        while let Some(j) = q
            .jobs
            .iter_mut()
            .find(|j| j.status == Status::Queued && only.is_none_or(|id| id == j.id))
        {
            let model = self.models.iter().find(|m| j.matches(m)).cloned();
            let id = j.id.clone();
            let action = j.action;
            if let Some(m) = model.filter(|_| {
                !self.engine.as_ref().is_some_and(|e| e.launch.id == id)
                    && !self.loading.as_ref().is_some_and(|t| t.id == id)
            }) {
                if action != Action::Download || !m.installed(&m.path(&self.dir)) {
                    let dir = self.dir.clone();
                    self.verified.remove(&id);
                    let cancel = Arc::new(AtomicBool::new(false));
                    let progress = Arc::new(Progress {
                        reuse: models::Reuse::index(&dir, &self.models).for_target(&m.id),
                        ..Progress::default()
                    });
                    let (p, c) = (progress.clone(), cancel.clone());
                    q.rate = Some((Instant::now(), m.progress(&dir), 0));
                    q.active = Some(Task {
                        #[cfg(feature = "release-tools")]
                        program: None,
                        id,
                        cancel,
                        progress,
                        started: Instant::now(),
                        handle: thread::spawn(move || match action {
                            Action::Download => m.transfer(&dir, &c, &p),
                            _ => m.verify(&dir, &c, &p, action == Action::Repair),
                        }),
                    });
                    return;
                }
                j.status = Status::Done;
            } else {
                j.status = Status::Failed;
                j.error = Some("模型正在使用或版本已变更，请重新确认".into());
            }
            if q.save(&self.dir).is_err() {
                return;
            }
        }
    }

    /// A guided installation checks both volumes before touching the release
    /// slot and repeats admission immediately before queuing the weights.
    pub(super) fn admit(
        &mut self,
        id: &str,
        revision: &str,
        location: Option<&str>,
        draft_revision: Option<&str>,
        preview_space: Option<u64>,
    ) -> Result<()> {
        let dir = &self.dir;
        self.downloads.own(dir, &self.models)?;
        if let Some(bytes) = preview_space {
            if models::free_space(&self.home).is_some_and(|free| free < bytes) {
                return Err("节点系统盘空间不足，无法安装引擎和依赖。".into());
            }
        }
        let main = self
            .models
            .iter()
            .find(|m| m.id == id)
            .ok_or("未找到模型")?;
        let mut requested = vec![(main, revision)];
        if let Some(rev) = draft_revision {
            let d = self
                .models
                .iter()
                .find(|m| Some(m.id.as_str()) == main.draft_id())
                .ok_or("该模型不支持外置草稿")?;
            requested.push((d, rev));
        }
        let mut choices = vec![];
        let mut changes = vec![];
        let mut claims: Vec<(&Path, u64)> = vec![];
        let reuse = models::Reuse::index(dir, &self.models);
        for (m, rev) in requested {
            if !self.visible_model(m) {
                return Err("该版本已从模型库下架，请选择其他版本或导入本地权重。".into());
            }
            if m.local() || m.revision != rev {
                return Err("模型版本已变更或属于只读目录".into());
            }
            if self.downloads.pending(&m.id) {
                if !self.downloads.jobs.iter().any(|j| {
                    j.id == m.id && j.status == Status::Queued && j.action == Action::Download
                }) {
                    return Err("模型正在执行其他任务".into());
                }
                if location.is_some_and(|v| m.id == id && v != self.storage.location(m, dir)) {
                    return Err("任务已在其他目录排队".into());
                }
                continue;
            }
            // An incoming location is a check on the preview, never a routing override.
            // Resume pinned files in place, including a draft queued with an older main model.
            let storage = self.storage.location(m, dir);
            if m.id == id && location.is_some_and(|v| v != storage) {
                return Err("模型库文件夹已变化，请重新确认下载位置。续传使用原目录。".into());
            }
            let root = self.storage.root(dir, storage)?;
            if !root.is_dir()
                || (storage != super::storage::PRIMARY && super::storage::canonical(root)? != root)
            {
                return Err("存储位置已离线或已变更".into());
            }
            let mut target = m.clone();
            target.root = (storage != super::storage::PRIMARY).then(|| root.to_owned());
            let path = target.path(dir);
            if path.try_exists().map_err(err)? || path.is_symlink() {
                if m.is_draft() && m.id != id && m.installed(&path) {
                    continue;
                }
                return Err("目标目录已存在，已保留原有文件，请检查或导入".into());
            }
            if self.in_use(&m.id) && !m.is_draft() {
                return Err("请先停止正在运行的模型".into());
            }
            if target.staged(dir).is_symlink() {
                return Err("临时目录不能是符号链接".into());
            }
            let pending = reuse.needed(dir, &target);
            let extra: u64 = claims
                .iter()
                .filter(|(d, _)| super::storage::same_volume(root, d))
                .map(|(_, s)| s)
                .sum();
            let need = pending
                .saturating_add(extra)
                .saturating_add(
                    preview_space
                        .filter(|_| super::storage::same_volume(root, &self.home))
                        .unwrap_or_default(),
                )
                .saturating_add(
                    self.downloads
                        .reserved(dir, &self.models, &m.id, root, &reuse),
                );
            if models::free_space(root).is_some_and(|n| n < need) {
                return Err("扣除其他任务预留后磁盘空间不足".into());
            }
            claims.push((root, pending));
            choices.push((m.id.clone(), storage.to_owned()));
            changes.push(Entry {
                id: m.id.clone(),
                fingerprint: target.fingerprint(),
                action: Action::Download,
                status: Status::Queued,
                error: None,
            });
        }
        if preview_space.is_some() {
            return Ok(());
        }
        if !changes.is_empty() {
            let previous: Vec<_> = choices
                .iter()
                .map(|(id, _)| id.clone())
                .filter(|id| !self.storage.pinned(id))
                .collect();
            self.storage.pin(dir, &mut self.models, &choices)?;
            if let Err(e) = self.downloads.change(dir, |jobs| {
                jobs.retain(|j| !changes.iter().any(|c| c.id == j.id));
                jobs.extend(changes);
            }) {
                for id in previous {
                    self.storage.unpin(dir, &id)?;
                    if let Some(m) = self.models.iter_mut().find(|m| m.id == id) {
                        m.root = None;
                    }
                }
                return Err(e);
            }
            for (key, _) in choices {
                self.verified.remove(&key);
            }
        }
        self.start_next((!self.downloads.background).then_some(id));
        Ok(())
    }

    pub(super) fn manage_download(&mut self, method: &str, params: Value) -> Result<()> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Confirm {
            id: String,
            revision: String,
        }
        if method == "model.install" || method == "model.download" {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Install {
                id: String,
                revision: String,
                storage: Option<String>,
                draft_revision: Option<String>,
            }
            let p = if method == "model.download" {
                let id = parse::<Id>(params)?.id;
                let m = self.models.iter().find(|m| m.id == id).ok_or("未知模型")?;
                Install {
                    id,
                    revision: m.revision.clone(),
                    storage: None,
                    draft_revision: None,
                }
            } else {
                parse::<Install>(params)?
            };
            return self.admit(
                &p.id,
                &p.revision,
                p.storage.as_deref(),
                p.draft_revision.as_deref(),
                None,
            );
        }
        let (id, revision) = if method == "model.repair" {
            let p = parse::<Confirm>(params)?;
            (p.id, Some(p.revision))
        } else {
            (parse::<Id>(params)?.id, None)
        };
        let m = self
            .models
            .iter()
            .find(|m| {
                m.id == id && !m.local() && revision.as_ref().is_none_or(|r| r == &m.revision)
            })
            .ok_or("未找到对应的模型快照，外部目录只读")?;
        if self.in_use(&id)
            && !(m.is_draft()
                && !m.path(&self.dir).exists()
                && matches!(
                    method,
                    "model.pause" | "model.cancel" | "model.resume" | "model.prioritize"
                ))
        {
            return Err("请先停止正在使用此模型的引擎".into());
        }
        let q = &mut self.downloads;
        let dir = &self.dir;
        q.own(dir, &self.models)?;
        let job = q.jobs.iter().find(|j| j.id == id);
        if method == "model.pause" {
            if !q.pending(&id) {
                return Err("该任务已结束".into());
            }
            q.change(dir, |jobs| {
                jobs.iter_mut().find(|j| j.id == id).unwrap().status = Status::Paused
            })?;
            if let Some(t) = q.active.as_ref().filter(|t| t.id == id) {
                t.stop()
            }
            return Ok(());
        }
        if method == "model.prioritize" {
            if !q.pending(&id) || q.running(&id) {
                return Err("只有排队中的任务可以调整顺序".into());
            }
            return q.change(dir, |jobs| {
                let i = jobs.iter().position(|j| j.id == id).unwrap();
                let j = jobs.remove(i);
                jobs.insert(0, j);
            });
        }
        if method == "model.cancel" {
            if q.running(&id) {
                return Err("请先暂停当前任务".into());
            }
            if job.is_some_and(|j| j.action == Action::Download && j.status != Status::Done)
                && m.progress(dir) > 0
            {
                return q.change(dir, |jobs| {
                    if let Some(j) = jobs.iter_mut().find(|j| j.id == id) {
                        j.status = Status::Cancelled;
                        j.error = None;
                    }
                });
            }
            q.forget(dir, &self.models, &id)?;
            if !m.path(dir).exists() && m.progress(dir) == 0 && m.base(dir).is_dir() {
                self.storage.unpin(dir, &id)?;
                if let Some(m) = self.models.iter_mut().find(|m| m.id == id) {
                    m.root = None;
                }
            }
            return Ok(());
        }
        let action = match method {
            "model.repair" => Action::Repair,
            "model.verify" => Action::Verify,
            "model.resume" => {
                job.filter(|j| matches!(j.status, Status::Paused | Status::Failed))
                    .ok_or("没有可恢复的任务")?
                    .action
            }
            _ => return Err("不支持的任务".into()),
        };
        if q.pending(&id) {
            if job.is_none_or(|j| j.action != action || j.status == Status::Paused) {
                return Err("该模型已有其他任务，请稍后再试".into());
            }
            if !q.background {
                self.start_next(Some(&id))
            }
            return Ok(());
        }
        let path = m.path(dir);
        match action {
            Action::Download => return self.admit(&id, &m.revision.clone(), None, None, None),
            Action::Verify if !m.complete(&path) => return Err("模型不完整，请先修复".into()),
            Action::Repair if !m.managed(dir) => return Err("仅能修复 Hub 管理的模型".into()),
            _ => {}
        }
        q.change(dir, |jobs| {
            jobs.retain(|j| j.id != id);
            jobs.push(Entry {
                id: id.clone(),
                fingerprint: m.fingerprint(),
                action,
                status: Status::Queued,
                error: None,
            });
        })?;
        self.verified.remove(&id);
        let foreground = !q.background;
        self.start_next(foreground.then_some(id.as_str()));
        Ok(())
    }
}
