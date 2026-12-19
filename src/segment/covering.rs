//! Query coverage is authorized only after the engine has checked its source.
use super::*;
use std::sync::atomic::AtomicBool;
use std::time::SystemTime;

// Acquire before validation, then retain the same handle with the index. Only
// immutable runs qualify: legacy sources can also be the writable active WAL.
pub(crate) struct SourceLease {
    file: File,
    pinned: bool,
}
impl SourceLease {
    pub(crate) fn immutable(path: &Path) -> Result<Self> {
        Self::open(path, true)
    }
    /// The handle denies writers, truncation, deletion and rename.
    pub(crate) fn pinned(&self) -> bool {
        self.pinned
    }
    pub(crate) fn open(path: &Path, immutable: bool) -> Result<Self> {
        #[cfg(windows)]
        if immutable {
            #[cfg_attr(test, allow(unused_imports))]
            use std::os::windows::fs::OpenOptionsExt;
            let file = OpenOptions::new().read(true).share_mode(1).open(path)?;
            // Reparse paths retain the old metadata guard. Do not authorize a
            // path alias merely because its target has an immutable handle:
            // the handle's own final path must be the path asked for, so no
            // component of it was a link, junction or mount point.
            if plain_path(path, &file)? {
                return Ok(Self { file, pinned: true });
            }
            drop(file);
        }
        let _ = immutable;
        Ok(Self {
            file: File::open(path)?,
            pinned: false,
        })
    }
}
impl std::ops::Deref for SourceLease {
    type Target = File;
    fn deref(&self) -> &File {
        &self.file
    }
}
impl std::ops::DerefMut for SourceLease {
    fn deref_mut(&mut self) -> &mut File {
        &mut self.file
    }
}
/// The path `file` was opened from is its final path: the system resolves
/// every link, junction and mount point into the final path of a handle, so
/// equal paths mean no component was one. One call on the open handle, instead
/// of a metadata read for every ancestor before and after the open. Only a
/// case difference is ignored; any other difference (short names, `..`,
/// another spelling of the volume) keeps the metadata guard.
#[cfg(windows)]
fn plain_path(path: &Path, file: &File) -> Result<bool> {
    use std::os::windows::ffi::OsStringExt;
    use std::os::windows::io::AsRawHandle;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetFinalPathNameByHandleW(
            file: *mut std::ffi::c_void,
            path: *mut u16,
            len: u32,
            flags: u32,
        ) -> u32;
    }
    let requested = std::path::absolute(path)?;
    if requested
        .components()
        .any(|c| c == std::path::Component::ParentDir)
    {
        return Ok(false);
    }
    let mut buffer = vec![0u16; 512];
    loop {
        // SAFETY: the handle is open for this call and `buffer` holds
        // `buffer.len()` writable u16s. Flags 0: normalized name, DOS volume.
        let len = unsafe {
            GetFinalPathNameByHandleW(
                file.as_raw_handle(),
                buffer.as_mut_ptr(),
                buffer.len() as u32,
                0,
            )
        } as usize;
        if len == 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        if len < buffer.len() {
            buffer.truncate(len);
            break;
        }
        // Too small: `len` is the size needed, including the terminator.
        buffer.resize(len, 0);
    }
    let fin = std::ffi::OsString::from_wide(&buffer);
    Ok(same_path(
        &fin.to_string_lossy(),
        &requested.to_string_lossy(),
    ))
}
/// Paths equal up to ASCII case, with or without the extended-length prefix.
#[cfg(windows)]
fn same_path(a: &str, b: &str) -> bool {
    fn plain(path: &str) -> std::borrow::Cow<'_, str> {
        if let Some(unc) = path.strip_prefix(r"\\?\UNC\") {
            format!(r"\\{unc}").into()
        } else {
            path.strip_prefix(r"\\?\").unwrap_or(path).into()
        }
    }
    let (a, b) = (plain(a), plain(b));
    a.eq_ignore_ascii_case(&b) && !a.contains('\u{FFFD}')
}
struct Source {
    path: PathBuf,
    len: u64,
    modified: Option<SystemTime>,
    // Windows share-read denies writers, truncation, deletion and rename for
    // this handle's lifetime. Arc<DiskIndex> also carries it into merge workers.
    pinned: Option<File>,
}
pub(super) struct Covering {
    authorized: AtomicBool,
    len: u64,
    modified: Option<SystemTime>,
    source: Option<Source>,
}
impl Covering {
    pub(super) fn permits_crc_reuse(&self, file: &File) -> Result<bool> {
        if self.source.as_ref().is_none_or(|s| s.pinned.is_none()) {
            return Ok(false);
        }
        self.usable(file)
    }
    pub fn new(metadata: &std::fs::Metadata) -> Self {
        Self {
            authorized: AtomicBool::new(false),
            len: metadata.len(),
            modified: metadata.modified().ok(),
            source: None,
        }
    }
    pub fn bind_source(&mut self, path: PathBuf, lease: SourceLease) -> Result<()> {
        let metadata = lease.file.metadata()?;
        self.source = Some(Source {
            path,
            len: metadata.len(),
            modified: metadata.modified().ok(),
            pinned: lease.pinned.then_some(lease.file),
        });
        Ok(())
    }
    pub fn authorize(&self) {
        self.authorized.store(true, Ordering::Release);
    }
    pub fn usable(&self, file: &File) -> Result<bool> {
        if !self.authorized.load(Ordering::Acquire) || self.modified.is_none() {
            return Ok(false);
        }
        let Some(source) = &self.source else {
            return Ok(false);
        };
        if source.pinned.is_none() {
            let Some(modified) = source.modified else {
                return Ok(false);
            };
            let metadata = { std::fs::metadata(&source.path)? };
            let Ok(current) = metadata.modified() else {
                return Ok(false);
            };
            if metadata.len() != source.len || current != modified {
                return Err(Error::Corrupt(
                    "covered source changed since bound open".into(),
                ));
            }
        }
        let metadata = { file.metadata()? };
        let Ok(modified) = metadata.modified() else {
            return Ok(false);
        };
        if metadata.len() != self.len || Some(modified) != self.modified {
            return Err(Error::Corrupt(
                "covered index changed since validated open".into(),
            ));
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(windows)]
    use std::sync::Arc;
    #[cfg(windows)]
    #[test]
    fn immutable_handle_lives_until_last_arc_and_existing_writers_are_rejected() {
        struct Temp(PathBuf);
        impl Drop for Temp {
            fn drop(&mut self) {
                let _ = std::fs::remove_file(&self.0);
            }
        }
        let temp = Temp(std::env::temp_dir().join(format!(
            "fdb-source-lease-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_nanos()
        )));
        std::fs::write(&temp.0, b"source").unwrap();
        let lease = Arc::new(SourceLease::open(&temp.0, true).unwrap());
        assert!(lease.pinned);
        let worker = Arc::clone(&lease);
        drop(lease);
        assert!(OpenOptions::new().write(true).open(&temp.0).is_err());
        drop(worker);
        let writer = OpenOptions::new().write(true).open(&temp.0).unwrap();
        assert!(matches!(
            SourceLease::open(&temp.0, true),
            Err(Error::Io(_))
        ));
        drop(writer);
        let fallback = SourceLease::open(&temp.0, false).unwrap();
        assert!(!fallback.pinned);
        assert!(OpenOptions::new().write(true).open(&temp.0).is_ok());
    }
    #[cfg(windows)]
    #[test]
    fn final_path_comparison_ignores_only_case_and_the_extended_prefix() {
        assert!(same_path(r"\\?\C:\Data\run-1.fdb", r"C:\Data\run-1.fdb"));
        assert!(same_path(
            r"\\?\C:\Data\run-1.fdb",
            r"\\?\c:\data\RUN-1.fdb"
        ));
        assert!(same_path(r"\\?\UNC\host\share\run", r"\\host\share\run"));
        assert!(!same_path(
            r"\\?\D:\Target\run-1.fdb",
            r"C:\Alias\run-1.fdb"
        ));
        assert!(!same_path(r"\\?\C:\Data\run-1.fdb", r"C:\DATA~1\run-1.fdb"));
        assert!(!same_path(r"\\?\C:\Data\run-1.fdb", r"C:\Data\run-1.fdb\"));
        assert!(!same_path(
            r"\\?\Volume{0d1f}\run-1.fdb",
            r"C:\Mounted\run-1.fdb"
        ));
    }
    /// A plain path is pinned through any spelling the system resolves to
    /// itself (`..` is resolved by name before the open, as before).
    #[cfg(windows)]
    #[test]
    fn plain_paths_are_pinned_through_every_spelling() {
        let dir = std::env::temp_dir().join(format!("fdb-source-plain-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        let path = dir.join("source");
        std::fs::write(&path, b"source").unwrap();
        let parent = dir.join("sub").join("..").join("source");
        for spelling in [path.clone(), path.canonicalize().unwrap(), parent] {
            let lease = SourceLease::open(&spelling, true).unwrap();
            assert!(lease.pinned, "{spelling:?}");
            assert!(OpenOptions::new().write(true).open(&path).is_err());
        }
        assert!(OpenOptions::new().write(true).open(&path).is_ok());
        std::fs::remove_dir_all(&dir).unwrap();
    }
    #[cfg(windows)]
    #[test]
    fn junction_ancestor_keeps_metadata_guard_instead_of_trusting_path_alias() {
        struct Temp(PathBuf);
        impl Drop for Temp {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let temp =
            Temp(std::env::temp_dir().join(format!("fdb-source-junction-{}", std::process::id())));
        let target = temp.0.join("target");
        let alias = temp.0.join("alias");
        std::fs::create_dir_all(&target).unwrap();
        std::fs::write(target.join("source"), b"source").unwrap();
        let result = std::process::Command::new("cmd.exe")
            .args(["/c", "mklink", "/J"])
            .arg(&alias)
            .arg(&target)
            .output()
            .unwrap();
        assert!(result.status.success(), "{result:?}");
        let path = alias.join("source");
        let lease = SourceLease::open(&path, true).unwrap();
        assert!(!lease.pinned);
        assert!(OpenOptions::new().write(true).open(&path).is_ok());
    }
}
