//! Checked temporary dictionary entries; drains to JSON or SEG05.
use super::spool_buffer::Spool;
use super::*;
use std::io::Read;
pub(super) struct Postings {
    spool: Spool,
    count: usize,
}
impl Postings {
    pub fn new(stem: &Path) -> Result<Self> {
        let path = stem.with_extension(format!(
            "{}-postings",
            stem.extension().unwrap().to_string_lossy()
        ));
        Ok(Self {
            spool: Spool::new(path),
            count: 0,
        })
    }
    pub fn push(&mut self, term: Term, posting: Posting) -> Result<()> {
        // JSON keeps the unchanged {offset, count} form; the encoded byte
        // length follows it and is covered by the entry checksum.
        let mut bytes = serde_json::to_vec(&(term, posting))?;
        bytes.extend_from_slice(&posting.len.to_le_bytes());
        if bytes.len() > MAX_DIRECTORY as usize {
            return Err(Error::Invalid("posting directory entry limit".into()));
        }
        self.spool.write_all(&(bytes.len() as u32).to_le_bytes())?;
        self.spool.write_all(&crc(&bytes).to_le_bytes())?;
        self.spool.write_all(&bytes)?;
        self.count += 1;
        Ok(())
    }
    pub fn write_json(&mut self, output: &mut impl Write) -> Result<()> {
        output.write_all(b"[")?;
        self.drain(|n, bytes| {
            if n != 0 {
                output.write_all(b",")?;
            }
            output.write_all(json(bytes)?)?;
            Ok(())
        })?;
        output.write_all(b"]")?;
        Ok(())
    }
    pub fn count(&self) -> usize {
        self.count
    }
    /// Write SEG05/06 entries; `each` sees every entry with its encoded bytes
    /// before they are written.
    pub fn write_binary(
        &mut self,
        output: &mut impl Write,
        packed: bool,
        mut each: impl FnMut(&Term, &Posting, &[u8]) -> Result<()>,
    ) -> Result<()> {
        let mut encoded = Vec::new();
        self.drain(|_, bytes| {
            let (term, mut posting): (Term, Posting) = serde_json::from_slice(json(bytes)?)?;
            posting.len = u32::from_le_bytes(bytes[bytes.len() - 4..].try_into().unwrap());
            if !packed && posting.len != posting.count.wrapping_mul(4) {
                return Err(Error::Corrupt("posting spool length".into()));
            }
            encoded.clear();
            super::compact::write_posting(&mut encoded, &term, posting, packed)?;
            each(&term, &posting, &encoded)?;
            output.write_all(&encoded)?;
            Ok(())
        })
    }
    fn drain(&mut self, mut accept: impl FnMut(usize, &[u8]) -> Result<()>) -> Result<()> {
        let mut reader = self.spool.reader()?;
        let mut bytes = Vec::new();
        for n in 0..self.count {
            let mut header = [0; 8];
            reader.read_exact(&mut header)?;
            let len = u32::from_le_bytes(header[..4].try_into().unwrap()) as usize;
            if len == 0 || len > MAX_DIRECTORY as usize {
                return Err(Error::Corrupt("posting spool bounds".into()));
            }
            bytes.resize(len, 0);
            reader.read_exact(&mut bytes)?;
            if crc(&bytes) != u32::from_le_bytes(header[4..].try_into().unwrap()) {
                return Err(Error::Corrupt("posting spool checksum".into()));
            }
            accept(n, &bytes)?;
        }
        if reader.read(&mut [0])? != 0 {
            return Err(Error::Corrupt("posting spool trailing data".into()));
        }
        Ok(())
    }
}
/// The JSON part of a spooled entry (its last four bytes are the length).
fn json(bytes: &[u8]) -> Result<&[u8]> {
    bytes
        .len()
        .checked_sub(4)
        .map(|n| &bytes[..n])
        .ok_or_else(|| Error::Corrupt("posting spool entry".into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn same_directory_bytes_and_torn_or_corrupt_spool_fail_closed() {
        let stem = std::env::temp_dir().join(format!(
            "fdb-postings-spool-{}-{}.build",
            std::process::id(),
            TEMP.fetch_add(1, Ordering::Relaxed)
        ));
        let value = || {
            (
                Term::Exact(
                    "şirket".into(),
                    "東京".into(),
                    "field".into(),
                    "quote\"back\\🦀".into(),
                ),
                Posting::raw(28, 1),
            )
        };
        let mut spool = Postings::new(&stem).unwrap();
        let (t, p) = value();
        spool.push(t, p).unwrap();
        let path = spool.spool.file_path();
        let original = std::fs::read(&path).unwrap();
        let mut json = Vec::new();
        spool.write_json(&mut json).unwrap();
        assert_eq!(json, serde_json::to_vec(&vec![value()]).unwrap());
        drop(spool);
        assert!(!path.exists());
        for cut in 0..original.len() {
            let mut spool = Postings::new(&stem).unwrap();
            let (t, p) = value();
            spool.push(t, p).unwrap();
            OpenOptions::new()
                .write(true)
                .open(spool.spool.file_path())
                .unwrap()
                .set_len(cut as u64)
                .unwrap();
            assert!(spool.write_json(&mut Vec::new()).is_err());
            // The same cut while the bytes are still in memory.
            let mut spool = Postings::new(&stem).unwrap();
            let (t, p) = value();
            spool.push(t, p).unwrap();
            spool.spool.memory().unwrap().truncate(cut);
            assert!(spool.write_json(&mut Vec::new()).is_err());
        }
        let mut spool = Postings::new(&stem).unwrap();
        let (t, p) = value();
        spool.push(t, p).unwrap();
        let mut bad = original;
        bad[13] ^= 1;
        std::fs::write(spool.spool.file_path(), bad).unwrap();
        assert!(spool.write_json(&mut Vec::new()).is_err());
        let mut spool = Postings::new(&stem).unwrap();
        let (t, p) = value();
        spool.push(t, p).unwrap();
        spool.spool.memory().unwrap()[13] ^= 1;
        assert!(spool.write_json(&mut Vec::new()).is_err());
    }
}
