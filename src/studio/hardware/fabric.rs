//! Physical connections and GPU-port traffic. A topology entry is not a traffic measurement.
use super::planner;
use serde_json::{json, Value};
use std::{
    process::Command,
    time::{Duration, Instant},
};

#[derive(Default)]
pub(super) struct Fabric {
    devices: Vec<(String, String)>,
    last_topo: Option<Instant>,
    links: Option<Vec<Value>>,
    retry_flow: Option<Instant>,
}

fn smi(args: &[&str]) -> Option<String> {
    planner::run(Command::new("nvidia-smi").args(args), None).ok()
}

impl Fabric {
    // Invoked only by the existing on-demand hardware worker. Never request peer
    // access, change a counter mode, or open a CUDA context for the dashboard.
    pub(super) fn sample(&mut self, gpus: &mut [Value]) -> Option<&[Value]> {
        let ids: Vec<_> = gpus
            .iter()
            .map(|g| {
                (
                    g["index"].as_str().unwrap_or_default().to_owned(),
                    g["pci_bus"].as_str().unwrap_or_default().to_owned(),
                )
            })
            .collect();
        if self.devices != ids {
            *self = Self {
                devices: ids,
                ..Default::default()
            };
        }
        if gpus.is_empty() {
            return None;
        }
        if self
            .retry_flow
            .is_none_or(|start| start.elapsed() >= Duration::from_secs(60))
        {
            // dmon can default to the first four physical devices, even when
            // CUDA_VISIBLE_DEVICES selects a different subset.
            let ids = self
                .devices
                .iter()
                .map(|(id, _)| id.as_str())
                .collect::<Vec<_>>()
                .join(",");
            let ok = smi(&["dmon", "-s", "t", "-c", "1", "-i", &ids])
                .is_some_and(|s| attach_traffic(&s, gpus));
            self.retry_flow = (!ok).then(Instant::now);
        }
        if gpus.len() > 1
            && self
                .last_topo
                .is_none_or(|t| t.elapsed() >= Duration::from_secs(60))
        {
            self.links = smi(&["topo", "-m"]).and_then(|s| topology(&s, gpus));
            self.last_topo = Some(Instant::now());
        }
        self.links.as_deref()
    }
}

fn attach_traffic(raw: &str, gpus: &mut [Value]) -> bool {
    let rate = |n: &str| n.parse::<f64>().ok().filter(|n| n.is_finite() && *n >= 0.);
    let mut found = false;
    for row in raw.lines() {
        let mut cols = row.split_whitespace();
        let (Some(index), Some(rx), Some(tx)) = (cols.next(), cols.next(), cols.next()) else {
            continue;
        };
        if cols.next().is_some() || !index.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        if let Some(gpu) = gpus.iter_mut().find(|g| g["index"] == index) {
            let (rx, tx) = (rate(rx), rate(tx));
            gpu["rx_mbps"] = json!(rx);
            gpu["tx_mbps"] = json!(tx);
            found |= rx.is_some() || tx.is_some();
        }
    }
    found
}

fn topology(raw: &str, gpus: &[Value]) -> Option<Vec<Value>> {
    // SMIs may underline the header, include NIC columns, or omit affinity values.
    let text = raw.replace("\x1b[4m", "").replace("\x1b[0m", "");
    let mut lines = text.lines();
    let header = lines.find(|l| l.trim_start().starts_with("GPU"))?;
    let columns: Vec<_> = header
        .split_whitespace()
        .take_while(|s| s.starts_with("GPU") || s.starts_with("NIC"))
        .collect();
    let lookup = |name: &str| {
        let id = name.strip_prefix("GPU")?;
        gpus.iter().position(|g| g["index"] == id)
    };
    let mut pairs = Vec::new();
    for line in lines.take_while(|l| !l.trim_start().starts_with("Legend")) {
        let mut cells = line.split_whitespace();
        let Some(a) = cells.next().and_then(lookup) else {
            continue;
        };
        for (col, code) in columns.iter().zip(cells) {
            let Some(b) = lookup(col) else { continue };
            let nv = code
                .strip_prefix("NV")
                .and_then(|s| s.parse::<u32>().ok())
                .is_some_and(|n| n > 0);
            if a < b && (nv || matches!(code, "PIX" | "PXB" | "PHB" | "NODE" | "SYS" | "SOC")) {
                pairs.push(json!({"a":gpus[a]["index"],"b":gpus[b]["index"],"kind":code}));
            }
        }
    }
    (!pairs.is_empty()).then_some(pairs)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn physical_ids_survive_masking_and_nic_columns() {
        let topo = "\t\x1b[4mGPU0 GPU2 GPU5 GPU7 NIC0 CPU Affinity NUMA Affinity\x1b[0m\n\
            GPU0 X SYS SYS PIX NODE 1-31 0\nGPU2 SYS X NV4 PHB PIX 0-31 0\n\
            GPU5 SYS NV4 X N/A PIX 1-31 0\nGPU7 PIX PHB N/A X SYS 32-63 1\nLegend:\n";
        let cards = [
            json!({"index":"7"}),
            json!({"index":"2"}),
            json!({"index":"5"}),
        ];
        let links = topology(topo, &cards).unwrap();
        assert_eq!(links.len(), 2);
        assert!(links.contains(&json!({"a":"2","b":"5","kind":"NV4"})));
        assert!(links.contains(&json!({"a":"7","b":"2","kind":"PHB"})));
        assert!(topology("Not Supported", &cards).is_none());
    }
    #[test]
    fn never_substitute_zero_for_missing_counters() {
        let mut cards = [json!({"index":"7"}), json!({"index":"0"})];
        assert!(attach_traffic(
            "# gpu rxpci txpci\n# Idx MB/s MB/s\n 0  0  - \n3 5 6\n7 138 36\n",
            &mut cards
        ));
        assert_eq!(cards[0]["rx_mbps"], 138.);
        assert_eq!(cards[0]["tx_mbps"], 36.);
        assert_eq!(cards[1]["rx_mbps"], 0.);
        assert!(cards[1]["tx_mbps"].is_null());
        assert!(!attach_traffic("GPU is offline", &mut cards));
    }
}
