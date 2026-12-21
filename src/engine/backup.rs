//! A consistent copy of an open database, taken from a snapshot. The snapshot
//! keeps its files, so commits and maintenance go on during the copy.
use super::target::{Copy, Target};
use super::*;
use crate::CancelToken;

/// What `Snapshot::backup` wrote.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct BackupReport {
    pub documents: u64,
    /// The commit the copy ends with.
    pub sequence: u64,
    /// With the main indexes; the other caches are built after an open.
    pub bytes: u64,
}

impl Snapshot {
    /// Copy this snapshot's documents into `to`, a missing or empty folder
    /// that then opens as a database of its own. Every file is compared with
    /// its checksum on the way; a damaged one is [`Error::Damaged`], see
    /// [`crate::recover`]. After an error the new files are removed.
    pub fn backup(
        &self,
        to: impl AsRef<Path>,
        cancel: Option<&CancelToken>,
    ) -> Result<BackupReport> {
        let view = self.view();
        if (view.runs.iter()).any(|r| r.source.kind == Kind::Legacy) {
            return Err(Error::Invalid(
                "a database written before 0.3 cannot be backed up".into(),
            ));
        }
        let mut target = Target::new(&view.dir, to.as_ref())?;
        for Run { source, .. } in &view.runs {
            let from = source.path(&view.dir, "fdb");
            let to = source.path(&target.dir, "fdb");
            match target.copy(&from, &to, source.end, cancel)? {
                Copy::Done(checksum) if checksum == source.checksum => {}
                _ => return Err(damaged(&from)),
            }
            // The index holds the checksum of each document: with it, later
            // damage to the copy costs one document and not a whole commit.
            for suffix in ["idx", "records04.idx"] {
                let from = source.path(&view.dir, suffix);
                let Ok(size) = fs::metadata(&from).map(|m| m.len()) else {
                    continue;
                };
                let to = source.path(&target.dir, suffix);
                if matches!(target.copy(&from, &to, size, cancel)?, Copy::Unreadable) && to.exists()
                {
                    fs::remove_file(&to)?;
                }
            }
        }
        // The writer may have appended later commits to the same log.
        let active = &view.active;
        let from = manifest::path(&view.dir, active.id, "fdb");
        let to = manifest::path(&target.dir, active.id, "fdb");
        let end = format::log_end(&view.log, active.end, active.sequence, view.sequence)
            .map_err(|_| damaged(&from))?;
        if matches!(target.copy(&from, &to, end, cancel)?, Copy::Unreadable) {
            return Err(damaged(&from));
        }
        let last = format::check_log(&mut File::open(&to)?, active.end, |_, _| Ok(()));
        if !last.is_ok_and(|sequence| sequence == view.sequence) {
            return Err(damaged(&from));
        }
        target.publish(
            view.generation,
            &Manifest {
                version: if view.large_documents {
                    manifest::LARGE_DOCUMENTS_VERSION
                } else {
                    manifest::VERSION
                },
                runs: view.descriptors(),
                active: active.clone(),
            },
        )?;
        Ok(BackupReport {
            documents: view.count as u64,
            sequence: view.sequence,
            bytes: target.finish()?,
        })
    }
}

fn damaged(path: &Path) -> Error {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    Error::Damaged(format!("file {name}"))
}
