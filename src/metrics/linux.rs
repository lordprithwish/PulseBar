//! Linux counters, from /proc.
use super::{Disk, Stats};
use std::{collections::HashMap, fs::read_to_string, path::Path};

pub fn cpu() -> Option<(u64, u64)> {
    parse_cpu(&read_to_string("/proc/stat").ok()?)
}

pub(super) fn parse_cpu(text: &str) -> Option<(u64, u64)> {
    // user nice system idle iowait irq softirq steal; guest time is already inside user.
    let v: Vec<u64> =
        text.lines().next()?.split_whitespace().skip(1).take(8).filter_map(|x| x.parse().ok()).collect();
    let total: u64 = v.iter().sum();
    Some((total - v.get(3)? - v.get(4).unwrap_or(&0), total))
}

pub fn memory(s: &mut Stats) {
    let text = read_to_string("/proc/meminfo").unwrap_or_default();
    let get = |key: &str| -> u64 {
        text.lines()
            .find_map(|l| l.strip_prefix(key)?.strip_prefix(':')?.split_whitespace().next()?.parse::<u64>().ok())
            .unwrap_or(0) * 1024
    };
    s.ram_total = get("MemTotal");
    s.ram_used = s.ram_total.saturating_sub(get("MemAvailable"));
    s.swap_total = get("SwapTotal");
    s.swap_used = s.swap_total.saturating_sub(get("SwapFree"));
    s.limit_total = s.ram_total + s.swap_total;
    s.limit_left = s.limit_total - s.ram_used - s.swap_used;
}

pub fn disks() -> HashMap<String, Disk> {
    parse_disks(&read_to_string("/proc/diskstats").unwrap_or_default(), |name| {
        Path::new("/sys/block").join(name.replace('/', "!")).exists()
    })
}

/// Whole physical disks only: partitions and mapped devices would count the same bytes twice.
pub(super) fn parse_disks(text: &str, whole: impl Fn(&str) -> bool) -> HashMap<String, Disk> {
    let mut out = HashMap::new();
    for line in text.lines() {
        let f: Vec<&str> = line.split_whitespace().collect();
        let virt = |n: &str| ["loop", "ram", "zram", "dm-", "md", "sr"].iter().any(|p| n.starts_with(p));
        if f.len() < 13 || virt(f[2]) || !whole(f[2]) {
            continue;
        }
        let n = |i: usize| f[i].parse::<u64>().unwrap_or(0);
        out.insert(f[2].to_string(), Disk { read: n(5) * 512, written: n(9) * 512, busy_ms: n(12) });
    }
    out
}

pub fn volume(s: &mut Stats) {
    s.volume = "/".into();
    unsafe {
        let mut v: libc::statvfs = std::mem::zeroed();
        if libc::statvfs(c"/".as_ptr(), &mut v) == 0 {
            s.vol_free = v.f_bavail as u64 * v.f_frsize as u64;
            s.vol_total = v.f_blocks as u64 * v.f_frsize as u64;
        }
    }
}
