//! The file operations durability depends on: content syncs, renames,
//! removals and directory syncs. Release builds only perform them. Test
//! builds also report them to `recorder`, which derives the folder states a
//! power loss may leave at each of them.
use crate::Result;
use std::fs::File;
use std::path::Path;

/// `File::sync_all`.
pub(crate) fn sync(file: &File) -> Result<()> {
    file.sync_all()?;
    #[cfg(test)]
    recorder::synced(file);
    Ok(())
}

/// `std::fs::rename`; not durable before `manifest::sync_dir`.
pub(crate) fn rename(from: &Path, to: &Path) -> Result<()> {
    #[cfg(test)]
    if let Some(result) = recorder::renamed(from, to, || std::fs::rename(from, to)) {
        return Ok(result?);
    }
    std::fs::rename(from, to)?;
    Ok(())
}

/// `std::fs::remove_file`; not durable before `manifest::sync_dir`.
pub(crate) fn remove(path: &Path) -> std::io::Result<()> {
    #[cfg(test)]
    if let Some(result) = recorder::removed(path, || std::fs::remove_file(path)) {
        return result;
    }
    std::fs::remove_file(path)
}

#[cfg(test)]
pub(crate) mod recorder;
