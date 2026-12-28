//! Free space of the disk a folder is on.
use std::path::Path;

/// Bytes this process may still write, or `None` where it cannot tell.
#[cfg(windows)]
pub(crate) fn of(dir: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetDiskFreeSpaceExW(
            directory: *const u16,
            available: *mut u64,
            total: *mut u64,
            free: *mut u64,
        ) -> i32;
    }
    let name: Vec<u16> = dir.as_os_str().encode_wide().chain([0]).collect();
    let mut available = 0u64;
    // SAFETY: `name` ends with a zero and outlives the call, `available` is a
    // valid place for the answer, and the other two may be null.
    let ok = unsafe {
        GetDiskFreeSpaceExW(
            name.as_ptr(),
            &mut available,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    (ok != 0).then_some(available)
}

/// Bytes this process may still write, or `None` where it cannot tell.
#[cfg(all(target_os = "linux", target_pointer_width = "64"))]
pub(crate) fn of(dir: &Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    /// `struct statvfs` of 64-bit Linux, with room for more than any has.
    #[repr(C)]
    struct Answer {
        block: u64,
        fragment: u64,
        blocks: u64,
        free: u64,
        available: u64,
        rest: [u64; 27],
    }
    unsafe extern "C" {
        fn statvfs(path: *const std::ffi::c_char, answer: *mut Answer) -> i32;
    }
    let name = std::ffi::CString::new(dir.as_os_str().as_bytes()).ok()?;
    let mut answer = Answer {
        block: 0,
        fragment: 0,
        blocks: 0,
        free: 0,
        available: 0,
        rest: [0; 27],
    };
    // SAFETY: `name` ends with a zero and outlives the call; `answer` is
    // larger than the structure the call fills.
    let ok = unsafe { statvfs(name.as_ptr(), &mut answer) };
    (ok == 0).then(|| answer.available.saturating_mul(answer.fragment))
}

#[cfg(not(any(windows, all(target_os = "linux", target_pointer_width = "64"))))]
pub(crate) fn of(_: &Path) -> Option<u64> {
    None
}

#[cfg(test)]
mod tests {
    #[test]
    fn free_space_is_known() {
        let free = super::of(&std::env::temp_dir());
        if cfg!(any(
            windows,
            all(target_os = "linux", target_pointer_width = "64")
        )) {
            // More than a megabyte, less than an exabyte: units are right.
            assert!((1 << 20..1 << 60).contains(&free.unwrap()), "{free:?}");
        }
        assert!(super::of(std::path::Path::new("no such folder here")).is_none());
    }
}
