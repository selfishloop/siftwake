//! Bytes a builder sets aside and reads back once, in order: in memory up to
//! a limit, then in a file that goes away with the spool. A small build
//! creates, reads and removes no such files. The length and CRC of everything
//! written stay in memory and must match what is read back.
use crate::durable::{File, OpenOptions};
use crate::format::crc_extend;
use crate::{Error, Result};
use std::io::{BufWriter, Read, Seek, SeekFrom, Write};
use std::path::PathBuf;

/// Spool bytes kept in memory before the spool file is created.
pub(crate) const MEMORY: usize = 128 * 1024;

pub(crate) struct Spool {
    path: PathBuf,
    limit: usize,
    state: State,
    spilled: bool,
    len: u64,
    crc: u32,
}

enum State {
    Memory(Vec<u8>),
    File(BufWriter<File>),
    /// Written, without an open handle.
    Closed,
    Drained,
}

impl Spool {
    pub fn new(path: PathBuf) -> Self {
        Self::with_limit(path, MEMORY)
    }
    pub fn with_limit(path: PathBuf, limit: usize) -> Self {
        Self {
            path,
            limit,
            state: State::Memory(Vec::new()),
            spilled: false,
            len: 0,
            crc: !0,
        }
    }

    pub fn write_all(&mut self, bytes: &[u8]) -> Result<()> {
        if let State::Memory(buffer) = &self.state
            && buffer.len() + bytes.len() > self.limit
        {
            self.spill()?;
        }
        match &mut self.state {
            State::Memory(buffer) => buffer.extend_from_slice(bytes),
            State::File(writer) => writer.write_all(bytes)?,
            _ => return Err(Error::Invalid("builder spool drained".into())),
        }
        self.len += bytes.len() as u64;
        self.crc = crc_extend(self.crc, bytes);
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

    /// Bytes this spool holds in memory.
    pub fn in_memory(&self) -> usize {
        match &self.state {
            State::Memory(buffer) => buffer.len(),
            _ => 0,
        }
    }

    /// Gives up the open file, for a builder with many spools; reading opens
    /// it again. Takes no more writes when there was one.
    pub fn close(&mut self) -> Result<()> {
        if let State::File(writer) = &mut self.state {
            writer.flush()?;
            self.state = State::Closed;
        }
        Ok(())
    }

    /// Every byte written, from the start; the spool takes no more writes.
    /// `buffer` bytes of a file are read at a time. Reopening a file just
    /// written can stall on Windows, so its open handle is used when kept.
    pub fn reader(&mut self, buffer: usize) -> Result<Reader> {
        let (file, window) = match std::mem::replace(&mut self.state, State::Drained) {
            State::Memory(bytes) => (None, bytes),
            State::File(writer) => {
                let mut file = writer.into_inner().map_err(|e| Error::Io(e.into_error()))?;
                file.seek(SeekFrom::Start(0))?;
                (Some(file), Vec::new())
            }
            State::Closed => (Some(File::open(&self.path)?), Vec::new()),
            State::Drained => return Err(Error::Invalid("builder spool drained".into())),
        };
        let mut reader = Reader {
            left: self.len,
            state: !0,
            expected: self.crc,
            buffer: buffer.max(1),
            at: 0,
            window,
            file,
        };
        match &reader.file {
            Some(file) if file.metadata()?.len() != self.len => {
                return Err(corrupt("length"));
            }
            Some(_) => {}
            None => {
                if reader.window.len() as u64 != self.len
                    || crc_extend(!0, &reader.window) != self.crc
                {
                    return Err(corrupt("checksum"));
                }
                reader.left = 0;
            }
        }
        Ok(reader)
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
    pub fn path(&self) -> &std::path::Path {
        &self.path
    }
}

impl Drop for Spool {
    fn drop(&mut self) {
        // Removed before it is closed, as a stage file.
        if self.spilled && std::fs::remove_file(&self.path).is_err() {
            self.state = State::Drained;
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

fn corrupt(what: &str) -> Error {
    Error::Corrupt(format!("builder spool {what}"))
}

/// Reads a spool once. The checksum is compared when the last bytes are
/// loaded: a consumer reads to `is_empty` before it uses what it built.
pub(crate) struct Reader {
    file: Option<File>,
    window: Vec<u8>,
    at: usize,
    buffer: usize,
    /// Bytes not in the window yet.
    left: u64,
    state: u32,
    expected: u32,
}

impl Reader {
    fn fill(&mut self) -> Result<()> {
        let Some(file) = self.file.as_mut().filter(|_| self.left != 0) else {
            return Err(corrupt("ends early"));
        };
        let n = self.left.min(self.buffer as u64) as usize;
        self.window.resize(n, 0);
        file.read_exact(&mut self.window)
            .map_err(|e| match e.kind() {
                std::io::ErrorKind::UnexpectedEof => corrupt("shortened while reading"),
                _ => Error::Io(e),
            })?;
        self.at = 0;
        self.left -= n as u64;
        self.state = crc_extend(self.state, &self.window);
        if self.left == 0 && self.state != self.expected {
            return Err(corrupt("checksum"));
        }
        Ok(())
    }
    pub fn is_empty(&self) -> bool {
        self.at == self.window.len() && self.left == 0
    }
    #[inline]
    pub fn byte(&mut self) -> Result<u8> {
        if self.at == self.window.len() {
            self.fill()?;
        }
        let byte = self.window[self.at];
        self.at += 1;
        Ok(byte)
    }
    #[inline]
    pub fn varint(&mut self) -> Result<u64> {
        let mut value = 0;
        for shift in (0..64).step_by(7) {
            let byte = self.byte()?;
            value |= u64::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                return Ok(value);
            }
        }
        Err(corrupt("number"))
    }
    /// Every byte left, a buffer at a time.
    pub fn chunks(&mut self, mut each: impl FnMut(&[u8]) -> Result<()>) -> Result<()> {
        while !self.is_empty() {
            if self.at == self.window.len() {
                self.fill()?;
            }
            each(&self.window[self.at..])?;
            self.at = self.window.len();
        }
        Ok(())
    }
    pub fn varint32(&mut self) -> Result<u32> {
        u32::try_from(self.varint()?).map_err(|_| corrupt("number"))
    }
    /// Appends the next `n` bytes to `out`.
    pub fn take(&mut self, mut n: usize, out: &mut Vec<u8>) -> Result<()> {
        while n != 0 {
            if self.at == self.window.len() {
                self.fill()?;
            }
            let part = n.min(self.window.len() - self.at);
            out.extend_from_slice(&self.window[self.at..self.at + part]);
            self.at += part;
            n -= part;
        }
        Ok(())
    }
}

pub(crate) fn put_varint(out: &mut Vec<u8>, mut value: u64) {
    while value >= 0x80 {
        out.push((value as u8) | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
}

/// Keys that share their start with the one before: only the rest is stored.
#[derive(Default)]
pub(crate) struct Front(Vec<u8>);
impl Front {
    /// Whether `key` differs from the one before.
    pub fn encode(&mut self, key: &[u8], out: &mut Vec<u8>) -> bool {
        let shared = self.0.iter().zip(key).take_while(|(a, b)| a == b).count();
        put_varint(out, shared as u64);
        put_varint(out, (key.len() - shared) as u64);
        out.extend_from_slice(&key[shared..]);
        let differs = shared != key.len() || shared != self.0.len();
        self.0.truncate(shared);
        self.0.extend_from_slice(&key[shared..]);
        differs
    }
    /// The next key, at most `max` bytes, in `key`, which holds the one
    /// before. Whether they differ.
    pub fn decode(reader: &mut Reader, key: &mut Vec<u8>, max: usize) -> Result<bool> {
        let (shared, rest) = (reader.varint()?, reader.varint()?);
        if shared > key.len() as u64 || rest > max as u64 || shared + rest > max as u64 {
            return Err(corrupt("key bounds"));
        }
        let differs = rest != 0 || shared != key.len() as u64;
        key.truncate(shared as usize);
        reader.take(rest as usize, key)?;
        Ok(differs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    fn path() -> PathBuf {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        std::env::temp_dir().join(format!(
            "fdb-spool-buffer-{}-{}.build-records",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ))
    }

    fn all(spool: &mut Spool) -> Result<Vec<u8>> {
        let mut reader = spool.reader(1000)?;
        let mut bytes = Vec::new();
        while !reader.is_empty() {
            bytes.push(reader.byte()?);
        }
        Ok(bytes)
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
        assert_eq!(all(&mut small).unwrap(), chunk.repeat(MEMORY / chunk.len()));
        assert!(small.write_all(b"x").is_err(), "drained");

        for close in [false, true] {
            let mut large = Spool::new(path());
            let count = 3 * MEMORY / chunk.len();
            for _ in 0..count {
                large.write_all(&chunk).unwrap();
            }
            assert!(large.memory().is_none());
            if close {
                large.close().unwrap();
                assert!(large.write_all(b"x").is_err(), "closed");
            }
            let file = large.path().to_path_buf();
            assert!(file.exists());
            assert_eq!(all(&mut large).unwrap(), chunk.repeat(count));
            drop(large);
            assert!(!file.exists(), "the spilled file is removed");
        }
    }

    #[test]
    fn every_cut_and_changed_byte_is_an_error() {
        let bytes: Vec<u8> = (0..2500u32).map(|n| (n * 11) as u8).collect();
        for at in (0..bytes.len()).step_by(83).chain([bytes.len() - 1]) {
            for cut in [false, true] {
                let change = |bytes: &mut Vec<u8>| {
                    if cut {
                        bytes.truncate(at);
                    } else {
                        bytes[at] ^= 1;
                    }
                };
                let mut memory = Spool::new(path());
                memory.write_all(&bytes).unwrap();
                change(memory.memory().unwrap());
                assert!(matches!(all(&mut memory), Err(Error::Corrupt(_))));

                let mut file = Spool::with_limit(path(), 0);
                file.write_all(&bytes).unwrap();
                file.close().unwrap();
                let mut changed = bytes.clone();
                change(&mut changed);
                std::fs::write(file.path(), changed).unwrap();
                assert!(matches!(all(&mut file), Err(Error::Corrupt(_))));
            }
        }
    }

    #[test]
    fn front_coded_keys_and_numbers_round_trip() {
        let keys: [&[u8]; 7] = [b"", b"", b"ab", b"abc", b"abc", b"b", b""];
        let numbers = [0, 127, 128, u64::from(u32::MAX), u64::MAX];
        let mut spool = Spool::with_limit(path(), 0);
        let mut front = Front::default();
        let mut differs = Vec::new();
        for key in keys {
            let mut out = Vec::new();
            differs.push(front.encode(key, &mut out));
            for n in numbers {
                put_varint(&mut out, n);
            }
            spool.write_all(&out).unwrap();
        }
        assert_eq!(differs, [false, false, true, true, false, true, true]);
        let mut reader = spool.reader(3).unwrap();
        let mut key = Vec::new();
        for (want, changed) in keys.iter().zip(differs) {
            assert_eq!(Front::decode(&mut reader, &mut key, 3).unwrap(), changed);
            assert_eq!(&key, want);
            for n in numbers {
                assert_eq!(reader.varint().unwrap(), n);
            }
        }
        assert!(reader.is_empty());
        assert!(reader.byte().is_err());

        let mut long = Spool::new(path());
        let mut out = Vec::new();
        Front::default().encode(b"four", &mut out);
        long.write_all(&out).unwrap();
        let mut reader = long.reader(8).unwrap();
        assert!(Front::decode(&mut reader, &mut Vec::new(), 3).is_err());
    }
}
