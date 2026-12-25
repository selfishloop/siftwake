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
//! their sealed checksums, MET04 pages against their own checksums and its
//! root directory against the sealed root checksum, and each document payload
//! against its record checksum and identity. A missing, stale or damaged seal
//! only means the run is opened strictly.
use super::fences::{Fences, Page};
use super::*;

const SEAL_MAGIC: &[u8; 8] = b"SWSEAL01";
/// 2: postings carry their encoded byte length (SEG06).
/// 3: binary body (the SEG05 term encoding) with the MET04 root checksum.
const VERSION: u32 = 3;
const HEADER: usize = 72;
/// Seal and its body stay small next to the index; bound the reader.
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

struct Body {
    fences: Fences,
    collections: Vec<(String, String)>,
    /// Term, raw form {offset, count}, encoded byte length.
    postings: Vec<(Term, Posting, u32)>,
    live: usize,
    entries: u64,
    last: Option<Key>,
    /// CRC of the MET04 root directory bytes. A sealed open checks the root
    /// against it instead of reading the whole MET04 file for its file CRC;
    /// every MET04 page is still checked against its own CRC when read.
    records_root: u32,
}
impl Body {
    /// Counts, then entries in the SEG05 term encoding, all little-endian.
    fn encode(&self) -> Result<Vec<u8>> {
        let count = |n: usize| {
            u32::try_from(n)
                .map(u32::to_le_bytes)
                .map_err(|_| Error::Invalid("seal body count".into()))
        };
        let mut out = Vec::new();
        out.extend_from_slice(&count(self.fences.len())?);
        for (n, page) in self.fences.pages().enumerate() {
            // Kept in the encoding written here.
            let (first, last) = self.fences.terms(n);
            out.extend_from_slice(first);
            out.extend_from_slice(last);
            out.extend_from_slice(&page.offset.to_le_bytes());
            out.extend_from_slice(&(page.len as u64).to_le_bytes());
            out.extend_from_slice(&(page.count as u64).to_le_bytes());
            out.extend_from_slice(&page.max_count.to_le_bytes());
            out.extend_from_slice(&page.checksum.to_le_bytes());
        }
        out.extend_from_slice(&count(self.collections.len())?);
        for (scope, collection) in &self.collections {
            compact::string(&mut out, scope)?;
            compact::string(&mut out, collection)?;
        }
        out.extend_from_slice(&count(self.postings.len())?);
        for (term, posting, len) in &self.postings {
            compact::write_term(&mut out, term)?;
            out.extend_from_slice(&posting.offset.to_le_bytes());
            out.extend_from_slice(&posting.count.to_le_bytes());
            out.extend_from_slice(&len.to_le_bytes());
        }
        out.extend_from_slice(&(self.live as u64).to_le_bytes());
        out.extend_from_slice(&self.entries.to_le_bytes());
        match &self.last {
            Some(key) => {
                out.push(1);
                compact::key(&mut out, key)?;
            }
            None => out.push(0),
        }
        out.extend_from_slice(&self.records_root.to_le_bytes());
        Ok(out)
    }
    fn decode(bytes: &[u8]) -> Result<Self> {
        let bad = || Error::Corrupt("seal body".into());
        let mut input = compact::Input::bytes(bytes);
        // A count is bounded by the bytes left: no entry is under 8 bytes.
        let count = |input: &compact::Input<&[u8]>, n: u32| {
            (u64::from(n) <= input.remaining() / 8)
                .then_some(n as usize)
                .ok_or_else(bad)
        };
        let usize_of = |n: u64| usize::try_from(n).map_err(|_| bad());
        let decoded = (|| -> Result<Self> {
            let n = input.u32()?;
            let n = count(&input, n)?;
            let mut fences = Fences::default();
            for _ in 0..n {
                let (first, last) = (input.term()?, input.term()?);
                let page = Page {
                    offset: input.u64()?,
                    len: usize_of(input.u64()?)?,
                    count: usize_of(input.u64()?)?,
                    max_count: input.u32()?,
                    checksum: input.u32()?,
                };
                fences.push(&first, &last, page)?;
            }
            let n = input.u32()?;
            let n = count(&input, n)?;
            let mut collections = Vec::with_capacity(n);
            for _ in 0..n {
                collections.push((input.string(1024)?, input.string(1024)?));
            }
            let n = input.u32()?;
            let n = count(&input, n)?;
            let mut postings = Vec::with_capacity(n);
            for _ in 0..n {
                let term = input.term()?;
                let posting = Posting::raw(input.u64()?, input.u32()?);
                postings.push((term, posting, input.u32()?));
            }
            let live = usize_of(input.u64()?)?;
            let entries = input.u64()?;
            let last = match input.byte()? {
                0 => None,
                1 => Some(input.key()?),
                _ => return Err(bad()),
            };
            let records_root = input.u32()?;
            if input.remaining() != 0 {
                return Err(bad());
            }
            Ok(Self {
                fences,
                collections,
                postings,
                live,
                entries,
                last,
                records_root,
            })
        })();
        decoded.map_err(|e| match e {
            Error::Io(e) => Error::Io(e),
            _ => bad(),
        })
    }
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
pub(super) fn index_binding(file: &impl super::handles::Handle) -> Result<Binding> {
    let size = file.held()?.metadata()?.len();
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
        let body = Body {
            fences: fences.clone(),
            collections: collections.to_vec(),
            postings: self
                .postings
                .iter()
                .map(|(t, p)| (t.clone(), *p, p.len))
                .collect(),
            live: self.live_records,
            entries: self.posting_entries,
            last: last.cloned(),
            records_root: paged.root_crc()?,
        };
        let json = body.encode()?;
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
            crate::durable::sync(&file)?;
            drop(file);
            #[cfg(test)]
            if let Some(marker) = std::env::var_os("FDB_TEST_SEAL_MARKER") {
                std::fs::write(marker, "temporary")?;
                loop {
                    std::thread::park();
                }
            }
            crate::durable::rename(&temporary, path)?;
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
    let body = Body::decode(&data[HEADER..json_end])?;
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
        let (file, denies_writers) = open_read_only(path)?;
        let metadata = file.metadata()?;
        let binding = index_binding(&file)?;
        if (binding.source_end, binding.source_checksum) != source {
            return Err(Error::Corrupt("segment/checkpoint binding mismatch".into()));
        }
        let size = binding.index_size;
        let mut header = [0; HEADER_SIZE as usize];
        read_at(&file, 0, &mut header)?;
        let layout = compact::layout(&header[..8]);
        let (compact_directory, packed) = (
            layout.is_some(),
            layout.is_some_and(compact::Layout::packed),
        );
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
            sealed.body.records_root,
        )?;
        let bytes = size
            .checked_add(paged.bytes)
            .ok_or_else(|| Error::Corrupt("index byte count overflow".into()))?;
        let file = RunFile::new(path, file)?;
        let term_pages = Some(term_pages::Pages::from_seal(
            &file,
            sealed.body.fences,
            sealed.body.collections,
            term_pages::Bloom::from_words(sealed.bloom),
        )?);
        Ok(Self {
            words: None,
            order: None,
            damaged: Default::default(),
            skipped: Default::default(),
            needs_seal: false,
            denies_writers,
            write_guards: Vec::new(),
            sorted: Default::default(),
            compact_directory,
            packed,
            source_references,
            payload_source: None,
            dictionary: None,
            payload_view: None,
            covering: covering::Covering::new(&metadata),
            file,
            verification: Some(checks),
            binary_payload: true,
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

#[cfg(test)]
mod tests {
    use super::*;

    fn body() -> Body {
        let terms = [
            Term::Scope("s".into()),
            Term::Collection("s".into(), "c".into()),
            Term::Exact("s".into(), "c".into(), "f".into(), "\"ışık\"".into()),
            Term::Numeric("s".into(), "c".into(), "n".into(), i64::MIN),
            Term::Gram("s".into(), "ka".into()),
            Term::Link(Key::new("s", "c", "x")),
        ];
        let mut fences = Fences::default();
        for (n, pair) in terms.windows(2).enumerate() {
            let page = Page {
                offset: u64::MAX - 3,
                len: 7,
                count: 9,
                max_count: n as u32,
                checksum: !(n as u32),
            };
            fences.push(&pair[0], &pair[1], page).unwrap();
        }
        Body {
            fences,
            collections: vec![("s".into(), "c".into()), ("s".into(), "ç".into())],
            postings: terms
                .iter()
                .enumerate()
                .map(|(n, t)| {
                    (
                        t.clone(),
                        Posting::raw(n as u64 * 40, n as u32),
                        3 * n as u32,
                    )
                })
                .collect(),
            live: 12,
            entries: 1 << 40,
            last: Some(Key::new("s", "c", "z")),
            records_root: 0xdead_beef,
        }
    }
    fn same(a: &Body, b: &Body) -> bool {
        a.fences == b.fences
            && a.collections == b.collections
            && a.postings.len() == b.postings.len()
            && a.postings
                .iter()
                .zip(&b.postings)
                .all(|((t, p, l), (u, q, m))| {
                    t == u && (p.offset, p.count) == (q.offset, q.count) && l == m
                })
            && (a.live, a.entries, &a.last, a.records_root)
                == (b.live, b.entries, &b.last, b.records_root)
    }

    /// Every field comes back; every cut, a trailing byte and an unknown
    /// tag are rejected as a damaged seal.
    #[test]
    fn binary_body_roundtrips_and_rejects_every_cut() {
        for last in [Some(Key::new("s", "c", "z")), None] {
            let mut original = body();
            original.last = last;
            let bytes = original.encode().unwrap();
            assert!(same(&Body::decode(&bytes).unwrap(), &original));
            for cut in 0..bytes.len() {
                assert!(
                    matches!(Body::decode(&bytes[..cut]), Err(Error::Corrupt(_))),
                    "cut {cut}"
                );
            }
            let mut longer = bytes.clone();
            longer.push(0);
            assert!(matches!(Body::decode(&longer), Err(Error::Corrupt(_))));
        }
        let mut bytes = body().encode().unwrap();
        bytes[4] = 9; // first fence's first term tag
        assert!(matches!(Body::decode(&bytes), Err(Error::Corrupt(_))));
        let mut bytes = body().encode().unwrap();
        bytes[..4].copy_from_slice(&u32::MAX.to_le_bytes()); // fence count
        assert!(matches!(Body::decode(&bytes), Err(Error::Corrupt(_))));
    }
}
