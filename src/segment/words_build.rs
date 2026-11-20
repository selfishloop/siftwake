//! Bounded-memory builder for the SWWRD002 word dictionary.
//!
//! (token, slot) pairs collect in a fixed buffer, are sorted and spilled to
//! scratch files, then merged as a stream. Each merged token writes its record
//! and feeds its trigrams to a second bounded sorter for the gram lists. The
//! sections go to scratch files and are copied into one file with the block
//! table computed on the way. The output is byte-identical to the in-memory
//! builder. Scratch files use the `.build-…` family strict open removes.
use super::words::{
    BLOCK, Binding, CHUNK, FENCE_ENTRY, GRAM_ENTRY, HEADER, MAGIC, MAX_GRAM_BYTES, VERSION,
    WordBuildStats, put_varint, token_grams,
};
use super::{DiskIndex, Error, Path, Result};
use crate::format::crc;
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashSet};
use std::fs::{File, OpenOptions};
use std::io::{BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::PathBuf;

/// Default bytes of pairs held before a spill, per sorter.
pub(crate) const SORT_BUDGET: usize = 2 * 1024 * 1024;
const READ_BUFFER: usize = 16 * 1024;

/// Removes every scratch file it created, also on error.
struct Scratch {
    base: PathBuf,
    next: usize,
    files: Vec<PathBuf>,
}
impl Scratch {
    fn create(&mut self) -> Result<(PathBuf, File)> {
        let mut name = self.base.as_os_str().to_owned();
        name.push(format!(".spill-{}", self.next));
        self.next += 1;
        let path = PathBuf::from(name);
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&path)?;
        self.files.push(path.clone());
        Ok((path, file))
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        for f in &self.files {
            let _ = std::fs::remove_file(f);
        }
    }
}

struct Sorter {
    budget: usize,
    arena: Vec<u8>,
    items: Vec<(u32, u32, u32)>,
    spills: Vec<PathBuf>,
}
impl Sorter {
    fn new(budget: usize) -> Self {
        Self {
            budget,
            arena: Vec::new(),
            items: Vec::new(),
            spills: Vec::new(),
        }
    }
    fn push(&mut self, scratch: &mut Scratch, key: &[u8], value: u32) -> Result<()> {
        let at = u32::try_from(self.arena.len())
            .map_err(|_| Error::Invalid("word dictionary sort buffer".into()))?;
        self.arena.extend_from_slice(key);
        self.items.push((at, key.len() as u32, value));
        if self.arena.len() + self.items.len() * 12 >= self.budget {
            self.spill(scratch)?;
        }
        Ok(())
    }
    fn sort(&mut self) {
        let arena = &self.arena;
        self.items.sort_unstable_by(|a, b| {
            arena[a.0 as usize..(a.0 + a.1) as usize]
                .cmp(&arena[b.0 as usize..(b.0 + b.1) as usize])
                .then(a.2.cmp(&b.2))
        });
    }
    fn spill(&mut self, scratch: &mut Scratch) -> Result<()> {
        if self.items.is_empty() {
            return Ok(());
        }
        self.sort();
        let (path, file) = scratch.create()?;
        let mut out = BufWriter::with_capacity(READ_BUFFER, file);
        let mut bytes = Vec::with_capacity(16);
        for &(at, len, value) in &self.items {
            bytes.clear();
            put_varint(&mut bytes, u64::from(len));
            out.write_all(&bytes)?;
            out.write_all(&self.arena[at as usize..(at + len) as usize])?;
            out.write_all(&value.to_le_bytes())?;
        }
        out.flush()?;
        self.spills.push(path);
        self.arena.clear();
        self.items.clear();
        Ok(())
    }
    /// Sorted stream; the last buffer stays in memory when nothing spilled.
    fn finish(mut self, scratch: &mut Scratch) -> Result<Merger> {
        let mut sources = Vec::new();
        if self.spills.is_empty() {
            self.sort();
            sources.push(Cursor::Memory {
                arena: std::mem::take(&mut self.arena),
                items: std::mem::take(&mut self.items),
                at: 0,
            });
        } else {
            self.spill(scratch)?;
            // Readers reuse small buffers; the sort buffer is released here.
            self.arena = Vec::new();
            self.items = Vec::new();
            for path in &self.spills {
                sources.push(Cursor::File(BufReader::with_capacity(
                    READ_BUFFER,
                    File::open(path)?,
                )));
            }
        }
        let mut heap = BinaryHeap::with_capacity(sources.len());
        for (n, s) in sources.iter_mut().enumerate() {
            if let Some((key, value)) = s.next()? {
                heap.push(Reverse((key, value, n)));
            }
        }
        Ok(Merger {
            sources,
            heap,
            previous: None,
        })
    }
}

enum Cursor {
    Memory {
        arena: Vec<u8>,
        items: Vec<(u32, u32, u32)>,
        at: usize,
    },
    File(BufReader<File>),
}
impl Cursor {
    fn next(&mut self) -> Result<Option<(Vec<u8>, u32)>> {
        match self {
            Self::Memory { arena, items, at } => {
                let Some(&(o, l, v)) = items.get(*at) else {
                    return Ok(None);
                };
                *at += 1;
                Ok(Some((arena[o as usize..(o + l) as usize].to_vec(), v)))
            }
            Self::File(r) => {
                let mut len = 0u64;
                for shift in (0..64).step_by(7) {
                    let mut b = [0u8; 1];
                    if r.read(&mut b)? == 0 {
                        if shift == 0 {
                            return Ok(None);
                        }
                        return Err(Error::Corrupt("word dictionary spill varint".into()));
                    }
                    len |= u64::from(b[0] & 0x7f) << shift;
                    if b[0] & 0x80 == 0 {
                        break;
                    }
                }
                let mut key = vec![0u8; len as usize];
                r.read_exact(&mut key)?;
                let mut value = [0u8; 4];
                r.read_exact(&mut value)?;
                Ok(Some((key, u32::from_le_bytes(value))))
            }
        }
    }
}

struct Merger {
    sources: Vec<Cursor>,
    heap: BinaryHeap<Reverse<(Vec<u8>, u32, usize)>>,
    previous: Option<(Vec<u8>, u32)>,
}
impl Merger {
    /// Next distinct pair in (key, value) order.
    fn next(&mut self) -> Result<Option<(Vec<u8>, u32)>> {
        while let Some(Reverse((key, value, n))) = self.heap.pop() {
            if let Some(item) = self.sources[n].next()? {
                self.heap.push(Reverse((item.0, item.1, n)));
            }
            if self
                .previous
                .as_ref()
                .is_some_and(|(k, v)| *k == key && *v == value)
            {
                continue;
            }
            self.previous = Some((key.clone(), value));
            return Ok(Some((key, value)));
        }
        Ok(None)
    }
}

/// Groups a merged stream by key: (key, ascending values).
fn group(
    merger: &mut Merger,
    pending: &mut Option<(Vec<u8>, u32)>,
) -> Result<Option<(Vec<u8>, Vec<u32>)>> {
    let first = match pending.take() {
        Some(p) => p,
        None => match merger.next()? {
            Some(p) => p,
            None => return Ok(None),
        },
    };
    let (key, mut values) = (first.0, vec![first.1]);
    while let Some((k, v)) = merger.next()? {
        if k != key {
            *pending = Some((k, v));
            break;
        }
        values.push(v);
    }
    Ok(Some((key, values)))
}

fn put_sorted_to(out: &mut impl Write, values: &[u32], scratch: &mut Vec<u8>) -> Result<u64> {
    scratch.clear();
    let mut previous = None;
    for &v in values {
        put_varint(
            scratch,
            previous.map_or(u64::from(v), |p: u32| u64::from(v - p)),
        );
        previous = Some(v);
    }
    out.write_all(scratch)?;
    Ok(scratch.len() as u64)
}

/// Streaming CRC of 64 KiB blocks across consecutive writes.
struct Blocks {
    block: Vec<u8>,
    table: Vec<u8>,
}
impl Blocks {
    fn feed(&mut self, mut bytes: &[u8]) {
        while !bytes.is_empty() {
            let take = (BLOCK as usize - self.block.len()).min(bytes.len());
            self.block.extend_from_slice(&bytes[..take]);
            bytes = &bytes[take..];
            if self.block.len() == BLOCK as usize {
                self.table
                    .extend_from_slice(&crc(&self.block).to_le_bytes());
                self.block.clear();
            }
        }
    }
    fn finish(mut self) -> Vec<u8> {
        if !self.block.is_empty() {
            self.table
                .extend_from_slice(&crc(&self.block).to_le_bytes());
        }
        self.table
    }
}

pub(crate) fn build(
    index: &DiskIndex,
    path: &Path,
    binding: Binding,
    budget: usize,
) -> Result<WordBuildStats> {
    if binding.slots != index.len() as u64 {
        return Err(Error::Invalid("word dictionary slot binding".into()));
    }
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let stem = path
        .file_name()
        .and_then(|n| n.to_str())
        .and_then(|n| n.split_once('.'))
        .map(|(stem, _)| stem.to_owned())
        .ok_or_else(|| Error::Invalid("word dictionary path".into()))?;
    let temporary = path.with_file_name(format!(
        "{stem}.build-{}-{}-0",
        std::process::id(),
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let mut scratch = Scratch {
        base: temporary.clone(),
        next: 0,
        files: Vec::new(),
    };
    let mut stats = WordBuildStats::default();

    // 1. (token, slot) pairs, unique per document.
    let mut words = Sorter::new(budget);
    let (mut title, mut text) = (String::new(), String::new());
    for id in 0..index.len() as u32 {
        if index.deleted(id) {
            continue;
        }
        let stored = index.read_document(id)?;
        stats.documents += 1;
        crate::index::fold_into(&stored.document.title, &mut title);
        crate::index::fold_into(&stored.document.text, &mut text);
        let mut seen: HashSet<&str> = HashSet::new();
        for token in title.split_whitespace().chain(text.split_whitespace()) {
            if seen.insert(token) {
                words.push(&mut scratch, token.as_bytes(), id)?;
                stats.word_postings += 1;
            }
        }
    }
    let mut merged = words.finish(&mut scratch)?;

    // 2. Token records and offsets; trigram pairs for the gram lists.
    let (_, records_file) = scratch.create()?;
    let (_, offsets_file) = scratch.create()?;
    let mut records = BufWriter::with_capacity(READ_BUFFER, records_file);
    let mut offsets = BufWriter::with_capacity(READ_BUFFER, offsets_file);
    let mut grams = Sorter::new(budget);
    let mut records_len = 0u64;
    let mut buffer = Vec::new();
    let mut pending = None;
    let mut token_id = 0u32;
    while let Some((token, slots)) = group(&mut merged, &mut pending)? {
        let text = std::str::from_utf8(&token)
            .map_err(|_| Error::Corrupt("word dictionary spill UTF-8".into()))?;
        offsets.write_all(
            &u32::try_from(records_len)
                .map_err(|_| Error::Invalid("word dictionary size".into()))?
                .to_le_bytes(),
        )?;
        buffer.clear();
        put_varint(&mut buffer, token.len() as u64);
        records.write_all(&buffer)?;
        records.write_all(&token)?;
        records_len += (buffer.len() + token.len()) as u64;
        buffer.clear();
        put_varint(&mut buffer, slots.len() as u64);
        records.write_all(&buffer)?;
        records_len += buffer.len() as u64;
        records_len += put_sorted_to(&mut records, &slots, &mut buffer)?;
        for g in token_grams(text) {
            grams.push(&mut scratch, g.as_bytes(), token_id)?;
        }
        token_id = token_id
            .checked_add(1)
            .ok_or_else(|| Error::Invalid("word dictionary token count".into()))?;
    }
    drop(merged);
    offsets.write_all(
        &u32::try_from(records_len)
            .map_err(|_| Error::Invalid("word dictionary size".into()))?
            .to_le_bytes(),
    )?;
    stats.tokens = u64::from(token_id);
    let mut records = records
        .into_inner()
        .map_err(|e| Error::Io(e.into_error()))?;
    let mut offsets = offsets
        .into_inner()
        .map_err(|e| Error::Io(e.into_error()))?;

    // 3. Gram lists, directory and fences.
    let mut merged = grams.finish(&mut scratch)?;
    let (_, postings_file) = scratch.create()?;
    let (_, directory_file) = scratch.create()?;
    let mut postings = BufWriter::with_capacity(READ_BUFFER, postings_file);
    let mut directory = BufWriter::with_capacity(READ_BUFFER, directory_file);
    let mut fences = Vec::new();
    let mut postings_len = 0u64;
    let mut pending = None;
    while let Some((gram, list)) = group(&mut merged, &mut pending)? {
        if gram.len() > MAX_GRAM_BYTES {
            return Err(Error::Invalid("word dictionary gram width".into()));
        }
        let start = postings_len;
        postings_len += put_sorted_to(&mut postings, &list, &mut buffer)?;
        stats.gram_postings += list.len() as u64;
        let mut entry = [0u8; GRAM_ENTRY as usize];
        entry[0] = gram.len() as u8;
        entry[1..1 + gram.len()].copy_from_slice(&gram);
        entry[16..24].copy_from_slice(&start.to_le_bytes());
        entry[24..28].copy_from_slice(
            &u32::try_from(postings_len - start)
                .map_err(|_| Error::Invalid("word dictionary gram list".into()))?
                .to_le_bytes(),
        );
        entry[28..32].copy_from_slice(&(list.len() as u32).to_le_bytes());
        if stats.grams.is_multiple_of(CHUNK) {
            let mut fence = [0u8; FENCE_ENTRY as usize];
            fence[..1 + MAX_GRAM_BYTES].copy_from_slice(&entry[..1 + MAX_GRAM_BYTES]);
            fences.extend_from_slice(&fence);
        }
        directory.write_all(&entry)?;
        stats.grams += 1;
    }
    drop(merged);
    let mut postings = postings
        .into_inner()
        .map_err(|e| Error::Io(e.into_error()))?;
    let mut directory = directory
        .into_inner()
        .map_err(|e| Error::Io(e.into_error()))?;

    let off_offsets = HEADER + records_len;
    let off_gram_postings = off_offsets + (stats.tokens + 1) * 4;
    let off_gram_directory = off_gram_postings + postings_len;
    let data_end = off_gram_directory + stats.grams * GRAM_ENTRY + fences.len() as u64;

    // 4. One output: placeholder header, sections, table, then the header.
    let result = (|| -> Result<u64> {
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)?;
        let mut out = BufWriter::with_capacity(BLOCK as usize, file);
        out.write_all(&[0u8; HEADER as usize])?;
        let mut blocks = Blocks {
            block: Vec::with_capacity(BLOCK as usize),
            table: Vec::new(),
        };
        let mut chunk = vec![0u8; BLOCK as usize];
        for section in [&mut records, &mut offsets, &mut postings, &mut directory] {
            section.flush()?;
            section.seek(SeekFrom::Start(0))?;
            loop {
                let n = section.read(&mut chunk)?;
                if n == 0 {
                    break;
                }
                blocks.feed(&chunk[..n]);
                out.write_all(&chunk[..n])?;
            }
        }
        blocks.feed(&fences);
        out.write_all(&fences)?;
        let table = blocks.finish();
        out.write_all(&table)?;
        let mut h = [0u8; HEADER as usize];
        h[..8].copy_from_slice(MAGIC);
        h[8..12].copy_from_slice(&VERSION.to_le_bytes());
        h[12..16].copy_from_slice(&(BLOCK as u32).to_le_bytes());
        h[16..24].copy_from_slice(&binding.run.to_le_bytes());
        h[24..32].copy_from_slice(&binding.end.to_le_bytes());
        h[32..36].copy_from_slice(&binding.checksum.to_le_bytes());
        h[40..48].copy_from_slice(&binding.sequence.to_le_bytes());
        h[48..56].copy_from_slice(&binding.slots.to_le_bytes());
        h[56..64].copy_from_slice(&stats.tokens.to_le_bytes());
        h[64..72].copy_from_slice(&stats.grams.to_le_bytes());
        h[72..80].copy_from_slice(&HEADER.to_le_bytes());
        h[80..88].copy_from_slice(&off_offsets.to_le_bytes());
        h[88..96].copy_from_slice(&off_gram_postings.to_le_bytes());
        h[96..104].copy_from_slice(&off_gram_directory.to_le_bytes());
        h[104..112].copy_from_slice(&data_end.to_le_bytes());
        h[112..116].copy_from_slice(&crc(&table).to_le_bytes());
        let header_crc = crc(&h[..124]);
        h[124..128].copy_from_slice(&header_crc.to_le_bytes());
        let mut file = out.into_inner().map_err(|e| Error::Io(e.into_error()))?;
        file.seek(SeekFrom::Start(0))?;
        file.write_all(&h)?;
        file.sync_all()?;
        drop(file);
        #[cfg(test)]
        if let Some(marker) = std::env::var_os("FDB_TEST_WORDS_MARKER") {
            std::fs::write(marker, "temporary")?;
            loop {
                std::thread::park();
            }
        }
        std::fs::rename(&temporary, path)?;
        crate::manifest::sync_dir(path.parent().unwrap_or(Path::new(".")))?;
        Ok(data_end + table.len() as u64)
    })();
    drop(scratch);
    match result {
        Ok(bytes) => {
            stats.bytes = bytes;
            Ok(stats)
        }
        Err(e) => {
            let _ = std::fs::remove_file(&temporary);
            Err(e)
        }
    }
}
