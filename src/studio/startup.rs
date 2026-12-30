//! Sample in the launch worker. Never expose engine log text to a client.
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    process::Child,
};

#[derive(Default, PartialEq, Eq, PartialOrd, Ord, Clone, Copy, serde::Serialize, Debug)]
#[serde(rename_all = "snake_case")]
enum Stage {
    #[default]
    Preparing,
    Weights,
    Experts,
    Warmup,
    Checking,
}

#[derive(Default)]
pub(super) struct Progress {
    expected: u64,
    last_activity: u64,
    log_bytes: u64,
    read_bytes: u64,
    stage: Stage,
    percent: Option<u8>,
    timed_out: bool,
}

impl Progress {
    pub fn new(model: u64, mapped: u64) -> Self {
        Self {
            expected: model.saturating_sub(mapped),
            ..Self::default()
        }
    }
    pub fn view(&self) -> serde_json::Value {
        // Includes reads unrelated to weights. Once the ratio ceases to be
        // useful (rereads, mmap, graph capture), show activity only.
        let read_percent = (self.stage == Stage::Weights
            && self.percent.is_none()
            && self.read_bytes > 0
            && self.read_bytes < self.expected)
            .then(|| (self.read_bytes as u128 * 100 / self.expected as u128) as u8);
        serde_json::json!({
            "stage": self.stage,
            "stage_percent": self.percent,
            "read_percent": read_percent,
            "read_bytes": self.read_bytes,
            "expected_read_bytes": self.expected,
        })
    }
    fn advance(&mut self, stage: Stage, percent: Option<u8>) {
        if stage > self.stage {
            self.stage = stage;
            self.percent = percent;
        } else if self.stage == stage {
            self.percent = self.percent.max(percent);
        }
    }
    pub fn checking(&mut self) {
        self.advance(Stage::Checking, None);
    }
    pub fn restart(&mut self, elapsed: u64) {
        *self = Self {
            expected: self.expected,
            last_activity: elapsed,
            ..Self::default()
        };
    }
    pub fn observe(&mut self, kind: &str, lines: &[u8]) {
        for raw in lines.split(|b| matches!(b, b'\r' | b'\n')) {
            let Ok(line) = std::str::from_utf8(raw) else {
                continue;
            };
            let line = line.trim();
            let percent = |s: &str| {
                s.strip_suffix('%')?
                    .parse::<u8>()
                    .ok()
                    .filter(|&v| v <= 100)
            };
            match kind {
                "fastq4" => {
                    if let Some(s) = line.strip_prefix("[fastq4] AutoWarmup NUMA MoE: ") {
                        self.advance(Stage::Experts, percent(s));
                    } else if line.starts_with("Warmup Qwen4-Exp")
                        || line.starts_with("[fastq4] Qwen4-Exp runtime warmup:")
                        || (line.starts_with("[fastq4] Qwen") && line.contains("graph ready:"))
                    {
                        self.advance(Stage::Warmup, None);
                    } else if line.starts_with("fastq4 strict inference pid=")
                        || line.starts_with("fastq4 tokenizer=") && line.contains(" ready=")
                    {
                        self.checking();
                    }
                }
                "fastnano" if line.starts_with("model ") && line.contains("s device ") => {
                    self.advance(Stage::Warmup, None);
                }
                "fastnano" if line.starts_with("warm ") && line.contains("s ready") => {
                    self.checking()
                }
                "fastmuse" if line.starts_with("load_ms=") && line.contains(" weights_bytes=") => {
                    self.advance(Stage::Warmup, None);
                }
                "fasthy4flash" if line.starts_with("WEIGHTS layers=") => {
                    self.advance(Stage::Warmup, None);
                }
                "fasthy4flash"
                    if line.starts_with("READY load=") || line.starts_with("SEALED host_mib=") =>
                {
                    self.checking()
                }
                "fastdsv41" => {
                    if let Some(s) = line.strip_prefix("Loading ") {
                        self.advance(Stage::Weights, percent(s));
                    } else if line.starts_with("WEIGHTS ") || line.starts_with("Warmup...") {
                        self.advance(Stage::Warmup, None);
                    } else if line.starts_with("READY load=") {
                        self.checking();
                    }
                }
                _ => {}
            }
        }
    }
    pub fn idle(&self, seconds: u64) -> u64 {
        seconds.saturating_sub(self.last_activity)
    }
    #[cfg(feature = "release-tools")]
    pub fn timed_out(&self) -> bool {
        self.timed_out
    }
    pub fn sample(
        &mut self,
        seconds: u64,
        log: u64,
        reads: u64,
        large: bool,
    ) -> Option<&'static str> {
        // Ignore small control reads (including repeated health probes).
        if log > self.log_bytes || (reads >> 20) > (self.read_bytes >> 20) {
            self.last_activity = seconds;
        }
        if reads >= 1 << 20 {
            self.advance(Stage::Weights, None);
        }
        self.log_bytes = self.log_bytes.max(log);
        self.read_bytes = self.read_bytes.max(reads);
        // Keep the existing one-hour allowance for very large, mmap-backed loads.
        let reason = if seconds >= 3600 {
            "已达到一小时总上限"
        } else if !large && self.idle(seconds) >= 300 {
            "连续五分钟未观测到日志增长或读取进展"
        } else {
            return None;
        };
        self.timed_out = true;
        Some(reason)
    }
}

// Read at most one tail per sample, on a separate handle so we never move
// the writer's file offset. Keep a partial line for the next sample.
#[derive(Default)]
pub(super) struct LogTail {
    offset: u64,
    bytes: Vec<u8>,
}
impl LogTail {
    pub fn lines(&mut self, file: &mut File, end: u64) -> &[u8] {
        const LIMIT: u64 = 16 * 1024;
        if end < self.offset {
            self.offset = 0;
        }
        if end == self.offset {
            return &[];
        }
        let start = self.offset.max(end.saturating_sub(LIMIT));
        self.bytes.clear();
        if file.seek(SeekFrom::Start(start)).is_err()
            || file.take(end - start).read_to_end(&mut self.bytes).is_err()
        {
            return &[];
        }
        let n = self
            .bytes
            .iter()
            .rposition(|b| matches!(b, b'\n' | b'\r'))
            .map_or(0, |i| i + 1);
        self.offset = start + n as u64;
        &self.bytes[..n]
    }
}

#[cfg(target_os = "linux")]
pub(super) fn process_reads(child: &Child) -> u64 {
    // rchar counts cached reads, read_bytes also sees faults from mapped weights.
    std::fs::read_to_string(format!("/proc/{}/io", child.id()))
        .unwrap_or_default()
        .lines()
        .filter_map(|line| {
            let (key, value) = line.split_once(':')?;
            if matches!(key, "rchar" | "read_bytes") {
                value.trim().parse::<u64>().ok()
            } else {
                None
            }
        })
        .max()
        .unwrap_or(0)
}

#[cfg(windows)]
pub(super) fn process_reads(child: &Child) -> u64 {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::System::Threading::{GetProcessIoCounters, IO_COUNTERS};
    let mut io = IO_COUNTERS::default();
    // SAFETY: child owns the process handle for the duration of this call.
    if unsafe { GetProcessIoCounters(child.as_raw_handle(), &mut io) } != 0 {
        io.ReadTransferCount
    } else {
        0
    }
}

#[cfg(not(any(target_os = "linux", windows)))]
pub(super) fn process_reads(_: &Child) -> u64 {
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stages_follow_the_engine_and_never_claim_readiness() {
        let mut p = Progress::new(20 << 20, 8 << 20);
        assert_eq!(p.view()["stage"], "preparing");
        p.sample(2, 0, 3 << 20, false);
        assert_eq!(p.view()["read_percent"], 25);
        let mut unknown = Progress::new(0, 1024);
        unknown.sample(2, 0, 3 << 20, false);
        assert!(unknown.view()["read_percent"].is_null());
        p.sample(3, 0, 14 << 20, false);
        assert!(p.view()["read_percent"].is_null());
        p.observe(
            "fastq4",
            b"\r[fastq4] AutoWarmup NUMA MoE: 72%\r[fastq4] AutoWarmup NUMA MoE: 31%\r",
        );
        assert_eq!(p.view()["stage"], "experts");
        assert_eq!(p.percent, Some(72));
        assert!(p.view()["read_percent"].is_null());
        p.observe("fastq4", b"Warmup Qwen4-Exp...\n");
        p.sample(5, 0, 6 << 20, false);
        assert_eq!(p.stage, Stage::Warmup);
        assert_eq!(p.percent, None);
        p.observe("fastq4", b"fastq4 strict inference pid=434\n");
        assert_eq!(p.stage, Stage::Checking);
        for (kind, line) in [
            ("fastnano", "model 3.42s device 0 experts 1..3"),
            ("fastmuse", "load_ms=134.5 weights_bytes=5368"),
            ("fastdsv41", "WEIGHTS 12.9s"),
            ("fasthy4flash", "WEIGHTS layers=[0,42) format=INT4"),
        ] {
            let mut p = Progress::default();
            p.observe(kind, line.as_bytes());
            assert_eq!(p.stage, Stage::Warmup);
        }
    }
    #[test]
    fn split_log_records_are_consumed_once() {
        use std::io::Write;
        let path = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let mut writer = File::create_new(&path).unwrap();
        let mut reader = File::open(&path).unwrap();
        let mut tail = LogTail::default();
        let mut p = Progress::default();
        writer.write_all(b"Loading 5").unwrap();
        assert!(tail.lines(&mut reader, 9).is_empty());
        writer.write_all(b"3%\rLoading 123%\r").unwrap();
        let end = writer.metadata().unwrap().len();
        p.observe("fastdsv41", tail.lines(&mut reader, end));
        assert_eq!(p.percent, Some(53));
        assert!(tail.lines(&mut reader, end).is_empty());
        drop((writer, reader));
        std::fs::remove_file(path).unwrap();
    }
    #[test]
    fn active_then_stalled() {
        let mut p = Progress::default();
        assert_eq!(p.sample(250, 1, 0, false), None);
        assert_eq!(p.sample(500, 1, 2 << 20, false), None);
        assert_eq!(p.sample(799, 1, (2 << 20) + 123, false), None);
        assert!(p.sample(800, 1, 0, false).is_some());
        assert!(p.timed_out);
    }
    #[test]
    fn bound_even_when_logs_keep_growing() {
        for large in [false, true] {
            let mut p = Progress::default();
            assert_eq!(p.sample(3599, 0, 0, large).is_none(), large);
            assert!(p.sample(3600, 99, 1 << 21, large).is_some());
        }
    }
}
