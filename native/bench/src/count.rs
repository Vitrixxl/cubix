//! What this thread runs, in instructions: unlike milliseconds, the same whatever else the computer does.
use std::fs::File;
use std::io::Read;

/// The kernel's counters, one for each kind of core; none where it does not count (another system, or not allowed to).
pub struct Instructions(Vec<File>);

impl Instructions {
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    pub fn new() -> Self {
        use std::os::fd::FromRawFd;
        unsafe extern "C" { fn syscall(number: i64, ...) -> i64; }
        let kinds: Vec<u64> = ["cpu_core", "cpu_atom"].iter().filter_map(|c| std::fs::read_to_string(format!("/sys/bus/event_source/devices/{c}/type")).ok()?.trim().parse().ok()).collect();
        let kinds = if kinds.is_empty() { vec![0] } else { kinds };
        Self(kinds.into_iter().filter_map(|kind| {
            // perf_event_attr: a hardware counter, its size, instructions on this kind of core, neither the kernel's nor
            // the hypervisor's.
            let mut attr = [0u64; 14];
            (attr[0], attr[1], attr[5]) = (112 << 32, kind << 32 | 1, 1 << 5 | 1 << 6);
            // SAFETY: perf_event_open reads the 112 bytes given; what it returns is a file of our own.
            unsafe {
                let fd = syscall(298, attr.as_ptr(), 0i64, -1i64, -1i64, 0i64);
                (fd >= 0).then(|| File::from_raw_fd(fd as i32))
            }
        }).collect())
    }
    #[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
    pub fn new() -> Self { Self(vec![]) }

    /// Those run so far.
    pub fn read(&self) -> u64 {
        self.0.iter().map(|mut f| {
            let mut n = [0; 8];
            f.read_exact(&mut n).map_or(0, |()| u64::from_ne_bytes(n))
        }).sum()
    }
}
