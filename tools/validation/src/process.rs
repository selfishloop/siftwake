//! Memory, CPU and bytes written of this process, as the system counts them.
pub use system::*;

#[cfg(target_os = "linux")]
mod system {
    use serde_json::{Value, json};
    fn proc_value(file: &str, name: &str) -> f64 {
        (std::fs::read_to_string(file).unwrap_or_default().lines())
            .find(|l| l.starts_with(name))
            .and_then(|l| l.split_whitespace().nth(1)?.parse().ok())
            .unwrap_or(0.0)
    }
    /// MiB of this process: resident, peak, anonymous, file mapped, private dirty.
    pub fn memory() -> Value {
        let kb = |f: &str, n: &str| (proc_value(f, n) / 1024.0 * 10.0).round() / 10.0;
        let s = "/proc/self/status";
        let r = "/proc/self/smaps_rollup";
        json!({"rss": kb(s, "VmRSS"), "peak": kb(s, "VmHWM"), "anon": kb(s, "RssAnon"),
            "file": kb(s, "RssFile"), "pss": kb(r, "Pss:"), "private_dirty": kb(r, "Private_Dirty"),
            "threads": proc_value(s, "Threads:"),
            "fds": std::fs::read_dir("/proc/self/fd").map_or(0, |d| d.count())})
    }
    pub fn cpu() -> f64 {
        let s = std::fs::read_to_string("/proc/self/stat").unwrap_or_default();
        let f: Vec<&str> = s
            .rsplit(')')
            .next()
            .unwrap_or("")
            .split_whitespace()
            .collect();
        (f[11].parse::<f64>().unwrap() + f[12].parse::<f64>().unwrap()) / 100.0
    }
    pub fn written() -> f64 {
        proc_value("/proc/self/io", "write_bytes:")
    }
    pub fn drop_caches() {
        let done = std::process::Command::new("sudo")
            .args(["sh", "-c", "sync; echo 3 > /proc/sys/vm/drop_caches"])
            .status();
        assert!(done.unwrap().success());
    }
}

#[cfg(windows)]
mod system {
    use serde_json::{Value, json};
    use std::ffi::c_void;
    #[repr(C)]
    #[derive(Default)]
    struct Memory {
        size: u32,
        faults: u32,
        peak_working_set: usize,
        working_set: usize,
        pools: [usize; 4],
        pagefile: usize,
        peak_pagefile: usize,
        private: usize,
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> *mut c_void;
        fn K32GetProcessMemoryInfo(process: *mut c_void, out: *mut Memory, size: u32) -> i32;
        fn GetProcessHandleCount(process: *mut c_void, out: *mut u32) -> i32;
        fn GetProcessTimes(
            process: *mut c_void,
            a: *mut u64,
            b: *mut u64,
            k: *mut u64,
            u: *mut u64,
        ) -> i32;
        fn GetProcessIoCounters(process: *mut c_void, out: *mut [u64; 6]) -> i32;
    }
    /// MiB: working set and private commit; `fds` are all handles.
    pub fn memory() -> Value {
        let size = size_of::<Memory>() as u32;
        let (mut m, mut handles) = (
            Memory {
                size,
                ..Default::default()
            },
            0,
        );
        // SAFETY: both structures live through the calls and have the given size.
        let ok = unsafe {
            K32GetProcessMemoryInfo(GetCurrentProcess(), &mut m, size) != 0
                && GetProcessHandleCount(GetCurrentProcess(), &mut handles) != 0
        };
        assert!(ok);
        let mb = |b: usize| (b as f64 / 1048576.0 * 10.0).round() / 10.0;
        json!({"rss": mb(m.working_set), "peak": mb(m.peak_working_set), "private": mb(m.private),
            "peak_private": mb(m.peak_pagefile), "fds": handles})
    }
    /// Seconds.
    pub fn cpu() -> f64 {
        let mut t = [0u64; 4];
        let [a, b, k, u] = &mut t;
        // SAFETY: four FILETIMEs, each 64 bits.
        assert!(unsafe { GetProcessTimes(GetCurrentProcess(), a, b, k, u) } != 0);
        (t[2] + t[3]) as f64 / 1e7
    }
    /// Bytes handed to the system in writes, not those that reached the disk.
    pub fn written() -> f64 {
        let mut c = [0u64; 6];
        // SAFETY: IO_COUNTERS is six 64-bit counters.
        assert!(unsafe { GetProcessIoCounters(GetCurrentProcess(), &mut c) } != 0);
        c[4] as f64
    }
    /// Not possible here: "cold" numbers of this system only mean a new handle.
    pub fn drop_caches() {}
}
