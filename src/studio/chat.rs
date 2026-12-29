use super::{
    engine::{self, Engine, Generate, Output},
    gateway::{Permit, Slot},
    metrics::Shared,
};
use crate::catalog::Result;
use serde_json::{json, Value};
use std::{
    collections::VecDeque,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Condvar, Mutex,
    },
    thread,
    time::{Duration, Instant},
};

#[derive(Default)]
pub(super) struct Progress {
    pub output: Mutex<Output>,
    pub cancelled: AtomicBool,
    pub changed: Condvar,
    subscribed: AtomicBool,
}

struct Job {
    key: String,
    source: &'static str,
    instance: uuid::Uuid,
    pending: Option<Generate>,
    progress: Arc<Progress>,
}

impl Job {
    fn stop(&mut self) {
        self.pending = None;
        let mut out = self.progress.output.lock().unwrap();
        if !out.done {
            self.progress.cancelled.store(true, Ordering::Relaxed);
            out.queued = false;
            out.done = true;
            out.finish = "cancelled".into();
            self.progress.changed.notify_one();
        }
    }

    fn start(&mut self, engine: &Engine, permit: Permit, history: Shared) {
        let request = self.pending.take().unwrap();
        let progress = self.progress.clone();
        progress.output.lock().unwrap().queued = false;
        progress.changed.notify_one();
        let port = engine.endpoint.port;
        let context = engine.launch.context;
        let source = self.source;
        thread::spawn(move || {
            if progress.cancelled.load(Ordering::Relaxed) {
                return;
            }
            let started = Instant::now();
            let model = request.id.clone();
            let result = engine::stream(request, port, &progress, started);
            let mut out = progress.output.lock().unwrap();
            if !out.done {
                out.elapsed = started.elapsed().as_millis() as u64;
                out.error = result.err();
                out.done = true;
            }
            drop(permit);
            progress.changed.notify_one();
            let sample = out.clone();
            drop(out);
            history
                .lock()
                .unwrap()
                .record(model, source.into(), context, &sample);
        });
    }
}

#[derive(Default)]
pub(super) struct Chats(VecDeque<Job>);

impl Chats {
    pub fn submit(
        &mut self,
        request: Generate,
        engine: &Engine,
        slot: &Slot,
        history: &Shared,
        bench: bool,
    ) -> Result<String> {
        if self
            .0
            .iter()
            .any(|j| (bench || j.source == "benchmark") && !j.progress.output.lock().unwrap().done)
        {
            return Err("测速需要独占模型，请等待当前任务完成".into());
        }
        if self.0.iter().filter(|j| j.pending.is_some()).count() >= 16 {
            return Err("等待中的对话较多，请稍后再试".into());
        }
        let permit = if self.pending() { None } else { slot.acquire() };
        if bench && permit.is_none() {
            return Err("模型忙，请稍后重试".into());
        }
        // Retain a bounded number of finished snapshots for reconnects and
        // legacy chat.read consumers. Never evict a running or queued job.
        let mut retained = 0;
        self.0.retain(|j| {
            if !j.progress.output.lock().unwrap().done {
                return true;
            }
            retained += 1;
            retained <= 32
        });
        let mut job = Job {
            key: uuid::Uuid::new_v4().to_string(),
            source: if bench { "benchmark" } else { "chat" },
            instance: engine.instance,
            pending: Some(request),
            progress: Arc::default(),
        };
        if let Some(permit) = permit {
            job.start(engine, permit, history.clone());
        } else {
            job.progress.output.lock().unwrap().queued = true;
        }
        let key = job.key.clone();
        self.0.push_front(job);
        Ok(key)
    }

    pub fn dispatch(&mut self, engine: Option<&Engine>, slot: &Slot, history: &Shared) {
        for job in self.0.iter_mut().rev().filter(|j| j.pending.is_some()) {
            let Some(engine) = engine.filter(|e| e.instance == job.instance) else {
                job.stop();
                continue;
            };
            let Some(permit) = slot.acquire() else { break };
            job.start(engine, permit, history.clone());
        }
    }

    pub fn pending(&self) -> bool {
        self.0.iter().any(|j| j.pending.is_some())
    }

    pub fn phase(&self) -> Option<(&'static str, &'static str)> {
        self.0
            .iter()
            .filter_map(|job| {
                let out = job.progress.output.lock().unwrap();
                (!out.done && !out.queued).then_some((
                    if out.first_us == 0 {
                        "prefill"
                    } else {
                        "decode"
                    },
                    job.source,
                ))
            })
            .max_by_key(|(phase, _)| *phase == "decode")
    }

    pub fn read(&mut self, id: &str, cancel: bool) -> Result<Value> {
        let job = self
            .0
            .iter_mut()
            .find(|j| j.key == id)
            .ok_or("生成会话已经结束")?;
        if cancel {
            job.stop();
        }
        Ok(json!(&*job.progress.output.lock().unwrap()))
    }

    pub fn subscribe(&self, id: &str) -> Result<ChatStream> {
        let job = self
            .0
            .iter()
            .find(|j| j.key == id)
            .ok_or("生成会话已经结束")?;
        if job.progress.subscribed.swap(true, Ordering::AcqRel) {
            return Err("对话已连接".into());
        }
        Ok(ChatStream(job.progress.clone()))
    }
}

impl Drop for Chats {
    fn drop(&mut self) {
        for job in &mut self.0 {
            job.stop();
        }
    }
}

/// One consumer per job. Keep byte offsets on the Rust side so UTF-8
/// boundaries always match the engine's complete JSON strings.
pub struct ChatStream(Arc<Progress>);

impl Drop for ChatStream {
    fn drop(&mut self) {
        self.0.subscribed.store(false, Ordering::Release);
    }
}

impl ChatStream {
    pub fn forward(&self, mut send: impl FnMut(Value) -> bool) {
        let (mut text, mut reasoning, mut queued) = (0, 0, None);
        loop {
            let out = self.0.output.lock().unwrap();
            let (out, _) = self
                .0
                .changed
                .wait_timeout_while(out, Duration::from_secs(10), |o| {
                    !o.done
                        && Some(o.queued) == queued
                        && o.text.len() == text
                        && o.reasoning.len() == reasoning
                })
                .unwrap();
            if out.done {
                let final_frame = json!(&*out);
                drop(out);
                send(final_frame);
                return;
            }
            let delta = json!({"text": &out.text[text..], "reasoning": &out.reasoning[reasoning..],
                               "queued":out.queued, "done":false});
            (text, reasoning, queued) = (out.text.len(), out.reasoning.len(), Some(out.queued));
            drop(out);
            if !send(delta) {
                return;
            }
        }
    }
}
