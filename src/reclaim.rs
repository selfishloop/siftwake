//! Unlink only obsolete engine-owned files after a checked publication.
//! No source rewriting, recursion, guessed names, or fallback to older roots.
use crate::{
    ReclaimStats, Result,
    manifest::{self, Kind},
};
use std::{collections::BTreeSet, fs, path::Path};

pub(crate) fn owned(name: &str) -> Option<(Kind, u64, &str)> {
    let (kind, tail) = if let Some(tail) = name.strip_prefix("generation-") {
        (Kind::Legacy, tail)
    } else {
        (Kind::Run, name.strip_prefix("run-")?)
    };
    let (digits, suffix) = tail.split_once('.')?;
    if digits.len() != 16
        || !digits
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return None;
    }
    let id = u64::from_str_radix(digits, 16).ok().filter(|id| *id != 0)?;
    match suffix {
        "swdb" | "fdb" | "idx" | "records04.idx" | "vfy" | "svfy" | "rmp" | "words.idx"
        | "grams.idx" | "order.idx" | "seal.idx" | "masks.idx" => {}
        "ready" | "pending" if kind == Kind::Legacy => {}
        // SWSRT001 field order cache: `sort-<crc32 of the field, 8 hex>.idx`.
        _ if kind == Kind::Run && sort_cache(suffix) => {}
        _ => return None,
    }
    Some((kind, id, suffix))
}

fn sort_cache(suffix: &str) -> bool {
    suffix
        .strip_prefix("sort-")
        .and_then(|s| s.strip_suffix(".idx"))
        .is_some_and(|h| {
            h.len() == 8
                && h.bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        })
}

fn decimal(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}
pub(crate) fn temporary(name: &str) -> bool {
    temporary_of(name).is_some()
}
/// Whether `name` is a scratch file, and of which run or generation.
fn temporary_of(name: &str) -> Option<Option<(Kind, u64)>> {
    if let Some(input) = name
        .strip_prefix("input-")
        .and_then(|s| s.strip_suffix(".tmp"))
    {
        return input
            .split_once('-')
            .is_some_and(|(pid, n)| decimal(pid) && decimal(n))
            .then_some(None);
    }
    let (stem, suffix) = name.split_once('.')?;
    // Reuse the exact lowercase engine source stem allowlist, never a prefix
    // glob that could eat user notes or a real .swdb/.idx/.ready file.
    let (kind, id) = owned(&format!("{stem}.swdb")).map(|(kind, id, _)| (kind, id))?;
    let build = suffix.strip_prefix("build-")?;
    let (build, spill) = build
        .split_once('.')
        .map_or((build, None), |(b, s)| (b, Some(s)));
    let build = build
        .strip_suffix("-records")
        .or_else(|| build.strip_suffix("-postings"))
        .unwrap_or(build);
    let parts: Vec<_> = build.split('-').collect();
    if parts.len() != 3 || !parts.iter().all(|s| decimal(s)) {
        return None;
    }
    spill
        .is_none_or(|s| {
            s.strip_prefix("spill-stage-")
                .or_else(|| s.strip_prefix("spill-"))
                .is_some_and(decimal)
        })
        .then_some(Some((kind, id)))
}

/// Removes scratch files that a crash left. Call only under the exclusive DB
/// lock, with no merge, flush or intake under way; a surviving snapshot holds
/// that same lock, so this cannot remove another live handle's scratch files.
/// `building`: runs whose caches a worker is building now. Their files are
/// in use, and may be renamed or gone between the listing and the removal.
pub(crate) fn collect_open_temporaries(
    dir: &Path,
    building: &BTreeSet<u64>,
) -> Result<ReclaimStats> {
    let mut stats = ReclaimStats::default();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let Some(of) = entry.file_name().to_str().and_then(temporary_of) else {
            continue;
        };
        if of.is_some_and(|(kind, id)| kind == Kind::Run && building.contains(&id)) {
            continue;
        }
        let metadata = fs::symlink_metadata(entry.path())?;
        if !metadata.is_file() || metadata.file_type().is_symlink() {
            continue;
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            if metadata.file_attributes() & 0x400 != 0 {
                continue;
            }
        }
        crate::durable::remove(&entry.path())?;
        stats.removed_files += 1;
        stats.reclaimed_bytes += metadata.len();
    }
    Ok(stats)
}

pub(crate) fn collect(
    dir: &Path,
    generation: u64,
    live: &BTreeSet<(Kind, u64)>,
) -> Result<ReclaimStats> {
    collect_with(dir, generation, live, |stage, _| {
        #[cfg(test)]
        if std::env::var("FDB_TEST_RECLAIM_STAGE").ok().as_deref() == Some(stage) {
            let marker = std::env::var_os("FDB_TEST_RECLAIM_MARKER").unwrap();
            fs::write(marker, stage)?;
            loop {
                std::thread::park();
            }
        }
        let _ = stage;
        Ok(())
    })
}

/// A `collect` to run. What it may remove stays removable: a later
/// publication, merge or snapshot never takes up an ID that was obsolete, and
/// new IDs are above `generation`.
pub(crate) struct Removal {
    pub(crate) dir: std::path::PathBuf,
    pub(crate) generation: u64,
    pub(crate) live: BTreeSet<(Kind, u64)>,
    pub(crate) turn: Turn,
}
/// One removal at a time in a database: on Windows a file that another one is
/// removing can be refused rather than not found.
pub(crate) type Turn = std::sync::Arc<std::sync::Mutex<()>>;
impl Removal {
    pub(crate) fn run(&self) -> Result<ReclaimStats> {
        let _turn = self.turn.lock().unwrap_or_else(|e| e.into_inner());
        collect(&self.dir, self.generation, &self.live)
    }
}
/// The newest removal not started yet; it covers those before it.
pub(crate) type NextRemoval = std::sync::Arc<std::sync::Mutex<Option<Removal>>>;

fn collect_with(
    dir: &Path,
    generation: u64,
    live: &BTreeSet<(Kind, u64)>,
    mut after: impl FnMut(&str, &ReclaimStats) -> Result<()>,
) -> Result<ReclaimStats> {
    let root = dir.canonicalize()?;
    let mut stats = ReclaimStats::default();
    let mut busy = None;
    // Retire old roots first. A failed/interrupted cleanup always leaves the
    // latest checked root in place, never a surviving old root selecting a
    // partially deleted generation. Two directory passes bound scratch memory.
    for markers in [true, false] {
        for entry in fs::read_dir(&root)? {
            let entry = entry?;
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            let Some((kind, id, suffix)) = owned(name) else {
                continue;
            };
            if id >= generation || (suffix == "ready") != markers {
                continue;
            }
            if !markers && live.contains(&(kind, id)) {
                continue;
            }
            let path = root.join(name);
            debug_assert_eq!(path.parent(), Some(root.as_path()));
            // Not followed through a link, as `symlink_metadata`; on Windows
            // from the directory listing itself, without opening the file.
            let metadata = entry.metadata()?;
            if !metadata.is_file() || metadata.file_type().is_symlink() {
                continue;
            }
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                if metadata.file_attributes() & 0x400 != 0 {
                    continue;
                }
            }
            match crate::durable::remove(&path).map_err(crate::Error::from) {
                // The others need not wait for it, only for the markers.
                Err(e) if !markers && in_use(&e) => {
                    busy.get_or_insert(e);
                    continue;
                }
                other => other?,
            }
            stats.removed_files += 1;
            stats.reclaimed_bytes += metadata.len();
            after(if markers { "marker" } else { "file" }, &stats)?;
        }
        // Only the markers have to be gone before anything else is removed. A
        // file that comes back after a power loss is removed by the next pass.
        if markers {
            manifest::sync_dir(&root)?;
        }
        after(
            if markers {
                "markers_done"
            } else {
                "files_done"
            },
            &stats,
        )?;
    }
    // Unpublished IDs at/above the current root are left until the next
    // successful publication. This preserves the allocator high-water mark
    // across a close/reopen without a new durable format/counter.
    busy.map_or(Ok(stats), Err)
}

/// Whether Windows refused to remove a file because it is open somewhere: in
/// another program, or on a thread that dropped the last use of its run and
/// has yet to close it. A later removal succeeds.
pub(crate) fn in_use(e: &crate::Error) -> bool {
    const SHARING_VIOLATION: i32 = 32;
    cfg!(windows) && matches!(e, crate::Error::Io(e) if e.raw_os_error() == Some(SHARING_VIOLATION))
}

/// Test stage: after an unlisted order cache is removed, a child process
/// started with `FDB_TEST_REMOVAL_MARKER` signals and waits to be killed.
#[cfg(test)]
pub(crate) fn after_cache_removal() {
    if let Some(marker) = std::env::var_os("FDB_TEST_REMOVAL_MARKER") {
        std::fs::write(marker, b"removed").unwrap();
        loop {
            std::thread::sleep(std::time::Duration::from_secs(1));
        }
    }
}

#[cfg(test)]
pub(crate) mod tests;
