use crate::durable::{File, OpenOptions};
use crate::format::{Batch, MAGIC_V6, append, crc, encode};
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Kind {
    Legacy,
    Run,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Source {
    pub kind: Kind,
    pub id: u64,
    pub end: u64,
    pub checksum: u32,
    pub sequence: u64,
    pub keys: usize,
    /// Its file has the extension of releases before 0.4.1.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub fdb: bool,
}
impl Source {
    /// The file with the documents.
    pub fn file(&self, dir: &Path) -> PathBuf {
        self.path(dir, extension(self.fdb))
    }
    pub fn path(&self, dir: &Path, extension: &str) -> PathBuf {
        let stem = match self.kind {
            Kind::Legacy => "generation",
            Kind::Run => "run",
        };
        dir.join(format!("{stem}-{:016x}.{extension}", self.id))
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Active {
    pub id: u64,
    pub end: u64,
    pub sequence: u64,
    /// As in `Source`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub fdb: bool,
}
impl Active {
    pub fn file(&self, dir: &Path) -> PathBuf {
        path(dir, self.id, extension(self.fdb))
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Manifest {
    pub version: u32,
    pub runs: Vec<Source>,
    pub active: Active,
}

/// Extension of the files that hold documents: runs and logs.
pub(crate) const EXTENSION: &str = "swdb";
/// The same until 0.4.0. Those files keep their name until a merge or a
/// flush replaces them.
pub(crate) const OLD_EXTENSION: &str = "fdb";
fn extension(old: bool) -> &'static str {
    if old { OLD_EXTENSION } else { EXTENSION }
}
/// The document file whose index is `index`.
pub(crate) fn beside(index: &Path) -> PathBuf {
    let old = index.with_extension(OLD_EXTENSION);
    if old.exists() {
        old
    } else {
        index.with_extension(EXTENSION)
    }
}

/// Manifest version: names the extension of every source. Releases before
/// 0.4.1 refuse it as too new.
pub(crate) const VERSION: u32 = 5;
/// Until 0.4.0, 4 when the database held a document above 2 MiB. All their
/// sources have the old extension.
const OLD_VERSIONS: [u32; 2] = [3, 4];

pub(crate) enum Publication {
    Legacy { end: u64 },
    Current(Manifest),
}

pub(crate) fn path(dir: &Path, id: u64, extension: &str) -> PathBuf {
    dir.join(format!("generation-{id:016x}.{extension}"))
}

pub(crate) fn inventory(dir: &Path) -> Result<(Option<u64>, u64)> {
    let mut latest = None;
    let mut maximum = 0;
    for e in std::fs::read_dir(dir)? {
        let name = e?.file_name();
        let name = name.to_string_lossy();
        let Some((stem, suffix)) = name.split_once('.') else {
            continue;
        };
        if let Some(n) = stem
            .strip_prefix("generation-")
            .or_else(|| stem.strip_prefix("run-"))
            && let Ok(id) = u64::from_str_radix(n, 16)
        {
            maximum = maximum.max(id);
            if stem.starts_with("generation-") && suffix == "ready" {
                latest = Some(latest.map_or(id, |n: u64| n.max(id)));
            }
        }
    }
    Ok((latest, maximum))
}

/// Whether a folder without a publication is only a creation that was cut
/// short: `Database::open` writes an empty log before the first publication,
/// so nothing was ever acknowledged. Anything that may hold data says no.
pub(crate) fn unfinished_creation(dir: &Path) -> Result<bool> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with("run-") {
            return Ok(false);
        }
        if !name.starts_with("generation-") {
            continue;
        }
        if name.ends_with(".pending") {
            continue;
        }
        // The empty log of a new database; what a power loss leaves of it is
        // a part of these bytes or zeros.
        let empty = empty_log(0)?;
        let mut bytes = Vec::new();
        File::open(entry.path())?
            .take(empty.len() as u64 + 1)
            .read_to_end(&mut bytes)?;
        if !(name.ends_with(".swdb") || name.ends_with(".fdb"))
            || bytes.len() > empty.len()
            || bytes.iter().zip(&empty).any(|(b, e)| b != e && *b != 0)
        {
            return Ok(false);
        }
    }
    Ok(true)
}
/// The bytes of an active log without transactions.
fn empty_log(sequence: u64) -> Result<Vec<u8>> {
    let mut bytes = MAGIC_V6.to_vec();
    bytes.extend_from_slice(&encode(
        sequence,
        &Batch {
            checkpoint: true,
            changes: vec![],
        },
    )?);
    Ok(bytes)
}

pub(crate) fn read(dir: &Path, id: u64) -> Result<Publication> {
    parse(&read_bytes(dir, id)?, id)
}
/// The bytes of publication `id`, at most one byte past the size limit.
pub(crate) fn read_bytes(dir: &Path, id: u64) -> Result<Vec<u8>> {
    let mut bytes = vec![];
    File::open(path(dir, id, "ready"))?
        .take(16 * 1024 * 1024 + 1)
        .read_to_end(&mut bytes)?;
    Ok(bytes)
}
/// Publication `id` from its bytes, checked as `read` checks it.
pub(crate) fn parse(bytes: &[u8], id: u64) -> Result<Publication> {
    if bytes.len() == 28 && &bytes[..8] == b"FDBREADY" {
        if crc(&bytes[..24]) != u32::from_le_bytes(bytes[24..28].try_into().unwrap())
            || u64::from_le_bytes(bytes[8..16].try_into().unwrap()) != id
        {
            return Err(Error::Corrupt("invalid legacy marker".into()));
        }
        let end = u64::from_le_bytes(bytes[16..24].try_into().unwrap());
        if end < 40 {
            return Err(Error::Corrupt("invalid legacy checkpoint length".into()));
        }
        return Ok(Publication::Legacy { end });
    }
    if bytes.len() >= 8
        && let Some(e) = crate::format::newer_magic(bytes[..8].try_into().unwrap(), b"FDBMAN", 3)
    {
        return Err(e);
    }
    if bytes.len() < 24 || bytes.len() > 16 * 1024 * 1024 || &bytes[..8] != b"FDBMAN03" {
        return Err(Error::Corrupt("invalid manifest header".into()));
    }
    let len = u32::from_le_bytes(bytes[16..20].try_into().unwrap()) as usize;
    if u64::from_le_bytes(bytes[8..16].try_into().unwrap()) != id
        || len.checked_add(24) != Some(bytes.len())
        || crc(&bytes[..bytes.len() - 4])
            != u32::from_le_bytes(bytes[bytes.len() - 4..].try_into().unwrap())
    {
        return Err(Error::Corrupt("manifest checksum/length mismatch".into()));
    }
    let mut m: Manifest =
        serde_json::from_slice(&bytes[20..20 + len]).map_err(|e| Error::Corrupt(e.to_string()))?;
    if m.version > VERSION {
        return Err(Error::FormatTooNew(format!(
            "manifest version {} (this release reads 3 to 5)",
            m.version
        )));
    }
    if OLD_VERSIONS.contains(&m.version) {
        m.active.fdb = true;
        m.runs.iter_mut().for_each(|run| run.fdb = true);
    } else if m.version != VERSION {
        return Err(Error::Corrupt(format!(
            "manifest version {} is not supported by this release (3 to 5)",
            m.version
        )));
    }
    if m.active.id == 0 || m.active.end < 40 || m.active.id > id {
        return Err(Error::Corrupt("invalid manifest active source".into()));
    }
    let mut seen = std::collections::BTreeSet::new();
    for s in &m.runs {
        if s.id == 0
            || s.id > id
            || s.end < 40
            || s.sequence > m.active.sequence
            || !seen.insert((s.kind as u8, s.id))
            || (s.kind == Kind::Legacy && s.id == m.active.id)
        {
            return Err(Error::Corrupt("invalid manifest source list".into()));
        }
    }
    Ok(Publication::Current(m))
}

#[cfg(unix)]
pub(crate) fn sync_dir(dir: &Path) -> Result<()> {
    File::open(dir)?.sync_all()?;
    #[cfg(test)]
    crate::durable::recorder::directory_synced(dir);
    Ok(())
}
#[cfg(not(unix))]
pub(crate) fn sync_dir(_dir: &Path) -> Result<()> {
    #[cfg(test)]
    crate::durable::recorder::directory_synced(_dir);
    Ok(())
}

#[cfg(windows)]
fn publish_ready(pending: &Path, ready: &Path) -> Result<()> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn MoveFileExW(existing: *const u16, new: *const u16, flags: u32) -> i32;
    }
    let wide = |path: &Path| -> Result<Vec<u16>> {
        let parent = path
            .parent()
            .ok_or_else(|| Error::Invalid("publication parent".into()))?;
        let name = path
            .file_name()
            .ok_or_else(|| Error::Invalid("publication name".into()))?;
        // canonicalize supplies extended-length Windows paths, as std::fs
        // already does for long paths. Only the not-yet-existing leaf is joined.
        let absolute = parent.canonicalize()?.join(name);
        let mut value: Vec<_> = absolute.as_os_str().encode_wide().collect();
        if value.contains(&0) {
            return Err(Error::Invalid("NUL in publication path".into()));
        }
        value.push(0);
        Ok(value)
    };
    let from = wide(pending)?;
    let to = wide(ready)?;
    // No replacement/cross-volume copy: IDs are unique. Request the completed
    // namespace move before obsolete sources can be reclaimed (WRITE_THROUGH).
    // SAFETY: both pointers reference NUL-terminated buffers alive for this call.
    if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), 8) } == 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(())
}
#[cfg(not(windows))]
fn publish_ready(pending: &Path, ready: &Path) -> Result<()> {
    std::fs::rename(pending, ready)?;
    Ok(())
}

pub(crate) fn publish(dir: &Path, id: u64, manifest: &Manifest) -> Result<()> {
    prepare(dir, id, manifest)?;
    commit(dir, id)
}

/// Writes the publication under its pending name. After an error nothing is
/// published and the pending file is removed.
pub(crate) fn prepare(dir: &Path, id: u64, manifest: &Manifest) -> Result<()> {
    let result = write_pending(dir, id, manifest);
    if result.is_err() {
        let _ = std::fs::remove_file(path(dir, id, "pending"));
    }
    result
}

fn write_pending(dir: &Path, id: u64, manifest: &Manifest) -> Result<()> {
    let payload = serde_json::to_vec(manifest)?;
    if payload.len() > 16 * 1024 * 1024 - 24 {
        return Err(Error::Invalid("manifest exceeds 16 MiB".into()));
    }
    let mut bytes = b"FDBMAN03".to_vec();
    bytes.extend_from_slice(&id.to_le_bytes());
    bytes.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    bytes.extend_from_slice(&payload);
    bytes.extend_from_slice(&crc(&bytes).to_le_bytes());
    let pending = path(dir, id, "pending");
    let mut f = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&pending)?;
    f.write_all(&bytes)?;
    {
        crate::durable::sync(&f)?;
    }
    crate::durable::close(f);
    // This publication and all it refers to, before it gets its name.
    crate::durable::settle()?;
    // The names of the files this publication refers to must not be lost
    // while its own survives. No-op on Windows, where the write-through
    // rename of a journaled file system covers them.
    sync_dir(dir)
}

/// Gives a prepared publication its final name: the commit boundary. After
/// an error only a new open can tell whether it reached the disk.
pub(crate) fn commit(dir: &Path, id: u64) -> Result<()> {
    let pending = path(dir, id, "pending");
    let ready = path(dir, id, "ready");
    #[cfg(test)]
    crate::durable::fault::check(
        Some(&pending),
        crate::durable::fault::Operation::Name,
        "publish",
    )?;
    #[cfg(test)]
    if let Some(result) =
        crate::durable::recorder::renamed(&pending, &ready, || {
            match publish_ready(&pending, &ready) {
                Ok(()) => Ok(()),
                Err(Error::Io(e)) => Err(e),
                Err(e) => Err(std::io::Error::other(e)),
            }
        })
    {
        result?;
        return sync_dir(dir);
    }
    publish_ready(&pending, &ready)?;
    sync_dir(dir)
}

pub(crate) fn new_active(dir: &Path, id: u64, sequence: u64) -> Result<(File, Active)> {
    new_active_with_reader(dir, id, sequence, false).map(|(log, _, active)| (log, active))
}

/// `new_active`, with a second, read-only handle when `reader`. It is opened
/// while the file is still empty: on Windows opening a file with data in it
/// costs far more (the scan on open), even one just written by this process.
pub(crate) fn new_active_with_reader(
    dir: &Path,
    id: u64,
    sequence: u64,
    reader: bool,
) -> Result<(File, Option<File>, Active)> {
    let path = path(dir, id, EXTENSION);
    let mut log = OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .open(&path)?;
    let read = if reader {
        Some(File::open(&path)?)
    } else {
        None
    };
    log.write_all(MAGIC_V6)?;
    append(
        &mut log,
        &encode(
            sequence,
            &Batch {
                checkpoint: true,
                changes: vec![],
            },
        )?,
    )?;
    let end = log.metadata()?.len();
    Ok((
        log,
        read,
        Active {
            id,
            end,
            sequence,
            fdb: false,
        },
    ))
}
