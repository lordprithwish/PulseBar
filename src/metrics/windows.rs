//! Windows counters.
use super::{Disk, Stats};
use std::{collections::HashMap, ffi::c_void, mem::{size_of, zeroed}, ptr::{null, null_mut}};
use windows_sys::Win32::{
    Foundation::{CloseHandle, BOOL, FILETIME, INVALID_HANDLE_VALUE},
    Storage::FileSystem::{CreateFileW, GetDiskFreeSpaceExW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING},
    System::{
        Ioctl::{DISK_PERFORMANCE, IOCTL_DISK_PERFORMANCE},
        ProcessStatus::{K32EnumPageFilesW, ENUM_PAGE_FILE_INFORMATION},
        SystemInformation::{GetSystemInfo, GlobalMemoryStatusEx, MEMORYSTATUSEX},
        Threading::GetSystemTimes,
        IO::DeviceIoControl,
    },
};

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

pub fn cpu() -> Option<(u64, u64)> {
    let t = |f: FILETIME| ((f.dwHighDateTime as u64) << 32) | f.dwLowDateTime as u64;
    unsafe {
        let (mut idle, mut kernel, mut user): (FILETIME, FILETIME, FILETIME) = zeroed();
        if GetSystemTimes(&mut idle, &mut kernel, &mut user) == 0 {
            return None;
        }
        // Kernel time includes idle time.
        let total = t(kernel) + t(user);
        Some((total.saturating_sub(t(idle)), total))
    }
}

unsafe extern "system" fn page_file(
    ctx: *mut c_void,
    info: *mut ENUM_PAGE_FILE_INFORMATION,
    _name: *const u16,
) -> BOOL {
    let sum = &mut *(ctx as *mut (u64, u64));
    sum.0 += (*info).TotalInUse as u64;
    sum.1 += (*info).TotalSize as u64;
    1
}

pub fn memory(s: &mut Stats) {
    unsafe {
        let mut m: MEMORYSTATUSEX = zeroed();
        m.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
        if GlobalMemoryStatusEx(&mut m) != 0 {
            s.ram_total = m.ullTotalPhys;
            s.ram_used = m.ullTotalPhys - m.ullAvailPhys;
            // Despite the names, these are the commit limit and what is left of it.
            s.limit_total = m.ullTotalPageFile;
            s.limit_left = m.ullAvailPageFile;
        }
        let mut info = zeroed();
        GetSystemInfo(&mut info);
        let mut pages = (0u64, 0u64);
        K32EnumPageFilesW(Some(page_file), &mut pages as *mut _ as *mut c_void);
        s.swap_used = pages.0 * info.dwPageSize as u64;
        s.swap_total = pages.1 * info.dwPageSize as u64;
    }
}

pub fn disks() -> HashMap<String, Disk> {
    let mut out = HashMap::new();
    for n in 0..16 {
        let name = format!(r"\\.\PhysicalDrive{n}");
        unsafe {
            // Asking for no read/write access is what makes this work without admin rights.
            let h = CreateFileW(
                wide(&name).as_ptr(), 0, FILE_SHARE_READ | FILE_SHARE_WRITE, null(), OPEN_EXISTING, 0, null_mut(),
            );
            if h == INVALID_HANDLE_VALUE {
                continue;
            }
            let mut p: DISK_PERFORMANCE = zeroed();
            let mut got = 0;
            let ok = DeviceIoControl(
                h, IOCTL_DISK_PERFORMANCE, null(), 0, &mut p as *mut _ as *mut c_void,
                size_of::<DISK_PERFORMANCE>() as u32, &mut got, null_mut(),
            );
            CloseHandle(h);
            if ok != 0 {
                // Both times are in 100 ns units.
                let busy_ms = (p.QueryTime - p.IdleTime).max(0) as u64 / 10_000;
                out.insert(name, Disk { read: p.BytesRead as u64, written: p.BytesWritten as u64, busy_ms });
            }
        }
    }
    out
}

pub fn volume(s: &mut Stats) {
    s.volume = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
    let root = wide(&format!("{}\\", s.volume));
    unsafe { GetDiskFreeSpaceExW(root.as_ptr(), &mut s.vol_free, &mut s.vol_total, null_mut()) };
}
