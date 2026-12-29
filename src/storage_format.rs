//! Storage format of a database folder, read without opening or locking it,
//! so a host can tell whether this release can open the folder before it
//! tries.
use crate::format::{MAGIC, MAGIC_V3, MAGIC_V4, MAGIC_V5, MAGIC_V6, MAGIC_V7, unsupported_magic};
use crate::manifest::{self, Publication};
use crate::{Error, Result};
use std::io::Read;
use std::path::Path;

/// Newest storage format this release writes; it reads every earlier one.
///
/// - 1: releases up to 0.3.1. Run sources FDBLOG01, FDBLOG03 or FDBLOG04,
///   manifest version 3 or 4.
/// - 2: 0.3.2 on. Maintenance writes run sources with a payload dictionary
///   (FDBLOG05), which releases before 0.3.2 cannot read.
/// - 3: 0.4.1 on. Logs (FDBLOG06) and run sources (FDBLOG06, FDBLOG07) hold
///   documents in a shorter form, which releases before 0.4.1 cannot read.
///   Manifest version 5; the files of both end in `.swdb`.
///
/// A new format must also raise the manifest version (or the run source
/// magic), so releases from 0.3.3 on refuse it at open with
/// [`Error::FormatTooNew`] instead of failing on later reads.
pub const FORMAT_VERSION: u32 = 3;

/// Storage format of the database in `dir`: the newest format any of its
/// published sources needs, or 0 when the folder holds no database yet.
/// Reads the current manifest and the first bytes of each source; does not
/// lock, write or repair anything, so it may run while another process has
/// the database open. A database newer than this release is
/// [`Error::FormatTooNew`]; a missing folder is an I/O error.
pub fn storage_format(dir: &Path) -> Result<u32> {
    // Maintenance may publish a new manifest and remove old sources between
    // our reads; read again from the new manifest.
    let mut attempts = 0;
    loop {
        match probe(dir) {
            Err(Error::Io(e)) if e.kind() == std::io::ErrorKind::NotFound && attempts < 3 => {
                if !dir.is_dir() {
                    return Err(Error::Io(e));
                }
                attempts += 1;
            }
            result => return result,
        }
    }
}

fn probe(dir: &Path) -> Result<u32> {
    let (latest, maximum) = manifest::inventory(dir)?;
    let Some(id) = latest else {
        if maximum != 0 {
            return Err(Error::Corrupt(
                "source files exist without publication marker".into(),
            ));
        }
        return Ok(0);
    };
    match manifest::read(dir, id)? {
        Publication::Legacy { .. } => source_format(&manifest::path(dir, id, "swdb")),
        Publication::Current(m) => {
            let named = if m.version == manifest::VERSION { 3 } else { 1 };
            let mut format = source_format(&m.active.file(dir))?;
            for run in &m.runs {
                format = format.max(source_format(&run.file(dir))?);
            }
            Ok(format.max(named))
        }
    }
}

fn source_format(path: &Path) -> Result<u32> {
    let mut magic = [0u8; 8];
    crate::durable::File::open(path)?
        .read_exact(&mut magic)
        .map_err(|e| crate::durable::short_read(e, "truncated file header"))?;
    if &magic == MAGIC || &magic == MAGIC_V3 || &magic == MAGIC_V4 {
        Ok(1)
    } else if &magic == MAGIC_V5 {
        Ok(2)
    } else if &magic == MAGIC_V6 || &magic == MAGIC_V7 {
        Ok(3)
    } else {
        Err(unsupported_magic(&magic))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Database;
    use crate::format::crc;
    use crate::reclaim::tests::{Temp, put};

    fn too_new<T>(result: Result<T>) -> bool {
        matches!(result, Err(Error::FormatTooNew(_)))
    }

    /// Rewrites the current manifest with `edit` applied to its JSON, sealed
    /// again so only the change itself is wrong.
    fn reseal_manifest(dir: &Path, edit: impl FnOnce(&mut serde_json::Value)) {
        let id = manifest::inventory(dir).unwrap().0.unwrap();
        let path = manifest::path(dir, id, "ready");
        let bytes = std::fs::read(&path).unwrap();
        let len = u32::from_le_bytes(bytes[16..20].try_into().unwrap()) as usize;
        let mut json: serde_json::Value = serde_json::from_slice(&bytes[20..20 + len]).unwrap();
        edit(&mut json);
        let body = serde_json::to_vec(&json).unwrap();
        let mut out = bytes[..16].to_vec();
        out.extend_from_slice(&(body.len() as u32).to_le_bytes());
        out.extend_from_slice(&body);
        let checksum = crc(&out);
        out.extend_from_slice(&checksum.to_le_bytes());
        std::fs::write(&path, out).unwrap();
    }

    fn files(dir: &Path) -> Vec<(String, Vec<u8>)> {
        let mut all: Vec<_> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.file_name().unwrap() != "LOCK")
            .map(|p| {
                let bytes = std::fs::read(&p).unwrap();
                (p.file_name().unwrap().to_string_lossy().into_owned(), bytes)
            })
            .collect();
        all.sort();
        all
    }

    #[test]
    fn folders_report_the_format_their_sources_need() {
        let t = Temp::new();
        assert!(matches!(
            storage_format(&t.0.join("missing")),
            Err(Error::Io(e)) if e.kind() == std::io::ErrorKind::NotFound
        ));
        std::fs::create_dir_all(&t.0).unwrap();
        assert_eq!(storage_format(&t.0).unwrap(), 0);

        let mut db = Database::open(&t.0).unwrap();
        // Readable while the database is open, before any run exists.
        assert_eq!(storage_format(&t.0).unwrap(), 3);
        db.commit(vec![put("a")]).unwrap();
        db.flush().unwrap();
        assert_eq!(storage_format(&t.0).unwrap(), 3);

        drop(db);
        assert_eq!(storage_format(&t.0).unwrap(), 3);
    }

    #[test]
    fn newer_formats_are_refused_before_anything_changes() {
        // A later manifest version.
        let t = Temp::new();
        let mut db = Database::open(&t.0).unwrap();
        db.commit(vec![put("a")]).unwrap();
        db.flush().unwrap();
        drop(db);
        reseal_manifest(&t.0, |m| m["version"] = 6.into());
        let before = files(&t.0);
        assert!(too_new(storage_format(&t.0)));
        let error = Database::open(&t.0).err();
        assert!(matches!(error, Some(Error::FormatTooNew(_))), "{error:?}");
        assert_eq!(files(&t.0), before);

        // A later manifest magic.
        let t = Temp::new();
        drop(Database::open(&t.0).unwrap());
        let id = manifest::inventory(&t.0).unwrap().0.unwrap();
        let ready = manifest::path(&t.0, id, "ready");
        let mut bytes = std::fs::read(&ready).unwrap();
        bytes[..8].copy_from_slice(b"FDBMAN04");
        std::fs::write(&ready, bytes).unwrap();
        assert!(too_new(storage_format(&t.0)));
        let error = Database::open(&t.0).err();
        assert!(matches!(error, Some(Error::FormatTooNew(_))), "{error:?}");

        // A later run source magic, and an unknown one.
        let t = Temp::new();
        let mut db = Database::open(&t.0).unwrap();
        db.commit(vec![put("a")]).unwrap();
        db.flush().unwrap();
        drop(db);
        let run = std::fs::read_dir(&t.0)
            .unwrap()
            .map(|e| e.unwrap().path())
            .find(|p| {
                let name = p.file_name().unwrap().to_string_lossy().into_owned();
                name.starts_with("run-") && name.ends_with(".swdb")
            })
            .unwrap();
        let mut bytes = std::fs::read(&run).unwrap();
        bytes[..8].copy_from_slice(b"FDBLOG08");
        std::fs::write(&run, &bytes).unwrap();
        // Sealed as a newer release would write it: the manifest checksum
        // covers the new magic.
        let checksum = crc(&bytes);
        reseal_manifest(&t.0, |m| m["runs"][0]["checksum"] = checksum.into());
        let before = files(&t.0);
        assert!(too_new(storage_format(&t.0)));
        let error = Database::open(&t.0).err();
        assert!(matches!(error, Some(Error::FormatTooNew(_))), "{error:?}");
        assert_eq!(files(&t.0), before);
        bytes[..8].copy_from_slice(b"FDBLOGZZ");
        std::fs::write(&run, &bytes).unwrap();
        assert!(matches!(storage_format(&t.0), Err(Error::Corrupt(_))));
        assert!(matches!(
            Database::open(&t.0).err(),
            Some(Error::Corrupt(_))
        ));
    }

    #[test]
    fn only_later_members_of_a_family_are_newer() {
        use crate::format::newer_magic;
        assert!(newer_magic(b"FDBLOG08", b"FDBLOG", 7).is_some());
        assert!(newer_magic(b"FDBLOG99", b"FDBLOG", 7).is_some());
        assert!(newer_magic(b"FDBLOG07", b"FDBLOG", 7).is_none());
        assert!(newer_magic(b"FDBLOG01", b"FDBLOG", 7).is_none());
        assert!(newer_magic(b"FDBLOG+6", b"FDBLOG", 7).is_none());
        assert!(newer_magic(b"FDBLOG 6", b"FDBLOG", 7).is_none());
        assert!(newer_magic(b"FDBMAN04", b"FDBLOG", 7).is_none());
        assert!(newer_magic(b"FDBMAN04", b"FDBMAN", 3).is_some());
    }
}
