//! Experimental seal (SWSEAL01) for one immutable run.
//!
//! A verified open of a run (strict source and index checks, MET04 compared
//! record by record) leaves derived in-memory state: term page fences with
//! their checksums, collections, the bloom filter, the small non-gram posting
//! table, the coverage summary, the deleted-slot bitmap and the last key. The
//! seal stores exactly that state, bound to the run's source identity and to
//! the index footer, with its own CRC. A sealed open restores it instead of
//! parsing the index directory again. Every byte that a query later reads is
//! still checked: index blocks against the VFY01 table, term pages against
//! their sealed checksums, MET04 against its file CRC, and each document
//! payload against its record checksum and identity. A missing, stale or
//! damaged seal only means the run is opened strictly.
use super::*;

const SEAL_MAGIC: &[u8; 8] = b"SWSEAL01";
/// 2: postings carry their encoded byte length (SEG06).
const VERSION: u32 = 2;
const HEADER: usize = 72;
/// Seal and its JSON body stay small next to the index; bound the reader.
const MAX_BYTES: u64 = 256 * 1024 * 1024;
pub(crate) const SUFFIX: &str = "seal.idx";

/// Identity of the source and index a seal describes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Binding {
    pub index_size: u64,
    /// CRC of the complete 32-byte index footer.
    pub footer_crc: u32,
    pub sequence: u64,
    pub source_end: u64,
    pub source_checksum: u32,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Body {
    fences: Vec<(Term, Term, u64, usize, usize, u32, u32)>,
    collections: Vec<(String, String)>,
    universal: Vec<(String, String)>,
    universal_bytes: usize,
    /// Term, raw form {offset, count}, encoded byte length.
    postings: Vec<(Term, Posting, u32)>,
    live: usize,
    entries: u64,
    last: Option<Key>,
}

pub(super) struct Sealed {
    body: Body,
    bloom: Vec<u64>,
    deleted: Vec<u64>,
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}
fn u64_at(b: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(b[at..at + 8].try_into().unwrap())
}
fn words(bytes: &[u8]) -> Vec<u64> {
    bytes
        .as_chunks::<8>()
        .0
        .iter()
        .map(|w| u64::from_le_bytes(*w))
        .collect()
}

/// Binding of an index file: size, full footer CRC, sequence and the
/// (source end, source CRC) pair recorded in its header.
pub(super) fn index_binding(file: &File) -> Result<Binding> {
    let size = file.metadata()?.len();
    if size < HEADER_SIZE + FOOTER_SIZE {
        return Err(Error::Corrupt("truncated segment".into()));
    }
    let mut header = [0; HEADER_SIZE as usize];
    read_at(file, 0, &mut header)?;
    let mut footer = [0; FOOTER_SIZE as usize];
    read_at(file, size - FOOTER_SIZE, &mut footer)?;
    if crc(&footer[..28]) != u32_at(&footer, 28) {
        return Err(Error::Corrupt("invalid segment footer".into()));
    }
    Ok(Binding {
        index_size: size,
        footer_crc: crc(&footer),
        sequence: u64_at(&header, 8),
        source_end: u64_at(&header, 16),
        source_checksum: u32_at(&header, 24),
    })
}

impl DiskIndex {
    /// Write this index's seal. Call only on an index opened by a verified
    /// open: strict open, or the builder's own re-read of a new run.
    pub(crate) fn write_seal(&self, path: &Path) -> Result<()> {
        let pages = self
            .term_pages
            .as_ref()
            .ok_or_else(|| Error::Invalid("seal needs paged term pages".into()))?;
        let paged = self
            .paged
            .as_ref()
            .ok_or_else(|| Error::Invalid("seal needs paged records".into()))?;
        let binding = index_binding(&self.file)?;
        if binding.sequence != self.sequence {
            return Err(Error::Corrupt("seal/index sequence".into()));
        }
        let (fences, collections, bloom) = pages.seal_parts();
        let (deleted, last) = paged.seal_parts();
        let (universal, universal_bytes) = self.covering.universal().seal_parts();
        let body = Body {
            fences: fences
                .iter()
                .map(|f| {
                    let (a, b, o, l, c, m, k) = f.seal_parts();
                    (a.clone(), b.clone(), o, l, c, m, k)
                })
                .collect(),
            collections: collections.to_vec(),
            universal,
            universal_bytes,
            postings: self
                .postings
                .iter()
                .map(|(t, p)| (t.clone(), *p, p.len))
                .collect(),
            live: self.live_records,
            entries: self.posting_entries,
            last: last.cloned(),
        };
        let json = serde_json::to_vec(&body)?;
        let mut bytes = Vec::with_capacity(
            HEADER + json.len() + bloom.words().len() * 8 + deleted.len() * 8 + 4,
        );
        bytes.extend_from_slice(SEAL_MAGIC);
        bytes.extend_from_slice(&VERSION.to_le_bytes());
        bytes.extend_from_slice(&0u32.to_le_bytes());
        bytes.extend_from_slice(&binding.index_size.to_le_bytes());
        bytes.extend_from_slice(&binding.footer_crc.to_le_bytes());
        bytes.extend_from_slice(&binding.source_checksum.to_le_bytes());
        bytes.extend_from_slice(&binding.sequence.to_le_bytes());
        bytes.extend_from_slice(&binding.source_end.to_le_bytes());
        bytes.extend_from_slice(&(json.len() as u64).to_le_bytes());
        bytes.extend_from_slice(&(bloom.words().len() as u64).to_le_bytes());
        bytes.extend_from_slice(&(deleted.len() as u64).to_le_bytes());
        debug_assert_eq!(bytes.len(), HEADER);
        bytes.extend_from_slice(&json);
        for w in bloom.words().iter().chain(deleted) {
            bytes.extend_from_slice(&w.to_le_bytes());
        }
        let total = crc(&bytes);
        bytes.extend_from_slice(&total.to_le_bytes());

        // Same scratch name family that strict open already removes.
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let stem = path
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(|n| n.split_once('.'))
            .map(|(stem, _)| stem.to_owned())
            .ok_or_else(|| Error::Invalid("seal path".into()))?;
        let temporary = path.with_file_name(format!(
            "{stem}.build-{}-{}-2",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let result = (|| -> Result<()> {
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temporary)?;
            file.write_all(&bytes)?;
            file.sync_all()?;
            drop(file);
            #[cfg(test)]
            if let Some(marker) = std::env::var_os("FDB_TEST_SEAL_MARKER") {
                std::fs::write(marker, "temporary")?;
                loop {
                    std::thread::park();
                }
            }
            std::fs::rename(&temporary, path)?;
            crate::manifest::sync_dir(path.parent().unwrap_or(Path::new(".")))?;
            Ok(())
        })();
        if result.is_err() {
            let _ = std::fs::remove_file(&temporary);
        }
        result
    }
}

pub(super) fn read(path: &Path, binding: Binding) -> Result<Sealed> {
    let mut file = File::open(path)?;
    let size = file.metadata()?.len();
    if !(HEADER as u64 + 4..=MAX_BYTES).contains(&size) {
        return Err(Error::Corrupt("seal length".into()));
    }
    let mut bytes = Vec::with_capacity(size as usize);
    use std::io::Read;
    (&mut file).take(size + 1).read_to_end(&mut bytes)?;
    let (data, tail) = bytes.split_at(bytes.len() - 4);
    if bytes.len() as u64 != size
        || &data[..8] != SEAL_MAGIC
        || u32_at(data, 8) != VERSION
        || crc(data) != u32_at(tail, 0)
    {
        return Err(Error::Corrupt("seal header/version/checksum".into()));
    }
    let found = Binding {
        index_size: u64_at(data, 16),
        footer_crc: u32_at(data, 24),
        source_checksum: u32_at(data, 28),
        sequence: u64_at(data, 32),
        source_end: u64_at(data, 40),
    };
    if found != binding {
        return Err(Error::Corrupt("seal binding".into()));
    }
    let json_len = u64_at(data, 48) as usize;
    let bloom_words = u64_at(data, 56) as usize;
    let deleted_words = u64_at(data, 64) as usize;
    let json_end = HEADER
        .checked_add(json_len)
        .ok_or_else(|| Error::Corrupt("seal bounds".into()))?;
    let bloom_end = bloom_words
        .checked_mul(8)
        .and_then(|n| json_end.checked_add(n))
        .ok_or_else(|| Error::Corrupt("seal bounds".into()))?;
    if deleted_words
        .checked_mul(8)
        .and_then(|n| bloom_end.checked_add(n))
        != Some(data.len())
    {
        return Err(Error::Corrupt("seal bounds".into()));
    }
    let body: Body = serde_json::from_slice(&data[HEADER..json_end])
        .map_err(|e| Error::Corrupt(e.to_string()))?;
    Ok(Sealed {
        body,
        bloom: words(&data[json_end..bloom_end]),
        deleted: words(&data[bloom_end..]),
    })
}

impl DiskIndex {
    /// Open from a seal. Header, footer and the source binding are checked
    /// here; index blocks are checked as they are read (VFY01 is required).
    pub(crate) fn open_sealed(path: &Path, source: (u64, u32), seal_path: &Path) -> Result<Self> {
        #[cfg(feature = "diagnostic-timing")]
        let _span = crate::timing::span("segment.open_sealed");
        let file = File::open(path)?;
        let metadata = file.metadata()?;
        let binding = index_binding(&file)?;
        if (binding.source_end, binding.source_checksum) != source {
            return Err(Error::Corrupt("segment/checkpoint binding mismatch".into()));
        }
        let size = binding.index_size;
        let mut header = [0; HEADER_SIZE as usize];
        read_at(&file, 0, &mut header)?;
        let layout = compact::layout(&header[..8]);
        let (compact_directory, packed) = (layout.is_some(), layout == Some(true));
        if &header[..8] != MAGIC && !compact_directory {
            return Err(Error::Corrupt("unsupported sealed segment format".into()));
        }
        let mut footer = [0; FOOTER_SIZE as usize];
        read_at(&file, size - FOOTER_SIZE, &mut footer)?;
        let offset = u64_at(&footer, 8);
        let len = u64_at(&footer, 16);
        if offset < HEADER_SIZE || offset.checked_add(len) != Some(size - FOOTER_SIZE) {
            return Err(Error::Corrupt("invalid segment directory bounds".into()));
        }
        let checks = block_check::Checks::load(path, size - FOOTER_SIZE, u32_at(&footer, 24))?;
        checks.verify(&file, 0, HEADER_SIZE as usize)?;
        let source_references = if compact_directory {
            checks.verify(&file, offset, (len as usize).min(64))?;
            compact::flags(&file, offset)?
        } else {
            false
        };
        let sealed = read(seal_path, binding)?;
        let paged = paged::open_sealed(
            path,
            (size, binding.footer_crc, binding.sequence),
            sealed.deleted,
            sealed.body.last,
        )?;
        let bytes = size
            .checked_add(paged.bytes)
            .ok_or_else(|| Error::Corrupt("index byte count overflow".into()))?;
        let fences = sealed
            .body
            .fences
            .into_iter()
            .map(term_pages::Fence::from_seal)
            .collect();
        let term_pages = Some(term_pages::Pages::from_seal(
            &file,
            fences,
            sealed.body.collections,
            term_pages::Bloom::from_words(sealed.bloom),
        )?);
        let universal =
            covering::Universal::from_seal(sealed.body.universal, sealed.body.universal_bytes);
        Ok(Self {
            #[cfg(feature = "word-dictionary")]
            words: None,
            #[cfg(feature = "sorted-fields")]
            order: None,
            #[cfg(feature = "sorted-fields")]
            sorted: Default::default(),
            compact_directory,
            packed,
            source_references,
            payload_source: None,
            covering: covering::Covering::new(&metadata).with_grams(universal),
            file,
            verification: Some(checks),
            binary_payload: true,
            #[cfg(feature = "experimental-rkyv-payload")]
            payload_benchmark: None,
            paged: Some(paged),
            records: Vec::new(),
            groups: Vec::new(),
            ids: String::new(),
            term_pages,
            postings: sealed
                .body
                .postings
                .into_iter()
                .map(|(t, mut p, len)| {
                    p.len = len;
                    (t, p)
                })
                .collect(),
            sequence: binding.sequence,
            bytes,
            posting_entries: sealed.body.entries,
            live_records: sealed.body.live,
        })
    }
}
