//! Read-only views of files that are not rewritten while they are open.
//!
//! A positional read is one system call, about 4–5 µs on Windows even when
//! the bytes are in the file cache; a dictionary lookup or a first page takes
//! tens of them. Through a view, a cached read is a copy.
//!
//! Windows refuses to shorten a file while a view of it is mapped
//! (`ERROR_USER_MAPPED_FILE`), so a mapped page cannot disappear under a
//! reader; rename and delete stay allowed. Elsewhere a program that shortens a
//! mapped file in place, or a disk that cannot read a page of it, ends the
//! process with SIGBUS at the next read there. So other systems map only
//! derived files, which this crate replaces by rename and never shortens, and
//! read run sources positionally (`LazyView::of_source`).
//!
//! Bytes are copied out of the view with a raw copy and never borrowed as a
//! Rust slice: another process may still write into the file, which the
//! callers' checksums detect exactly as with positional reads.
//!
//! A file is mapped only after `MAP_AFTER` positional reads. Mapping costs
//! ~15–35 µs and every page touched for the first time through a view is a
//! page fault; for the first query after an open that cost more than the
//! system calls it saved (50k, open → first result 5.6 → 6.6 ms when mapped
//! at the first read). Repeated queries read through the view.
use super::handles::Handle;
use super::read_at;
use crate::Result;
use crate::durable::File;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, Ordering};

/// Positional reads of one file before it is mapped.
const MAP_AFTER: u32 = 64;

/// A view mapped after `MAP_AFTER` reads; `None` when the file cannot be
/// mapped (empty, too large for the address space, or a system without views
/// here), then reads stay positional.
pub(crate) struct LazyView {
    view: OnceLock<Option<View>>,
    reads: AtomicU32,
    after: u32,
}

impl Default for LazyView {
    fn default() -> Self {
        Self::after(MAP_AFTER)
    }
}

impl LazyView {
    fn after(after: u32) -> Self {
        Self {
            view: OnceLock::new(),
            reads: AtomicU32::new(0),
            after,
        }
    }
    /// For a source of truth: mapped on Windows only.
    pub(crate) fn of_source() -> Self {
        let view = Self::default();
        if !cfg!(windows) {
            let _ = view.view.set(None);
        }
        view
    }
    /// `buffer.len()` bytes of `file` at `offset`, the same bytes and errors as
    /// `read_at`. A range outside the mapped length falls back to `read_at`.
    pub(crate) fn read(&self, file: &impl Handle, offset: u64, buffer: &mut [u8]) -> Result<()> {
        let view = match self.view.get() {
            Some(view) => view.as_ref(),
            None if self.reads.fetch_add(1, Ordering::Relaxed) >= self.after => {
                let file = file.held()?;
                self.view.get_or_init(|| View::of(&file)).as_ref()
            }
            None => None,
        };
        if let Some(view) = view
            && view.copy(offset, buffer)
        {
            return Ok(());
        }
        read_at(file, offset, buffer)
    }
    /// Whether reads are copies of memory now.
    pub(crate) fn is_mapped(&self) -> bool {
        self.view.get().is_some_and(Option::is_some)
    }
}

#[cfg(windows)]
pub(crate) struct View {
    base: *const u8,
    len: usize,
    mapping: *mut std::ffi::c_void,
}

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateFileMappingW(
        file: *mut std::ffi::c_void,
        attributes: *mut std::ffi::c_void,
        protect: u32,
        size_high: u32,
        size_low: u32,
        name: *const u16,
    ) -> *mut std::ffi::c_void;
    fn MapViewOfFile(
        mapping: *mut std::ffi::c_void,
        access: u32,
        offset_high: u32,
        offset_low: u32,
        bytes: usize,
    ) -> *mut std::ffi::c_void;
    fn UnmapViewOfFile(base: *const std::ffi::c_void) -> i32;
    fn CloseHandle(handle: *mut std::ffi::c_void) -> i32;
}

#[cfg(windows)]
impl View {
    const PAGE_READONLY: u32 = 0x02;
    const FILE_MAP_READ: u32 = 0x04;

    fn of(file: &File) -> Option<Self> {
        use std::os::windows::io::AsRawHandle;
        let len = usize::try_from(file.metadata().ok()?.len()).ok()?;
        if len == 0 || len > isize::MAX as usize {
            return None;
        }
        // SAFETY: `file` is an open handle for the duration of the call; a
        // null name and attributes create an unnamed, non-inheritable mapping
        // of the file's current length.
        let mapping = unsafe {
            CreateFileMappingW(
                file.as_raw_handle(),
                std::ptr::null_mut(),
                Self::PAGE_READONLY,
                0,
                0,
                std::ptr::null(),
            )
        };
        if mapping.is_null() {
            return None;
        }
        // SAFETY: `mapping` was just created; offset 0 and size 0 map the
        // whole mapping read-only.
        let base = unsafe { MapViewOfFile(mapping, Self::FILE_MAP_READ, 0, 0, 0) };
        if base.is_null() {
            // SAFETY: closing the handle created above, once.
            unsafe { CloseHandle(mapping) };
            return None;
        }
        Some(Self {
            base: base as *const u8,
            len,
            mapping,
        })
    }
}

#[cfg(windows)]
impl Drop for View {
    fn drop(&mut self) {
        // SAFETY: `base` and `mapping` came from `of` and are released once.
        unsafe {
            UnmapViewOfFile(self.base as *const std::ffi::c_void);
            CloseHandle(self.mapping);
        }
    }
}

// The 64-bit condition is for the offset's type, `off_t`.
#[cfg(all(unix, target_pointer_width = "64"))]
pub(crate) struct View {
    base: *const u8,
    len: usize,
}

#[cfg(all(unix, target_pointer_width = "64"))]
unsafe extern "C" {
    fn mmap(
        address: *mut std::ffi::c_void,
        len: usize,
        protect: i32,
        flags: i32,
        file: i32,
        offset: i64,
    ) -> *mut std::ffi::c_void;
    fn munmap(address: *mut std::ffi::c_void, len: usize) -> i32;
}

#[cfg(all(unix, target_pointer_width = "64"))]
impl View {
    // The same values on Linux, macOS and the BSDs.
    const PROT_READ: i32 = 1;
    const MAP_SHARED: i32 = 1;

    fn of(file: &File) -> Option<Self> {
        use std::os::fd::AsRawFd;
        let len = usize::try_from(file.metadata().ok()?.len()).ok()?;
        if len == 0 || len > isize::MAX as usize {
            return None;
        }
        // SAFETY: `file` is open for the duration of the call; the system
        // picks the address, and the mapping is new and read-only.
        let base = unsafe {
            mmap(
                std::ptr::null_mut(),
                len,
                Self::PROT_READ,
                Self::MAP_SHARED,
                file.as_raw_fd(),
                0,
            )
        };
        // MAP_FAILED is -1.
        (base as isize != -1).then_some(Self {
            base: base as *const u8,
            len,
        })
    }
}

#[cfg(all(unix, target_pointer_width = "64"))]
impl Drop for View {
    fn drop(&mut self) {
        // SAFETY: `base` and `len` came from `of` and are released once.
        unsafe {
            munmap(self.base as *mut std::ffi::c_void, self.len);
        }
    }
}

// SAFETY: the view is read-only and only read through raw copies; it may be
// used and released from any thread.
#[cfg(any(windows, all(unix, target_pointer_width = "64")))]
unsafe impl Send for View {}
#[cfg(any(windows, all(unix, target_pointer_width = "64")))]
unsafe impl Sync for View {}

#[cfg(any(windows, all(unix, target_pointer_width = "64")))]
impl View {
    /// Copies `buffer.len()` bytes at `offset`; false, copying nothing, when
    /// the range is not inside the view.
    fn copy(&self, offset: u64, buffer: &mut [u8]) -> bool {
        let Ok(start) = usize::try_from(offset) else {
            return false;
        };
        if start
            .checked_add(buffer.len())
            .is_none_or(|end| end > self.len)
        {
            return false;
        }
        // SAFETY: `start..start + buffer.len()` is inside the mapped view,
        // which stays mapped until `self` drops. The source is never borrowed
        // as a slice and does not overlap `buffer`. A file shortened meanwhile
        // (not possible on Windows) ends the process; it reads no other memory.
        unsafe {
            std::ptr::copy_nonoverlapping(self.base.add(start), buffer.as_mut_ptr(), buffer.len());
        }
        true
    }
}

#[cfg(not(any(windows, all(unix, target_pointer_width = "64"))))]
pub(crate) struct View;

#[cfg(not(any(windows, all(unix, target_pointer_width = "64"))))]
impl View {
    fn of(_: &File) -> Option<Self> {
        None
    }
    fn copy(&self, _: u64, _: &mut [u8]) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    const MAPS: bool = cfg!(any(windows, all(unix, target_pointer_width = "64")));

    #[test]
    fn view_reads_match_positional_reads_and_fall_back_outside() {
        let dir = tempfile_dir("view-reads");
        let path = dir.join("data");
        let bytes: Vec<u8> = (0..70_000u32).map(|n| (n * 7 % 251) as u8).collect();
        crate::durable::File::create(&path)
            .unwrap()
            .write_all(&bytes)
            .unwrap();
        let file = File::open(&path).unwrap();
        let view = LazyView::after(0);
        for (offset, len) in [
            (0usize, 1usize),
            (0, 70_000),
            (65_535, 2),
            (69_999, 1),
            (12_345, 4096),
        ] {
            let mut got = vec![0; len];
            view.read(&file, offset as u64, &mut got).unwrap();
            assert_eq!(got, &bytes[offset..offset + len]);
        }
        assert_eq!(view.is_mapped(), MAPS);
        // Past the end: the positional error, not a partial copy.
        let mut past = vec![0; 2];
        assert!(view.read(&file, 69_999, &mut past).is_err());
        assert!(view.read(&file, u64::MAX, &mut past).is_err());
        let mut empty = [];
        view.read(&file, 70_000, &mut empty).unwrap();
        drop(file);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn an_empty_file_reads_positionally() {
        let dir = tempfile_dir("view-empty");
        let path = dir.join("empty");
        crate::durable::File::create(&path).unwrap();
        let file = File::open(&path).unwrap();
        let view = LazyView::after(0);
        assert!(view.read(&file, 0, &mut [0u8; 1]).is_err());
        assert!(!view.is_mapped());
        drop(file);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// While a view is mapped, the system refuses to shorten the file, and a
    /// writer's bytes are seen by the next read (callers' checksums detect
    /// them, as with positional reads). Rename and delete stay allowed, so
    /// maintenance replaces derived files as before.
    #[cfg(windows)]
    #[test]
    fn a_mapped_file_cannot_shrink_but_can_be_replaced() {
        let dir = tempfile_dir("view-shrink");
        let path = dir.join("data");
        std::fs::write(&path, vec![7u8; 8192]).unwrap();
        let file = File::open(&path).unwrap();
        let view = LazyView::after(0);
        let mut got = [0u8; 4];
        view.read(&file, 100, &mut got).unwrap();
        assert!(view.is_mapped());
        let writer = crate::durable::OpenOptions::new()
            .write(true)
            .open(&path)
            .unwrap();
        assert!(writer.set_len(10).is_err());
        assert!(crate::durable::File::create(&path).is_err());
        use std::os::windows::fs::FileExt;
        writer.seek_write(b"xyz!", 100).unwrap();
        view.read(&file, 100, &mut got).unwrap();
        assert_eq!(&got, b"xyz!");
        drop(writer);
        let other = dir.join("other");
        std::fs::write(&other, b"new").unwrap();
        std::fs::rename(&other, &path).unwrap();
        std::fs::remove_file(&path).unwrap();
        // The old bytes stay readable through the open view.
        view.read(&file, 8000, &mut got).unwrap();
        assert_eq!(got, [7; 4]);
        drop(file);
        drop(view);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_source_is_mapped_on_windows_only() {
        let dir = tempfile_dir("view-source");
        let path = dir.join("data");
        std::fs::write(&path, vec![5u8; 4096]).unwrap();
        let file = File::open(&path).unwrap();
        let view = LazyView::of_source();
        let mut got = [0u8; 8];
        for _ in 0..=MAP_AFTER {
            view.read(&file, 8, &mut got).unwrap();
            assert_eq!(got, [5; 8]);
        }
        assert_eq!(view.is_mapped(), cfg!(windows));
        drop(file);
        drop(view);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A file shortened before it is mapped gives the positional error, and
    /// one replaced by rename or deleted stays readable through its view.
    #[cfg(all(unix, target_pointer_width = "64"))]
    #[test]
    fn a_shorter_file_is_an_error_and_a_replaced_one_stays_readable() {
        let dir = tempfile_dir("view-unix");
        let path = dir.join("data");
        std::fs::write(&path, vec![7u8; 8192]).unwrap();
        let file = File::open(&path).unwrap();
        let view = LazyView::after(1);
        let mut got = [0u8; 4];
        view.read(&file, 8000, &mut got).unwrap();
        let writer = crate::durable::OpenOptions::new()
            .write(true)
            .open(&path)
            .unwrap();
        writer.set_len(4096).unwrap();
        assert!(view.read(&file, 8000, &mut got).is_err());
        assert!(view.is_mapped());
        view.read(&file, 4000, &mut got).unwrap();
        assert_eq!(got, [7; 4]);
        let other = dir.join("other");
        std::fs::write(&other, b"new").unwrap();
        std::fs::rename(&other, &path).unwrap();
        std::fs::remove_file(&path).unwrap();
        drop(file);
        view.view
            .get()
            .unwrap()
            .as_ref()
            .unwrap()
            .copy(10, &mut got);
        assert_eq!(got, [7; 4]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_file_is_mapped_only_after_map_after_reads() {
        let dir = tempfile_dir("view-after");
        let path = dir.join("data");
        std::fs::write(&path, vec![3u8; 4096]).unwrap();
        let file = File::open(&path).unwrap();
        let view = LazyView::default();
        let mut got = [0u8; 8];
        for _ in 0..MAP_AFTER {
            view.read(&file, 8, &mut got).unwrap();
            assert!(!view.is_mapped());
        }
        view.read(&file, 8, &mut got).unwrap();
        assert_eq!(got, [3; 8]);
        assert_eq!(view.is_mapped(), MAPS);
        drop(file);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn tempfile_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("siftwake-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }
}
