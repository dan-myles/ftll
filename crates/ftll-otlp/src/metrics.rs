//! Process totals and free space on the commander's data volume. Sampling runs
//! on the sender thread. No process arguments, paths or mount names go out.

use std::path::Path;
use std::time::SystemTime;

use nix::sys::resource::{UsageWho, getrusage};
use nix::sys::statvfs::statvfs;
use nix::sys::time::TimeValLike;
use serde_json::{Value, json};

pub(super) fn read(dir: &Path) -> Vec<Value> {
    let at = super::nanos(SystemTime::now());
    let mut metrics = Vec::new();
    let bytes = |name: &str, value: i64| {
        json!({
            "name": name, "unit": "By",
            "gauge": { "dataPoints": [{"timeUnixNano": at, "asInt": value.to_string()}] }
        })
    };
    if let Ok(usage) = getrusage(UsageWho::RUSAGE_SELF) {
        let cpu = usage.user_time() + usage.system_time();
        metrics.push(json!({
            "name": "process.cpu.time", "unit": "s",
            "sum": {
                "aggregationTemporality": 2, "isMonotonic": true,
                "dataPoints": [{"timeUnixNano": at, "asDouble": cpu.num_microseconds() as f64 / 1_000_000.0}]
            }
        }));
        // Darwin reports bytes. Linux and the BSDs report KiB.
        let scale = if cfg!(target_vendor = "apple") { 1 } else { 1024 };
        if let Ok(peak) = i64::try_from(i128::from(usage.max_rss()) * scale)
            && peak > 0
        {
            metrics.push(bytes("ftll.process.memory.peak", peak));
        }
    }
    if let Ok(volume) = statvfs(dir) {
        let available = u128::from(volume.blocks_available()) * u128::from(volume.fragment_size());
        if let Ok(available) = i64::try_from(available) {
            metrics.push(bytes("ftll.storage.available", available));
        }
    }
    metrics
}
