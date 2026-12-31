//! Reads system counters straight from the OS.
use std::{collections::HashMap, time::Instant};

#[derive(Clone, Debug, Default)]
pub struct Stats {
    /// 0.0 to 1.0
    pub cpu: f32,
    pub ram_used: u64,
    pub ram_total: u64,
    pub swap_used: u64,
    pub swap_total: u64,
    /// All the memory programs can still be given before the system runs out.
    pub limit_left: u64,
    pub limit_total: u64,
    /// Bytes per second over all physical disks.
    pub read: f64,
    pub write: f64,
    /// Busiest disk's active time, 0.0 to 1.0
    pub disk_busy: f32,
    pub volume: String,
    pub vol_free: u64,
    pub vol_total: u64,
}

/// Running totals for one physical disk.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Disk {
    read: u64,
    written: u64,
    busy_ms: u64,
}

pub struct Sampler {
    cpu: (u64, u64),
    disks: HashMap<String, Disk>,
    at: Instant,
}

impl Sampler {
    pub fn new() -> Self {
        Sampler { cpu: os::cpu().unwrap_or_default(), disks: os::disks(), at: Instant::now() }
    }

    pub fn sample(&mut self) -> Stats {
        let mut s = Stats::default();
        if let Some((busy, total)) = os::cpu() {
            let d = total.saturating_sub(self.cpu.1);
            if d > 0 {
                s.cpu = (busy.saturating_sub(self.cpu.0) as f32 / d as f32).min(1.0);
            }
            self.cpu = (busy, total);
        }
        let secs = self.at.elapsed().as_secs_f64().max(0.001);
        self.at = Instant::now();
        let now = os::disks();
        (s.read, s.write, s.disk_busy) = disk_delta(&self.disks, &now, secs);
        self.disks = now;
        os::memory(&mut s);
        os::volume(&mut s);
        s
    }
}

/// Disks that have just appeared count from their next sample on.
fn disk_delta(old: &HashMap<String, Disk>, new: &HashMap<String, Disk>, secs: f64) -> (f64, f64, f32) {
    let (mut r, mut w, mut busy) = (0.0, 0.0, 0f32);
    for (name, n) in new {
        let Some(o) = old.get(name) else { continue };
        r += n.read.saturating_sub(o.read) as f64 / secs;
        w += n.written.saturating_sub(o.written) as f64 / secs;
        busy = busy.max((n.busy_ms.saturating_sub(o.busy_ms) as f64 / 1000.0 / secs) as f32);
    }
    (r, w, busy.min(1.0))
}

#[cfg(windows)]
#[path = "windows.rs"]
mod os;

#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod os;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_and_reset_disks_cause_no_spike() {
        let d = |read| Disk { read, written: 0, busy_ms: 0 };
        let old = HashMap::from([("a".to_string(), d(1000)), ("b".to_string(), d(9000))]);
        let new = HashMap::from([("a".to_string(), d(3000)), ("b".to_string(), d(5)), ("c".to_string(), d(1 << 40))]);
        assert_eq!(disk_delta(&old, &new, 2.0), (1000.0, 0.0, 0.0));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn parses_proc_files() {
        assert_eq!(os::parse_cpu("cpu  10 0 20 60 10 0 0 0 5 0\ncpu0 1 1"), Some((30, 100)));
        let text = " 259 0 nvme0n1 5 0 100 7 6 0 200 8 0 40 15 0 0 0 0 0 0\n 259 1 nvme0n1p1 5 0 100 7 6 0 200 8 0 40 15\n 253 0 dm-0 5 0 100 7 6 0 200 8 0 40 15\n";
        let d = os::parse_disks(text, |n| !n.contains("n1p"));
        assert_eq!(d, HashMap::from([("nvme0n1".into(), Disk { read: 51200, written: 102400, busy_ms: 40 })]));
    }
}
