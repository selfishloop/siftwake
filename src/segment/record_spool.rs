//! Checked temporary builder metadata; drains to JSON or a SEG05 directory.
use super::spool_buffer::Spool;
use super::*;
use std::io::Read;
const LIMIT: usize = 256 * 1024;
/// Optional extra consumer of every drained record, in directory order.
pub(super) type RecordSink<'a> = Option<&'a mut dyn FnMut(&Record) -> Result<()>>;

pub(super) struct Records {
    spool: Spool,
    pub count: usize,
    pub last: Option<Key>,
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
        })
    }
    pub fn push(&mut self, record: Record) -> Result<()> {
        let bytes = serde_json::to_vec(&record)?;
        if bytes.len() > LIMIT {
            return Err(Error::Invalid("builder record metadata limit".into()));
        }
        self.spool.write_all(&(bytes.len() as u32).to_le_bytes())?;
        self.spool.write_all(&crc(&bytes).to_le_bytes())?;
        self.spool.write_all(&bytes)?;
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
        self.drain(|n, bytes| {
            if n != 0 {
                output.write_all(b",")?;
            }
            output.write_all(bytes)?;
            if let Some(each) = each.as_mut() {
                each(&serde_json::from_slice(bytes)?)?;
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
        self.drain(|_, bytes| {
            let record: Record = serde_json::from_slice(bytes)?;
            super::compact::write_record(output, &record)?;
            if let Some(each) = each.as_mut() {
                each(&record)?;
            }
            Ok(())
        })
    }
    fn drain(&mut self, mut accept: impl FnMut(usize, &[u8]) -> Result<()>) -> Result<()> {
        let mut input = self.spool.reader()?;
        let mut scratch = Vec::new();
        for n in 0..self.count {
            let mut header = [0; 8];
            input.read_exact(&mut header)?;
            let len = u32::from_le_bytes(header[..4].try_into().unwrap()) as usize;
            if len == 0 || len > LIMIT {
                return Err(Error::Corrupt("builder spool bounds".into()));
            }
            if len > scratch.capacity() {
                scratch.reserve_exact(len - scratch.len());
            }
            scratch.resize(len, 0);
            input.read_exact(&mut scratch)?;
            if crc(&scratch) != u32::from_le_bytes(header[4..].try_into().unwrap()) {
                return Err(Error::Corrupt("builder spool checksum".into()));
            }
            accept(n, &scratch)?;
        }
        let mut extra = [0];
        if input.read(&mut extra)? != 0 {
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
        let reference: Vec<_> = (0..2000).map(record).collect();
        for item in (0..2000).map(record) {
            spool.push(item).unwrap();
        }
        // Past the memory limit: the spool is in its file.
        let path = spool.spool.path().to_path_buf();
        assert!(path.exists());
        assert_eq!(spool.count, 2000);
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
