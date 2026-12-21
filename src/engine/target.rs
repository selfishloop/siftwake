//! The new folder a backup or a recovery writes. Its publication comes last:
//! a folder left behind half written does not open as a database.
use super::*;
use crate::CancelToken;
use crate::cancel;

/// Bytes copied between two looks at the cancel token.
const PIECE: usize = 1024 * 1024;

pub(super) enum Copy {
    /// CRC of the bytes copied.
    Done(u32),
    /// The source ended early or could not be read.
    Unreadable,
}

pub(super) struct Target {
    pub(super) dir: PathBuf,
    created: bool,
    finished: bool,
}

impl Target {
    /// `to` must be missing or empty, and outside of the database `from`.
    pub(super) fn new(from: &Path, to: &Path) -> Result<Self> {
        let from = from.canonicalize()?;
        let absolute = std::path::absolute(to)?;
        let existing = absolute.ancestors().find(|p| p.exists());
        if let Some(parent) = existing
            && parent.canonicalize()?.starts_with(&from)
        {
            return Err(Error::Invalid(
                "the new folder must be outside of the database folder".into(),
            ));
        }
        let created = !absolute.exists();
        fs::create_dir_all(&absolute)?;
        let dir = absolute.canonicalize()?;
        if fs::read_dir(&dir)?.next().is_some() {
            return Err(Error::Invalid("the new folder is not empty".into()));
        }
        Ok(Self {
            dir,
            created,
            finished: false,
        })
    }

    /// Copies the first `end` bytes of `from`; an error is one of the target
    /// or a cancellation.
    pub(super) fn copy(
        &self,
        from: &Path,
        to: &Path,
        end: u64,
        token: Option<&CancelToken>,
    ) -> Result<Copy> {
        let Ok(source) = File::open(from) else {
            return Ok(Copy::Unreadable);
        };
        let mut file = OpenOptions::new().write(true).create_new(true).open(to)?;
        let mut piece = vec![0; end.min(PIECE as u64) as usize];
        let (mut at, mut state) = (0, !0);
        while at < end {
            cancel::check(token)?;
            let n = (end - at).min(PIECE as u64) as usize;
            if crate::segment::read_at(&source, at, &mut piece[..n]).is_err() {
                return Ok(Copy::Unreadable);
            }
            file.write_all(&piece[..n])?;
            state = format::crc_extend(state, &piece[..n]);
            at += n as u64;
        }
        crate::durable::sync(&file)?;
        Ok(Copy::Done(!state))
    }

    pub(super) fn publish(&self, id: u64, manifest: &Manifest) -> Result<()> {
        manifest::publish(&self.dir, id, manifest)
    }

    /// Keep the folder. The size of its files.
    pub(super) fn finish(&mut self) -> Result<u64> {
        let mut bytes = 0;
        for entry in fs::read_dir(&self.dir)? {
            bytes += entry?.metadata()?.len();
        }
        self.finished = true;
        Ok(bytes)
    }
}

impl Drop for Target {
    /// Removes what an error left. Only this engine's files: the folder was
    /// empty, but another program may have put something there since.
    fn drop(&mut self) {
        if self.finished {
            return;
        }
        for entry in fs::read_dir(&self.dir).into_iter().flatten().flatten() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name == "LOCK"
                || crate::reclaim::owned(&name).is_some()
                || crate::reclaim::temporary(&name)
            {
                let _ = fs::remove_file(entry.path());
            }
        }
        if self.created {
            let _ = fs::remove_dir(&self.dir);
        }
    }
}
