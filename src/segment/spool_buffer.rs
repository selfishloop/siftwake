//! The bytes of a builder spool: in memory up to `MEMORY`, then in the
//! spool file. A commit's spools fit in memory, so a commit creates, reads
//! and removes no spool files; merges spill to the file as before. The entry
//! format and its checks are the spool's own and do not change.
use super::*;
use std::io::{BufReader, Cursor, Read};

/// Spool bytes kept in memory before the spool file is created.
pub(super) const MEMORY: usize = 128 * 1024;

pub(super) struct Spool {
    path: PathBuf,
    state: State,
    spilled: bool,
}

enum State {
    Memory(Vec<u8>),
    File(BufWriter<File>),
    Drained,
}

pub(super) enum Reader {
    Memory(Cursor<Vec<u8>>),
    File(BufReader<File>),
}

impl Read for Reader {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self {
            Self::Memory(cursor) => cursor.read(buf),
            Self::File(file) => file.read(buf),
        }
    }
}

impl Spool {
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            state: State::Memory(Vec::new()),
            spilled: false,
        }
    }

    pub fn write_all(&mut self, bytes: &[u8]) -> Result<()> {
        if let State::Memory(buffer) = &self.state
            && buffer.len() + bytes.len() > MEMORY
        {
            self.spill()?;
        }
        match &mut self.state {
            State::Memory(buffer) => buffer.extend_from_slice(bytes),
            State::File(writer) => writer.write_all(bytes)?,
            State::Drained => return Err(Error::Invalid("builder spool drained".into())),
        }
        Ok(())
    }

    /// Move the bytes held in memory into the spool file.
    fn spill(&mut self) -> Result<()> {
        let State::Memory(buffer) = &self.state else {
            return Ok(());
        };
        let file = OpenOptions::new()
            .create_new(true)
            .read(true)
            .write(true)
            .open(&self.path)?;
        self.spilled = true;
        let mut writer = BufWriter::with_capacity(8 * 1024, file);
        writer.write_all(buffer)?;
        self.state = State::File(writer);
        Ok(())
    }

    /// Every byte written, from the start; the spool takes no more writes.
    pub fn reader(&mut self) -> Result<Reader> {
        match std::mem::replace(&mut self.state, State::Drained) {
            State::Memory(buffer) => Ok(Reader::Memory(Cursor::new(buffer))),
            State::File(writer) => {
                let mut file = writer.into_inner().map_err(|e| Error::Io(e.into_error()))?;
                file.seek(SeekFrom::Start(0))?;
                Ok(Reader::File(BufReader::with_capacity(8 * 1024, file)))
            }
            State::Drained => Err(Error::Invalid("builder spool drained".into())),
        }
    }

    /// The spool file with every byte written so far, created if the bytes
    /// were still in memory.
    #[cfg(test)]
    pub fn file_path(&mut self) -> PathBuf {
        self.spill().unwrap();
        if let State::File(writer) = &mut self.state {
            writer.flush().unwrap();
        }
        self.path.clone()
    }

    /// The bytes held in memory (none once spilled).
    #[cfg(test)]
    pub fn memory(&mut self) -> Option<&mut Vec<u8>> {
        match &mut self.state {
            State::Memory(buffer) => Some(buffer),
            _ => None,
        }
    }

    #[cfg(test)]
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for Spool {
    fn drop(&mut self) {
        self.state = State::Drained;
        if self.spilled {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn path() -> PathBuf {
        std::env::temp_dir().join(format!(
            "fdb-spool-buffer-{}-{}.build-records",
            std::process::id(),
            TEMP.fetch_add(1, Ordering::Relaxed)
        ))
    }

    fn all(spool: &mut Spool) -> Vec<u8> {
        let mut bytes = Vec::new();
        spool.reader().unwrap().read_to_end(&mut bytes).unwrap();
        bytes
    }

    #[test]
    fn small_spools_stay_in_memory_and_large_ones_spill_once() {
        let chunk: Vec<u8> = (0..1000u32).map(|n| (n * 7) as u8).collect();
        let mut small = Spool::new(path());
        for _ in 0..MEMORY / chunk.len() {
            small.write_all(&chunk).unwrap();
        }
        assert!(small.memory().is_some());
        assert!(!small.path().exists(), "no file below the limit");
        assert_eq!(all(&mut small), chunk.repeat(MEMORY / chunk.len()));
        assert!(small.write_all(b"x").is_err(), "drained");

        let mut large = Spool::new(path());
        let count = 3 * MEMORY / chunk.len();
        for _ in 0..count {
            large.write_all(&chunk).unwrap();
        }
        assert!(large.memory().is_none());
        let file = large.path().to_path_buf();
        assert!(file.exists());
        assert_eq!(all(&mut large), chunk.repeat(count));
        drop(large);
        assert!(!file.exists(), "the spilled file is removed");
    }
}
