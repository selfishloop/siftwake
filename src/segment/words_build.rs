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
    WordBuildStats, put_varint,
};
use super::{DiskIndex, Error, Path, Result};
use crate::format::crc;
use std::fs::{File, OpenOptions};
use std::io::{BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::PathBuf;

/// First eight key bytes as a big-endian integer, zero padded. Consistent
/// with byte order whenever two prefixes differ.
fn prefix(key: &[u8]) -> u64 {
    let mut b = [0u8; 8];
    let n = key.len().min(8);
    b[..n].copy_from_slice(&key[..n]);
    u64::from_be_bytes(b)
}

/// Default bytes of pairs held before a spill, per sorter.
pub(crate) const SORT_BUDGET: usize = 2 * 1024 * 1024;
/// Tokens collected before a deduplication round inside one document.
const TOKEN_ROUND: usize = 64 * 1024;
/// Folded-text capacity kept between documents.
const FOLD_KEEP: usize = 4 * 1024 * 1024;
const READ_BUFFER: usize = 16 * 1024;
/// Per spill reader during a merge; many readers are open at once.
const MERGE_READ_BUFFER: usize = 4 * 1024;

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
    /// (first 8 key bytes big-endian, arena offset, length, value)
    items: Vec<(u64, u32, u32, u32)>,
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
        self.items.push((prefix(key), at, key.len() as u32, value));
        if self.arena.len() + self.items.len() * 20 >= self.budget {
            self.spill(scratch)?;
        }
        Ok(())
    }
    fn sort(&mut self) {
        let arena = &self.arena;
        // Equal prefixes fall back to the full bytes, so the order stays
        // plain byte order; most comparisons end at the integer.
        self.items.sort_unstable_by(|a, b| {
            a.0.cmp(&b.0)
                .then_with(|| {
                    arena[a.1 as usize..(a.1 + a.2) as usize]
                        .cmp(&arena[b.1 as usize..(b.1 + b.2) as usize])
                })
                .then(a.3.cmp(&b.3))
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
        for &(_, at, len, value) in &self.items {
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
            sources.push(Source::Memory {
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
                sources.push(Source::File(BufReader::with_capacity(
                    MERGE_READ_BUFFER,
                    File::open(path)?,
                )));
            }
        }
        let mut cursors = Vec::with_capacity(sources.len());
        for source in sources {
            let mut c = Cursor {
                source,
                prefix: 0,
                key: Vec::new(),
                value: 0,
                live: true,
            };
            c.advance()?;
            if c.live {
                cursors.push(c);
            }
        }
        let mut merger = Merger {
            heap: (0..cursors.len()).collect(),
            cursors,
            current: Vec::new(),
            previous: Vec::new(),
            previous_value: None,
        };
        for at in (0..merger.heap.len() / 2).rev() {
            merger.sift_down(at);
        }
        Ok(merger)
    }
}

enum Source {
    Memory {
        arena: Vec<u8>,
        items: Vec<(u64, u32, u32, u32)>,
        at: usize,
    },
    File(BufReader<File>),
}

/// One sorted input; its key buffer is reused for every pair it yields.
struct Cursor {
    source: Source,
    prefix: u64,
    key: Vec<u8>,
    value: u32,
    live: bool,
}
impl Cursor {
    fn advance(&mut self) -> Result<()> {
        match &mut self.source {
            Source::Memory { arena, items, at } => {
                let Some(&(_, o, l, v)) = items.get(*at) else {
                    self.live = false;
                    return Ok(());
                };
                *at += 1;
                self.key.clear();
                self.key
                    .extend_from_slice(&arena[o as usize..(o + l) as usize]);
                self.value = v;
            }
            Source::File(r) => {
                let mut len = 0u64;
                let mut byte = [0u8; 1];
                for shift in (0..64).step_by(7) {
                    if r.read(&mut byte)? == 0 {
                        if shift == 0 {
                            self.live = false;
                            return Ok(());
                        }
                        return Err(Error::Corrupt("word dictionary spill varint".into()));
                    }
                    len |= u64::from(byte[0] & 0x7f) << shift;
                    if byte[0] & 0x80 == 0 {
                        break;
                    }
                }
                self.key.resize(len as usize, 0);
                r.read_exact(&mut self.key)?;
                let mut value = [0u8; 4];
                r.read_exact(&mut value)?;
                self.value = u32::from_le_bytes(value);
            }
        }
        self.prefix = prefix(&self.key);
        Ok(())
    }
}

/// K-way merge over cursor indices; no allocation per pair.
struct Merger {
    cursors: Vec<Cursor>,
    heap: Vec<usize>,
    current: Vec<u8>,
    previous: Vec<u8>,
    previous_value: Option<u32>,
}
impl Merger {
    fn less(&self, a: usize, b: usize) -> bool {
        let (x, y) = (&self.cursors[a], &self.cursors[b]);
        (x.prefix, x.key.as_slice(), x.value) < (y.prefix, y.key.as_slice(), y.value)
    }
    fn sift_down(&mut self, mut at: usize) {
        loop {
            let (l, r) = (2 * at + 1, 2 * at + 2);
            let mut least = at;
            if l < self.heap.len() && self.less(self.heap[l], self.heap[least]) {
                least = l;
            }
            if r < self.heap.len() && self.less(self.heap[r], self.heap[least]) {
                least = r;
            }
            if least == at {
                return;
            }
            self.heap.swap(at, least);
            at = least;
        }
    }
    /// Next distinct pair in (key, value) order.
    fn next(&mut self) -> Result<Option<(&[u8], u32)>> {
        while let Some(&top) = self.heap.first() {
            let cursor = &mut self.cursors[top];
            self.current.clear();
            self.current.extend_from_slice(&cursor.key);
            let value = cursor.value;
            cursor.advance()?;
            if !cursor.live {
                let last = self.heap.pop().unwrap();
                if !self.heap.is_empty() {
                    self.heap[0] = last;
                }
            }
            self.sift_down(0);
            if self.previous_value == Some(value) && self.previous == self.current {
                continue;
            }
            std::mem::swap(&mut self.previous, &mut self.current);
            self.previous_value = Some(value);
            return Ok(Some((&self.previous, value)));
        }
        Ok(None)
    }
}

/// Groups a merged stream by key into reused buffers.
#[derive(Default)]
struct Groups {
    key: Vec<u8>,
    values: Vec<u32>,
    pending_key: Vec<u8>,
    pending: Option<u32>,
}
impl Groups {
    fn next(&mut self, merger: &mut Merger) -> Result<bool> {
        self.values.clear();
        match self.pending.take() {
            Some(v) => {
                std::mem::swap(&mut self.key, &mut self.pending_key);
                self.values.push(v);
            }
            None => match merger.next()? {
                Some((k, v)) => {
                    self.key.clear();
                    self.key.extend_from_slice(k);
                    self.values.push(v);
                }
                None => return Ok(false),
            },
        }
        while let Some((k, v)) = merger.next()? {
            if k != self.key.as_slice() {
                self.pending_key.clear();
                self.pending_key.extend_from_slice(k);
                self.pending = Some(v);
                break;
            }
            self.values.push(v);
        }
        Ok(true)
    }
}

/// Distinct char trigram windows of a whitespace-free token, using reused
/// buffers: window bounds, then the windows sorted and deduplicated.
fn for_each_gram(
    token: &str,
    bounds: &mut Vec<usize>,
    windows: &mut Vec<(usize, usize)>,
    mut f: impl FnMut(&[u8]) -> Result<()>,
) -> Result<()> {
    bounds.clear();
    bounds.extend(token.char_indices().map(|(i, _)| i));
    bounds.push(token.len());
    if bounds.len() < 4 {
        return Ok(());
    }
    let bytes = token.as_bytes();
    windows.clear();
    windows.extend((0..bounds.len() - 3).map(|w| (bounds[w], bounds[w + 3])));
    windows.sort_unstable_by(|a, b| bytes[a.0..a.1].cmp(&bytes[b.0..b.1]));
    windows.dedup_by(|a, b| bytes[a.0..a.1] == bytes[b.0..b.1]);
    for &(start, end) in windows.iter() {
        f(&bytes[start..end])?;
    }
    Ok(())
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

/// `on_document` sees every live slot once, so other caches can share the pass.
pub(crate) fn build(
    index: &DiskIndex,
    path: &Path,
    binding: Binding,
    budget: usize,
    mut on_document: impl FnMut(u32, &crate::StoredDocument),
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
        let read = std::time::Instant::now();
        let stored = index.read_document(id)?;
        stats.phase_us[0] += read.elapsed().as_micros() as u64;
        let fold = std::time::Instant::now();
        stats.documents += 1;
        crate::index::fold_into(&stored.document.title, &mut title);
        crate::index::fold_into(&stored.document.text, &mut text);
        on_document(id, &stored);
        // Deduplicate in rounds that double with the distinct words, so a
        // large document holds about twice its distinct words, not every
        // occurrence, at the cost of one more sort.
        let mut tokens: Vec<&str> = Vec::new();
        let mut unique = 0;
        for token in title.split_whitespace().chain(text.split_whitespace()) {
            tokens.push(token);
            if tokens.len() >= 2 * unique + TOKEN_ROUND {
                tokens.sort_unstable();
                tokens.dedup();
                unique = tokens.len();
            }
        }
        tokens.sort_unstable();
        tokens.dedup();
        for token in tokens {
            words.push(&mut scratch, token.as_bytes(), id)?;
            stats.word_postings += 1;
        }
        // A large document must not leave its folded copy for the rest.
        if text.capacity() > FOLD_KEEP {
            text = String::new();
        }
        stats.phase_us[1] += fold.elapsed().as_micros() as u64;
    }
    let phase = std::time::Instant::now();
    let mut merged = words.finish(&mut scratch)?;

    // 2. Token records and offsets; trigram pairs for the gram lists.
    let (_, records_file) = scratch.create()?;
    let (_, offsets_file) = scratch.create()?;
    let mut records = BufWriter::with_capacity(READ_BUFFER, records_file);
    let mut offsets = BufWriter::with_capacity(READ_BUFFER, offsets_file);
    let mut grams = Sorter::new(budget);
    let mut records_len = 0u64;
    let mut buffer = Vec::new();
    let mut groups = Groups::default();
    let (mut bounds, mut windows) = (Vec::new(), Vec::new());
    let mut token_id = 0u32;
    while groups.next(&mut merged)? {
        let (token, slots) = (&groups.key, &groups.values);
        let text = std::str::from_utf8(token)
            .map_err(|_| Error::Corrupt("word dictionary spill UTF-8".into()))?;
        offsets.write_all(
            &u32::try_from(records_len)
                .map_err(|_| Error::Invalid("word dictionary size".into()))?
                .to_le_bytes(),
        )?;
        buffer.clear();
        put_varint(&mut buffer, token.len() as u64);
        records.write_all(&buffer)?;
        records.write_all(token)?;
        records_len += (buffer.len() + token.len()) as u64;
        buffer.clear();
        put_varint(&mut buffer, slots.len() as u64);
        records.write_all(&buffer)?;
        records_len += buffer.len() as u64;
        records_len += put_sorted_to(&mut records, slots, &mut buffer)?;
        for_each_gram(text, &mut bounds, &mut windows, |g| {
            grams.push(&mut scratch, g, token_id)
        })?;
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

    stats.phase_us[2] = phase.elapsed().as_micros() as u64;
    let phase = std::time::Instant::now();
    // 3. Gram lists, directory and fences.
    let mut merged = grams.finish(&mut scratch)?;
    let (_, postings_file) = scratch.create()?;
    let (_, directory_file) = scratch.create()?;
    let mut postings = BufWriter::with_capacity(READ_BUFFER, postings_file);
    let mut directory = BufWriter::with_capacity(READ_BUFFER, directory_file);
    let mut fences = Vec::new();
    let mut postings_len = 0u64;
    let mut groups = Groups::default();
    while groups.next(&mut merged)? {
        let (gram, list) = (&groups.key, &groups.values);
        if gram.len() > MAX_GRAM_BYTES {
            return Err(Error::Invalid("word dictionary gram width".into()));
        }
        let start = postings_len;
        postings_len += put_sorted_to(&mut postings, list, &mut buffer)?;
        stats.gram_postings += list.len() as u64;
        let mut entry = [0u8; GRAM_ENTRY as usize];
        entry[0] = gram.len() as u8;
        entry[1..1 + gram.len()].copy_from_slice(gram);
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

    stats.phase_us[3] = phase.elapsed().as_micros() as u64;
    let phase = std::time::Instant::now();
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
    stats.phase_us[4] = phase.elapsed().as_micros() as u64;
    #[cfg(feature = "diagnostic-timing")]
    for (name, us) in [
        "words.read_documents",
        "words.fold_tokens",
        "words.token_records",
        "words.gram_lists",
        "words.write_output",
    ]
    .into_iter()
    .zip(stats.phase_us)
    {
        crate::timing::add_us(name, us);
    }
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
