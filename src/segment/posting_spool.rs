//! Checked temporary dictionary entries; drains to JSON or SEG05. An entry is
//! its front-coded term, then the offset after the end of the posting before
//! it, the count and the encoded length as varints.
use super::*;
use crate::spool::{Front, Spool, put_varint};
pub(super) struct Postings {
    spool: Spool,
    count: usize,
    front: Front,
    /// End of the last posting.
    end: u64,
    term: Vec<u8>,
    entry: Vec<u8>,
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
            front: Front::default(),
            end: 0,
            term: Vec::new(),
            entry: Vec::new(),
        })
    }
    pub fn push(&mut self, term: Term, posting: Posting) -> Result<()> {
        encode_term(&term, &mut self.term)?;
        if self.term.len() > MAX_DIRECTORY as usize {
            return Err(Error::Invalid("posting directory entry limit".into()));
        }
        self.entry.clear();
        self.front.encode(&self.term, &mut self.entry);
        put_varint(&mut self.entry, posting.offset.wrapping_sub(self.end));
        put_varint(&mut self.entry, posting.count.into());
        put_varint(&mut self.entry, posting.len.into());
        self.end = posting.offset.wrapping_add(posting.len.into());
        self.spool.write_all(&self.entry)?;
        self.count += 1;
        Ok(())
    }
    pub fn write_json(&mut self, output: &mut impl Write) -> Result<()> {
        output.write_all(b"[")?;
        self.drain(|n, bytes, posting| {
            if n != 0 {
                output.write_all(b",")?;
            }
            // The unchanged {offset, count} form.
            serde_json::to_writer(&mut *output, &(decode_term(bytes)?, posting))?;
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
        self.drain(|_, bytes, posting| {
            if !packed && posting.len != posting.count.wrapping_mul(4) {
                return Err(Error::Corrupt("posting spool length".into()));
            }
            encoded.clear();
            encoded.extend_from_slice(bytes);
            super::compact::write_place(&mut encoded, posting, packed)?;
            each(&decode_term(bytes)?, &posting, &encoded)?;
            output.write_all(&encoded)?;
            Ok(())
        })
    }
    fn drain(&mut self, mut accept: impl FnMut(usize, &[u8], Posting) -> Result<()>) -> Result<()> {
        let mut reader = self.spool.reader(8 * 1024)?;
        let mut term = Vec::new();
        let mut end = 0u64;
        for n in 0..self.count {
            Front::decode(&mut reader, &mut term, MAX_DIRECTORY as usize)?;
            let posting = Posting {
                offset: end.wrapping_add(reader.varint()?),
                count: reader.varint32()?,
                len: reader.varint32()?,
            };
            end = posting.offset.wrapping_add(posting.len.into());
            accept(n, &term, posting)?;
        }
        if !reader.is_empty() {
            return Err(Error::Corrupt("posting spool trailing data".into()));
        }
        Ok(())
    }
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
