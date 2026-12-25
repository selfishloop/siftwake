//! Checked temporary builder metadata; drains to JSON or a SEG07 directory. An
//! entry is its front-coded key, then the offset after the end of the record
//! before it, length and version as varints, the checksum and the delete mark.
use super::*;
use crate::spool::{Front, Spool, put_varint};
const LIMIT: usize = 256 * 1024;
/// Optional extra consumer of every drained record, in directory order.
pub(super) type RecordSink<'a> = Option<&'a mut dyn FnMut(&Record) -> Result<()>>;

pub(super) struct Records {
    spool: Spool,
    pub count: usize,
    pub last: Option<Key>,
    front: Front,
    /// End of the last record.
    end: u64,
    key: Vec<u8>,
    entry: Vec<u8>,
}
impl Records {
    pub fn new(stem: &Path) -> Result<Self> {
        let path = stem.with_extension(format!(
            "{}-records",
            stem.extension().unwrap().to_string_lossy()
        ));
        Ok(Self {
            spool: Spool::new(path),
            count: 0,
            last: None,
            front: Front::default(),
            end: 0,
            key: Vec::new(),
            entry: Vec::new(),
        })
    }
    pub fn push(&mut self, record: Record) -> Result<()> {
        self.key.clear();
        super::compact::key(&mut self.key, &record.key)?;
        if self.key.len() > LIMIT {
            return Err(Error::Invalid("builder record metadata limit".into()));
        }
        self.entry.clear();
        self.front.encode(&self.key, &mut self.entry);
        put_varint(&mut self.entry, record.offset.wrapping_sub(self.end));
        put_varint(&mut self.entry, record.len.into());
        put_varint(&mut self.entry, record.version);
        self.entry.extend_from_slice(&record.checksum.to_le_bytes());
        self.entry.push(u8::from(record.deleted));
        self.end = record.offset.wrapping_add(record.len.into());
        self.spool.write_all(&self.entry)?;
        self.count += 1;
        self.last = Some(record.key);
        Ok(())
    }
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn write_json(&mut self, output: &mut impl Write) -> Result<()> {
        self.write_json_with(output, None)
    }
    /// Also hands every record, in directory order, to each.
    pub fn write_json_with(
        &mut self,
        output: &mut impl Write,
        mut each: RecordSink<'_>,
    ) -> Result<()> {
        output.write_all(b"[")?;
        self.drain(|n, record| {
            if n != 0 {
                output.write_all(b",")?;
            }
            serde_json::to_writer(&mut *output, record)?;
            if let Some(each) = each.as_mut() {
                each(record)?;
            }
            Ok(())
        })?;
        output.write_all(b"]")?;
        Ok(())
    }
    pub fn write_binary_with(
        &mut self,
        output: &mut impl Write,
        mut each: RecordSink<'_>,
    ) -> Result<()> {
        let mut records = super::compact::FrontRecords::default();
        self.drain(|_, record| {
            records.write(output, record)?;
            if let Some(each) = each.as_mut() {
                each(record)?;
            }
            Ok(())
        })
    }
    fn drain(&mut self, mut accept: impl FnMut(usize, &Record) -> Result<()>) -> Result<()> {
        let mut input = self.spool.reader(8 * 1024)?;
        let mut key = Vec::new();
        let mut end = 0u64;
        for n in 0..self.count {
            Front::decode(&mut input, &mut key, LIMIT)?;
            let offset = end.wrapping_add(input.varint()?);
            let len = input.varint32()?;
            let version = input.varint()?;
            let mut checksum = [0; 4];
            for byte in &mut checksum {
                *byte = input.byte()?;
            }
            let record = Record {
                key: super::compact::Input::bytes(&key).whole_key()?,
                offset,
                len,
                checksum: u32::from_le_bytes(checksum),
                version,
                deleted: input.byte()? != 0,
            };
            end = offset.wrapping_add(len.into());
            accept(n, &record)?;
        }
        if !input.is_empty() {
            return Err(Error::Corrupt("builder spool trailing bytes".into()));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn stem() -> PathBuf {
        std::env::temp_dir().join(format!(
            "fdb-spool-{}-{}.build",
            std::process::id(),
            TEMP.fetch_add(1, Ordering::Relaxed)
        ))
    }
    fn record(id: usize) -> Record {
        Record {
            key: Key::new("şirket", "東京", &format!("quote\"back\\🦀{id:05}")),
            offset: HEADER_SIZE + id as u64 * 7,
            len: 7,
            checksum: 23,
            version: 4,
            deleted: false,
        }
    }
    #[test]
    fn streamed_directory_is_byte_compatible_and_spool_is_removed() {
        let mut spool = Records::new(&stem()).unwrap();
        let reference: Vec<_> = (0..20_000).map(record).collect();
        for item in (0..20_000).map(record) {
            spool.push(item).unwrap();
        }
        // Past the memory limit: the spool is in its file.
        let path = spool.spool.path().to_path_buf();
        assert!(path.exists());
        assert_eq!(spool.count, 20_000);
        let mut bytes = Vec::new();
        spool.write_json(&mut bytes).unwrap();
        assert_eq!(bytes, serde_json::to_vec(&reference).unwrap());
        drop(spool);
        assert!(!path.exists());
        let mut empty = Records::new(&stem()).unwrap();
        let mut bytes = Vec::new();
        empty.write_json(&mut bytes).unwrap();
        assert_eq!(bytes, b"[]");
    }
    #[test]
    fn every_torn_spool_and_payload_corruption_fails_without_source_mutation() {
        let mut first = Records::new(&stem()).unwrap();
        first.push(record(0)).unwrap();
        let original = std::fs::read(first.spool.file_path()).unwrap();
        drop(first);
        for cut in 0..original.len() {
            let mut spool = Records::new(&stem()).unwrap();
            spool.push(record(0)).unwrap();
            let file = OpenOptions::new()
                .write(true)
                .open(spool.spool.file_path())
                .unwrap();
            file.set_len(cut as u64).unwrap();
            drop(file);
            assert!(spool.write_json(&mut Vec::new()).is_err(), "cut {cut}");
            // The same cut while the bytes are still in memory.
            let mut spool = Records::new(&stem()).unwrap();
            spool.push(record(0)).unwrap();
            spool.spool.memory().unwrap().truncate(cut);
            assert!(
                spool.write_json(&mut Vec::new()).is_err(),
                "memory cut {cut}"
            );
        }
        let mut spool = Records::new(&stem()).unwrap();
        spool.push(record(0)).unwrap();
        let mut corrupt = original;
        corrupt[12] ^= 1;
        std::fs::write(spool.spool.file_path(), &corrupt).unwrap();
        assert!(spool.write_json(&mut Vec::new()).is_err());
        let mut spool = Records::new(&stem()).unwrap();
        spool.push(record(0)).unwrap();
        spool.spool.memory().unwrap()[12] ^= 1;
        assert!(spool.write_json(&mut Vec::new()).is_err());
    }
}
