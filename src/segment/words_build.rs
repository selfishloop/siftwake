//! Bounded-memory builder for the SWWRD007 word dictionary.
//!
//! (token, slot) pairs collect in a fixed buffer, are sorted and spilled to
//! scratch files, then merged as a stream. Each merged token writes its slot
//! list and its front-coded word, and feeds its trigrams to a second bounded
//! sorter for the gram lists. Sections that cannot be written in place are set
//! aside, in memory while small, and copied into the file with the block table
//! computed on the way. The output is byte-identical to the in-memory
//! builder. Scratch files use the `.build-…` family strict open removes.
use super::slot_lists;
use super::words::BlockEncoder;
use super::words::{
    BLOCK, Binding, CHUNK, FENCE_ENTRY, FLAG_GRAMS, GRAM_ENTRY, GRAMS_MAGIC, GRAMS_VERSION, HEADER,
    MAGIC, MAX_GRAM_BYTES, VERSION, WordBuildStats, put_varint,
};
use super::{DiskIndex, Error, Path, Result, counts};
use crate::durable::{File, OpenOptions};
use crate::format::crc;
use crate::spool::{Front, MEMORY, Reader, Spool};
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
    /// Bytes for one pass over them, in a file only above `limit`.
    fn spool(&mut self, limit: usize) -> Spool {
        let mut name = self.base.as_os_str().to_owned();
        name.push(format!(".spill-{}", self.next));
        self.next += 1;
        Spool::with_limit(name.into(), limit)
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        for f in &self.files {
            let _ = std::fs::remove_file(f);
        }
    }
}

/// Spilled bytes one sorter keeps in memory before it writes files.
const SORT_MEMORY: usize = 256 * 1024;

/// A spill lists its pairs in order: (value gap << 1) under the key before,
/// or (value << 1 | 1) and the front-coded new key.
struct Spill {
    spool: Spool,
    bytes: Vec<u8>,
    front: Front,
}
impl Spill {
    /// At most `memory` bytes of it stay in memory.
    fn new(scratch: &mut Scratch, memory: usize) -> Self {
        Self {
            spool: scratch.spool(memory),
            bytes: Vec::with_capacity(READ_BUFFER),
            front: Front::default(),
        }
    }
    /// The first pair of a key.
    fn key(&mut self, key: &[u8], value: u32) -> Result<()> {
        put_varint(&mut self.bytes, u64::from(value) << 1 | 1);
        self.front.encode(key, &mut self.bytes);
        self.passed()
    }
    /// The next pair of the same key.
    fn gap(&mut self, gap: u32) -> Result<()> {
        put_varint(&mut self.bytes, u64::from(gap) << 1);
        self.passed()
    }
    fn passed(&mut self) -> Result<()> {
        if self.bytes.len() >= READ_BUFFER / 2 {
            self.spool.write_all(&self.bytes)?;
            self.bytes.clear();
        }
        Ok(())
    }
    fn finish(mut self) -> Result<Spool> {
        self.spool.write_all(&self.bytes)?;
        // Many spills: none keeps its file open.
        self.spool.close()?;
        Ok(self.spool)
    }
}

struct Sorter {
    budget: usize,
    arena: Vec<u8>,
    /// (first 8 key bytes big-endian, arena offset, length, value)
    items: Vec<(u64, u32, u32, u32)>,
    spills: Vec<Spool>,
    /// Spill bytes that may still stay in memory.
    memory: usize,
}
impl Sorter {
    fn new(budget: usize) -> Self {
        Self {
            budget,
            arena: Vec::new(),
            items: Vec::new(),
            spills: Vec::new(),
            memory: SORT_MEMORY,
        }
    }
    /// The budget bounds the buffers' capacity, not their length: they grow
    /// by doubling only while the doubled size still fits, and spill when
    /// full. A quarter is the key arena, the rest the items.
    fn push(&mut self, scratch: &mut Scratch, key: &[u8], value: u32) -> Result<()> {
        const ITEM: usize = std::mem::size_of::<(u64, u32, u32, u32)>();
        let arena_limit = (self.budget / 4).max(64);
        let items_limit = ((self.budget - self.budget / 4) / ITEM).max(1);
        if self.items.len() == self.items.capacity() {
            if self.items.capacity() >= items_limit {
                self.spill(scratch)?;
            } else {
                let target = (self.items.capacity() * 2).max(64).min(items_limit);
                self.items.reserve_exact(target - self.items.len());
            }
        }
        if self.arena.len() + key.len() > self.arena.capacity() {
            if self.arena.capacity() >= arena_limit && !self.arena.is_empty() {
                self.spill(scratch)?;
            }
            if self.arena.len() + key.len() > self.arena.capacity() {
                // A key longer than the whole arena still fits alone.
                let target = (self.arena.capacity() * 2)
                    .max(256)
                    .min(arena_limit)
                    .max(self.arena.len() + key.len());
                self.arena.reserve_exact(target - self.arena.len());
            }
        }
        let at = u32::try_from(self.arena.len())
            .map_err(|_| Error::Invalid("word dictionary sort buffer".into()))?;
        self.arena.extend_from_slice(key);
        self.items.push((prefix(key), at, key.len() as u32, value));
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
        let mut spill = Spill::new(scratch, self.memory);
        let mut last: Option<(&[u8], u32)> = None;
        for &(_, at, len, value) in &self.items {
            let key = &self.arena[at as usize..(at + len) as usize];
            match last {
                Some((old, from)) if old == key => spill.gap(value - from)?,
                _ => spill.key(key, value)?,
            }
            last = Some((key, value));
        }
        let spool = spill.finish()?;
        self.memory -= spool.in_memory();
        self.spills.push(spool);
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
            return Merger::of_spills(self.spills);
        }
        Merger::new(sources, self.spills)
    }
}

enum Source {
    Memory {
        arena: Vec<u8>,
        items: Vec<(u64, u32, u32, u32)>,
        at: usize,
    },
    Spill(Reader),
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
    /// To the next pair; whether its key may be another one.
    fn advance(&mut self) -> Result<bool> {
        match &mut self.source {
            Source::Memory { arena, items, at } => {
                let Some(&(_, o, l, v)) = items.get(*at) else {
                    self.live = false;
                    return Ok(false);
                };
                *at += 1;
                self.key.clear();
                self.key
                    .extend_from_slice(&arena[o as usize..(o + l) as usize]);
                self.value = v;
            }
            Source::Spill(r) => {
                if r.is_empty() {
                    self.live = false;
                    return Ok(false);
                }
                let head = r.varint()?;
                let gap = u32::try_from(head >> 1)
                    .map_err(|_| Error::Corrupt("word dictionary spill value".into()))?;
                if head & 1 == 1 {
                    Front::decode(r, &mut self.key, u32::MAX as usize)?;
                    self.value = gap;
                } else {
                    self.value = (self.value.checked_add(gap))
                        .ok_or_else(|| Error::Corrupt("word dictionary spill value".into()))?;
                    // The same key, so the same prefix.
                    return Ok(false);
                }
            }
        }
        self.prefix = prefix(&self.key);
        Ok(true)
    }
}

/// K-way merge over cursor indices; no allocation per pair.
struct Merger {
    cursors: Vec<Cursor>,
    /// Removes the spill files, after the cursors closed them.
    _spills: Vec<Spool>,
    heap: Vec<usize>,
    current: Vec<u8>,
    previous: Vec<u8>,
    previous_value: Option<u32>,
}
impl Merger {
    fn of_spills(mut spills: Vec<Spool>) -> Result<Self> {
        let mut sources = Vec::with_capacity(spills.len());
        for spool in &mut spills {
            sources.push(Source::Spill(spool.reader(MERGE_READ_BUFFER)?));
        }
        Self::new(sources, spills)
    }
    fn new(sources: Vec<Source>, spills: Vec<Spool>) -> Result<Self> {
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
            _spills: spills,
            current: Vec::new(),
            previous: Vec::new(),
            previous_value: None,
        };
        for at in (0..merger.heap.len() / 2).rev() {
            merger.sift_down(at);
        }
        Ok(merger)
    }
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
    /// The least key.
    fn least(&self) -> Option<&[u8]> {
        self.heap.first().map(|&top| &*self.cursors[top].key)
    }
    /// Every value that the input with the least pair has for its key. Only
    /// for inputs of which each has larger values than those before it.
    fn values(&mut self, mut each: impl FnMut(u32) -> Result<()>) -> Result<()> {
        let Some(&top) = self.heap.first() else {
            return Ok(());
        };
        let cursor = &mut self.cursors[top];
        loop {
            each(cursor.value)?;
            if cursor.advance()? || !cursor.live {
                break;
            }
        }
        self.settle();
        Ok(())
    }
    /// Restores the order after the first cursor moved on.
    fn settle(&mut self) {
        if self
            .heap
            .first()
            .is_some_and(|&top| !self.cursors[top].live)
        {
            self.heap.swap_remove(0);
        }
        self.sift_down(0);
    }
    /// Next distinct pair in (key, value) order.
    fn next(&mut self) -> Result<Option<(&[u8], u32)>> {
        while let Some(&top) = self.heap.first() {
            let cursor = &mut self.cursors[top];
            self.current.clear();
            self.current.extend_from_slice(&cursor.key);
            let value = cursor.value;
            cursor.advance()?;
            self.settle();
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

/// Append a scratch section to `out`, feeding the block checksums.
fn copy_section(
    section: &mut File,
    out: &mut impl Write,
    blocks: &mut Blocks,
    chunk: &mut [u8],
) -> Result<()> {
    section.flush()?;
    section.seek(SeekFrom::Start(0))?;
    loop {
        let n = section.read(chunk)?;
        if n == 0 {
            return Ok(());
        }
        blocks.feed(&chunk[..n]);
        out.write_all(&chunk[..n])?;
    }
}

/// The same for a spool.
fn copy_spool(section: &mut Spool, out: &mut impl Write, blocks: &mut Blocks) -> Result<()> {
    section.reader(READ_BUFFER)?.chunks(|chunk| {
        blocks.feed(chunk);
        out.write_all(chunk)?;
        Ok(())
    })
}

/// The output file of a long merge, brought to the disk as it is written.
/// Sections set aside in other files are copied to its end at the speed of
/// memory, faster than `merge_all::Pace` follows: Linux then wrote 45 MB at a
/// time inside the syncs of a commit beside it. Here the copy waits instead.
struct Paced {
    file: File,
    /// Bytes since the last sync; `None` for other work, and on Windows,
    /// where a sync writes only its own file.
    unsynced: Option<usize>,
}
impl Paced {
    const BYTES: usize = 4 * 1024 * 1024;

    fn new(file: File) -> Self {
        let long = cfg!(unix) && crate::engine::in_long_lane();
        Self {
            file,
            unsynced: long.then_some(0),
        }
    }
}
impl Write for Paced {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        let written = self.file.write(bytes)?;
        if let Some(unsynced) = &mut self.unsynced {
            *unsynced += written;
            if *unsynced >= Self::BYTES {
                self.file.sync_data()?;
                *unsynced = 0;
            }
        }
        Ok(written)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.file.flush()
    }
}

/// Output that is fed to the block checksums as it is written.
struct Checked<W> {
    out: W,
    blocks: Blocks,
}
impl<W: Write> Write for Checked<W> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.out.write_all(bytes)?;
        self.blocks.feed(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.out.flush()
    }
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

/// Sorts words with their counts and adds up equal ones.
fn join_tokens(tokens: &mut Vec<(&str, u32)>) {
    tokens.sort_unstable_by_key(|t| t.0);
    tokens.dedup_by(|b, a| {
        let same = a.0 == b.0;
        if same {
            a.1 = counts::add(a.1, b.1);
        }
        same
    });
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
    let mut scratch = Scratch {
        base: temporary_for(path)?,
        next: 0,
        files: Vec::new(),
    };
    let mut stats = WordBuildStats::default();

    if binding.slots > counts::MAX_SLOTS {
        return Err(Error::Invalid("word dictionary slot count".into()));
    }
    // 1. (token, slot) pairs, unique per document, each with its count.
    let mut words = Sorter::new(budget);
    let mut lengths = vec![0; index.len()];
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
        let mut tokens: Vec<(&str, u32)> = Vec::new();
        let (mut unique, mut all, mut in_title) = (0, 0u32, 0u32);
        let title_words = super::words::words_of(&title).map(|w| (w, counts::IN_TITLE | 1));
        for token in title_words.chain(super::words::words_of(&text).map(|w| (w, 1))) {
            all = all.saturating_add(1);
            in_title += u32::from(token.1 != 1);
            tokens.push(token);
            if tokens.len() >= 2 * unique + TOKEN_ROUND {
                join_tokens(&mut tokens);
                unique = tokens.len();
            }
        }
        join_tokens(&mut tokens);
        lengths[id as usize] = counts::document_code(all, in_title);
        for (token, count) in tokens {
            words.push(&mut scratch, token.as_bytes(), with_code(id, count))?;
        }
        // A large document must not leave its folded copy for the rest.
        if text.capacity() > FOLD_KEEP {
            text = String::new();
        }
        stats.phase_us[1] += fold.elapsed().as_micros() as u64;
    }
    let phase = std::time::Instant::now();
    let merger = words.finish(&mut scratch)?;
    let mut groups = MergedGroups {
        merger,
        groups: Groups::default(),
        counts: Vec::new(),
        lengths,
    };
    write_groups(&mut groups, path, binding, budget, true, &mut stats, phase)?;
    Ok(stats)
}

/// `<stem>.build-<pid>-<n>-0` next to `path`; strict open removes this family.
fn temporary_for(path: &Path) -> Result<PathBuf> {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let stem = path
        .file_name()
        .and_then(|n| n.to_str())
        .and_then(|n| n.split_once('.'))
        .map(|(stem, _)| stem.to_owned())
        .ok_or_else(|| Error::Invalid("word dictionary path".into()))?;
    Ok(path.with_file_name(format!(
        "{stem}.build-{}-{}-0",
        std::process::id(),
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    )))
}

/// A sorted stream of words, each with its ascending run slots.
pub(crate) trait WordGroups {
    /// Move to the next word; false after the last.
    fn advance(&mut self) -> Result<bool>;
    fn word(&self) -> &[u8];
    fn slots(&self) -> &[u32];
    /// The count code of each of `slots`.
    fn counts(&self) -> &[u8];
    /// The length code of every one of the run's `slots`.
    fn lengths(&mut self, slots: usize) -> Result<Vec<u16>>;
}

/// The values are slots with their codes (`with_code`).
struct MergedGroups {
    merger: Merger,
    groups: Groups,
    counts: Vec<u8>,
    lengths: Vec<u16>,
}
impl WordGroups for MergedGroups {
    fn advance(&mut self) -> Result<bool> {
        let more = self.groups.next(&mut self.merger)?;
        split_codes(&mut self.groups.values, &mut self.counts);
        Ok(more)
    }
    fn word(&self) -> &[u8] {
        &self.groups.key
    }
    fn slots(&self) -> &[u32] {
        &self.groups.values
    }
    fn counts(&self) -> &[u8] {
        &self.counts
    }
    fn lengths(&mut self, _slots: usize) -> Result<Vec<u16>> {
        Ok(std::mem::take(&mut self.lengths))
    }
}

/// A slot below `counts::MAX_SLOTS` and its count code in one value, which
/// sorts like the slot.
fn with_code(slot: u32, count: u32) -> u32 {
    slot << 4 | u32::from(counts::code(count))
}
/// Parts sorted `values` into slots and codes. A slot met twice is a document
/// read in parts.
fn split_codes(values: &mut Vec<u32>, codes: &mut Vec<u8>) {
    codes.clear();
    let mut kept = 0;
    for at in 0..values.len() {
        let (slot, code) = (values[at] >> 4, (values[at] & 15) as u8);
        if kept > 0 && values[kept - 1] == slot {
            codes[kept - 1] = counts::join(codes[kept - 1], code);
        } else {
            values[kept] = slot;
            codes.push(code);
            kept += 1;
        }
    }
    values.truncate(kept);
}

/// The count section, set aside until the sections before it are written.
struct Counts {
    writer: counts::Writer,
    records: Spool,
}
impl Counts {
    fn new(source: &mut impl WordGroups, slots: u64, scratch: &mut Scratch) -> Result<Self> {
        if slots > counts::MAX_SLOTS {
            return Err(Error::Invalid("word dictionary slot count".into()));
        }
        let lengths = source.lengths(slots as usize)?;
        if lengths.len() as u64 != slots {
            return Err(Error::Corrupt("word dictionary length count".into()));
        }
        Ok(Self {
            writer: counts::Writer::new(lengths),
            records: scratch.spool(MEMORY),
        })
    }
    fn push(&mut self, slots: &[u32], starts: &[u32], codes: &[u8]) -> Result<()> {
        self.writer.push(slots, starts, codes)?;
        if self.writer.out.len() >= 32 * 1024 {
            self.flush()?;
        }
        Ok(())
    }
    fn flush(&mut self) -> Result<()> {
        self.records.write_all(&self.writer.out)?;
        self.writer.take();
        Ok(())
    }
    /// Appends the section; its length.
    fn finish(mut self, out: &mut impl Write, blocks: &mut Blocks) -> Result<u64> {
        self.flush()?;
        let mut len = 0;
        self.records.reader(READ_BUFFER)?.chunks(|chunk| {
            len += chunk.len() as u64;
            blocks.feed(chunk);
            out.write_all(chunk)?;
            Ok(())
        })?;
        for part in self.writer.finish()? {
            len += part.len() as u64;
            blocks.feed(&part);
            out.write_all(&part)?;
        }
        Ok(len)
    }
}

/// Test fixture: a dictionary from `source`, with its gram lists or the word
/// records only. Words must be strictly increasing, slots strictly
/// increasing and below `binding.slots`.
#[cfg(test)]
pub(crate) fn write_sorted(
    source: &mut impl WordGroups,
    path: &Path,
    binding: Binding,
    budget: usize,
    grams: bool,
) -> Result<WordBuildStats> {
    let mut stats = WordBuildStats::default();
    if grams {
        write_groups(
            source,
            path,
            binding,
            budget,
            true,
            &mut stats,
            std::time::Instant::now(),
        )?;
    } else {
        write_records_direct(source, path, binding, &mut stats)?;
    }
    Ok(stats)
}

/// Gram lists from their spills, each with the grams of later words than the
/// one before: the postings written to `postings`, the directory, the fence
/// table and the postings length.
fn gram_sections<W: Write>(
    mut merged: Merger,
    postings: W,
    scratch: &mut Scratch,
    stats: &mut WordBuildStats,
) -> Result<(W, Spool, Vec<u8>, u64)> {
    // Each gram's list goes to the postings file as it is merged; a common
    // gram's list is never held whole.
    let mut out = GramSections::new(postings, scratch);
    let mut key: Vec<u8> = Vec::new();
    let mut open = false;
    while let Some(k) = merged.least() {
        if !open || k != key.as_slice() {
            if open {
                out.end(&key, stats)?;
            }
            key.clear();
            key.extend_from_slice(k);
            out.begin();
            open = true;
        }
        merged.values(|v| out.value(v))?;
    }
    if open {
        out.end(&key, stats)?;
    }
    drop(merged);
    out.finish()
}

/// Largest piece of one gram list buffered before it is written.
const LIST_PIECE: usize = 4096;

/// Postings written out, the directory set aside and the fence table in
/// memory, from gram lists given in gram byte order.
struct GramSections<W> {
    postings: W,
    directory: Spool,
    fences: Vec<u8>,
    postings_len: u64,
    buffer: Vec<u8>,
    /// The open gram list: its start, length and last value.
    start: u64,
    count: u32,
    previous: Option<u32>,
}
impl<W: Write> GramSections<W> {
    fn new(postings: W, scratch: &mut Scratch) -> Self {
        Self {
            postings,
            directory: scratch.spool(MEMORY),
            fences: Vec::new(),
            postings_len: 0,
            buffer: Vec::new(),
            start: 0,
            count: 0,
            previous: None,
        }
    }
    fn add(&mut self, gram: &[u8], list: &[u32], stats: &mut WordBuildStats) -> Result<()> {
        self.begin();
        for &v in list {
            self.value(v)?;
        }
        self.end(gram, stats)
    }
    fn begin(&mut self) {
        self.buffer.clear();
        self.start = self.postings_len;
        self.count = 0;
        self.previous = None;
    }
    /// The next value of the open list; values ascend.
    fn value(&mut self, v: u32) -> Result<()> {
        if self.previous.is_some_and(|p| v <= p) {
            return Err(Error::Invalid("word dictionary gram list order".into()));
        }
        let before = self.buffer.len();
        put_varint(
            &mut self.buffer,
            self.previous.map_or(u64::from(v), |p| u64::from(v - p)),
        );
        self.postings_len += (self.buffer.len() - before) as u64;
        // Written in pieces: a long list is never held whole.
        if self.buffer.len() >= LIST_PIECE {
            self.postings.write_all(&self.buffer)?;
            self.buffer.clear();
        }
        self.previous = Some(v);
        self.count = self
            .count
            .checked_add(1)
            .ok_or_else(|| Error::Invalid("word dictionary gram list".into()))?;
        Ok(())
    }
    fn end(&mut self, gram: &[u8], stats: &mut WordBuildStats) -> Result<()> {
        if gram.len() > MAX_GRAM_BYTES {
            return Err(Error::Invalid("word dictionary gram width".into()));
        }
        self.postings.write_all(&self.buffer)?;
        self.buffer.clear();
        let start = self.start;
        stats.gram_postings += u64::from(self.count);
        let mut entry = [0u8; GRAM_ENTRY as usize];
        entry[0] = gram.len() as u8;
        entry[1..1 + gram.len()].copy_from_slice(gram);
        entry[16..24].copy_from_slice(&start.to_le_bytes());
        entry[24..28].copy_from_slice(
            &u32::try_from(self.postings_len - start)
                .map_err(|_| Error::Invalid("word dictionary gram list".into()))?
                .to_le_bytes(),
        );
        entry[28..32].copy_from_slice(&self.count.to_le_bytes());
        if stats.grams.is_multiple_of(CHUNK) {
            let mut fence = [0u8; FENCE_ENTRY as usize];
            fence[..1 + MAX_GRAM_BYTES].copy_from_slice(&entry[..1 + MAX_GRAM_BYTES]);
            self.fences.extend_from_slice(&fence);
        }
        self.directory.write_all(&entry)?;
        stats.grams += 1;
        Ok(())
    }
    fn finish(self) -> Result<(W, Spool, Vec<u8>, u64)> {
        Ok((
            self.postings,
            self.directory,
            self.fences,
            self.postings_len,
        ))
    }
}

/// Dictionaries up to this many words build their gram lists in memory: a
/// few MiB at most (about seven grams per word, four bytes each), instead of
/// sorted spills. Merges of commit runs are this small and frequent.
const MEMORY_GRAM_TOKENS: u64 = 100_000;

/// A gram's bytes, zero padded: grams of letters and digits hold no zero
/// byte, so the integer order is the byte order.
fn gram_key(gram: &[u8]) -> u128 {
    let mut b = [0u8; 16];
    b[..gram.len()].copy_from_slice(gram);
    u128::from_be_bytes(b)
}

/// Gram lists of a small dictionary: each distinct gram gets a number; the
/// occurrences are one flat list, read back per gram through counts and
/// offsets. No per-gram allocation, and only the distinct grams are sorted.
#[derive(Default)]
struct MemoryGrams {
    numbers: std::collections::HashMap<u128, u32, std::hash::BuildHasherDefault<KeyHasher>>,
    keys: Vec<u128>,
    counts: Vec<u32>,
    /// The last word each gram was counted for: a gram that occurs twice in
    /// one word is listed once.
    last: Vec<u32>,
    /// Gram numbers in word order; `ends[w]`: the end of those of word
    /// `first + w`.
    occurrences: Vec<u32>,
    ends: Vec<u32>,
    first: u32,
    /// The word before: its bytes, the end of each of its characters, and the
    /// number of the gram that starts at each. Words come in order, so most
    /// of a word's grams are those of the word before, and need no lookup.
    before: Vec<u8>,
    bounds: Vec<usize>,
    row: Vec<u32>,
}

/// Word IDs held at a time while the lists are read back.
const LIST_IDS: u32 = 64 * 1024;

impl MemoryGrams {
    fn word(&mut self, text: &str, id: u32) -> Result<()> {
        let bytes = text.as_bytes();
        let same = (self.before.iter().zip(bytes))
            .take_while(|(a, b)| a == b)
            .count();
        // Whole characters of both words, and the grams within them.
        let shared = self.bounds.partition_point(|&end| end <= same);
        self.bounds.truncate(shared);
        self.row.truncate(shared.saturating_sub(2));
        self.before.truncate(same);
        self.before.extend_from_slice(&bytes[same..]);
        let mut end = self.bounds.last().copied().unwrap_or(0);
        for c in text[end..].chars() {
            end += c.len_utf8();
            self.bounds.push(end);
            let chars = self.bounds.len();
            if chars < 3 {
                continue;
            }
            let start = chars.checked_sub(4).map_or(0, |n| self.bounds[n]);
            let gram = &bytes[start..end];
            if gram.len() > MAX_GRAM_BYTES || gram.contains(&0) {
                return Err(Error::Invalid("word dictionary gram width".into()));
            }
            let next = self.keys.len() as u32;
            let number = *self.numbers.entry(gram_key(gram)).or_insert(next);
            if number == next {
                self.keys.push(gram_key(gram));
                self.counts.push(0);
                self.last.push(u32::MAX);
            }
            self.row.push(number);
        }
        for &number in &self.row {
            let n = number as usize;
            if self.last[n] != id {
                self.last[n] = id;
                self.counts[n] += 1;
                self.occurrences.push(number);
            }
        }
        let end = u32::try_from(self.occurrences.len())
            .map_err(|_| Error::Invalid("word dictionary gram count".into()))?;
        self.ends.push(end);
        Ok(())
    }

    /// Empties it for the words from `first` on; the buffers stay.
    fn clear(&mut self, first: u32) {
        self.numbers.clear();
        self.keys.clear();
        self.counts.clear();
        self.last.clear();
        self.occurrences.clear();
        self.ends.clear();
        self.first = first;
        self.before.clear();
        self.bounds.clear();
        self.row.clear();
    }

    /// Every gram and its list, in gram byte order.
    /// The occurrences are read once for every `most` word IDs, so that the
    /// lists are never all in memory next to them.
    fn lists(&self, most: u32, mut each: impl FnMut(&[u8], &[u32]) -> Result<()>) -> Result<()> {
        const ELSEWHERE: u32 = u32::MAX;
        let mut order: Vec<u32> = (0..self.keys.len() as u32).collect();
        order.sort_unstable_by_key(|&n| self.keys[n as usize]);
        // Where each gram's list of this reading goes on in `ids`.
        let mut at = vec![ELSEWHERE; self.keys.len()];
        let mut ids: Vec<u32> = Vec::new();
        let mut rest = order.as_slice();
        while !rest.is_empty() {
            let mut total = 0u32;
            let mut taken = 0;
            for &n in rest {
                let count = self.counts[n as usize];
                if taken > 0 && total + count > most {
                    break;
                }
                at[n as usize] = total;
                total += count;
                taken += 1;
            }
            let (now, later) = rest.split_at(taken);
            rest = later;
            ids.clear();
            ids.resize(total as usize, 0);
            let mut start = 0usize;
            for (word, &end) in self.ends.iter().enumerate() {
                for &number in &self.occurrences[start..end as usize] {
                    let slot = &mut at[number as usize];
                    if *slot != ELSEWHERE {
                        ids[*slot as usize] = self.first + word as u32;
                        *slot += 1;
                    }
                }
                start = end as usize;
            }
            let mut from = 0usize;
            for &n in now {
                let count = self.counts[n as usize] as usize;
                let bytes = self.keys[n as usize].to_be_bytes();
                let len = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
                each(&bytes[..len], &ids[from..from + count])?;
                from += count;
                at[n as usize] = ELSEWHERE;
            }
        }
        Ok(())
    }
}

/// A fast hash of the 128-bit gram keys; the default SipHash costs more
/// than the rest of the build. The final mix spreads the high key bytes to
/// the low bits: zero padding leaves the low bytes of short grams equal.
#[derive(Default)]
struct KeyHasher(u64);
impl std::hash::Hasher for KeyHasher {
    fn finish(&self) -> u64 {
        let mut h = self.0;
        h ^= h >> 33;
        h = h.wrapping_mul(0xff51_afd7_ed55_8ccd);
        h ^= h >> 33;
        h = h.wrapping_mul(0xc4ce_b9fe_1a85_ec53);
        h ^ (h >> 33)
    }
    fn write(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.write_u64(u64::from(*b));
        }
    }
    fn write_u64(&mut self, v: u64) {
        self.0 = (self.0.rotate_left(5) ^ v).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
    }
    fn write_u128(&mut self, v: u128) {
        self.write_u64(v as u64);
        self.write_u64((v >> 64) as u64);
    }
}

/// Gram lists of a dictionary, fed its words in order. They are kept in
/// memory: each list grows in word ID order and only the distinct grams are
/// sorted. Past `most` pairs of a larger dictionary, the lists so far are
/// spilled and merged at the end. Both ways write the same bytes.
pub(crate) struct GramCollector {
    grams: MemoryGrams,
    most: usize,
    spills: Vec<Spool>,
    /// Spill bytes that may still stay in memory.
    memory: usize,
    scratch: Scratch,
    temporary: PathBuf,
    next: u32,
}

impl GramCollector {
    /// For the gram file at `path`; `words` bounds the dictionary's size.
    pub(crate) fn new(path: &Path, budget: usize, words: u64) -> Result<Self> {
        Self::with_limit(path, budget, words, MEMORY_GRAM_TOKENS)
    }
    fn with_limit(path: &Path, budget: usize, words: u64, memory_tokens: u64) -> Result<Self> {
        let temporary = temporary_for(path)?;
        Ok(Self {
            grams: MemoryGrams::default(),
            // Four bytes for each pair, and as many for the grams' tables.
            // Smaller spills take no longer to merge, but each may be a file:
            // about 32 of them, for the 8 pairs that a word has on average.
            most: if words <= memory_tokens {
                usize::MAX
            } else {
                let pairs = usize::try_from(words / 4).unwrap_or(usize::MAX);
                pairs.clamp(budget / 32, budget / 8)
            },
            spills: Vec::new(),
            memory: SORT_MEMORY,
            scratch: Scratch {
                base: temporary.clone(),
                next: 0,
                files: Vec::new(),
            },
            temporary,
            next: 0,
        })
    }
    /// The next word of the dictionary, in word order.
    pub(crate) fn word(&mut self, token: &[u8]) -> Result<()> {
        let text = std::str::from_utf8(token)
            .map_err(|_| Error::Corrupt("word dictionary token UTF-8".into()))?;
        let id = self.next;
        // A word has fewer grams than bytes: the pairs stay within `most`, and
        // the buffer that holds them does not grow past it.
        if !self.grams.occurrences.is_empty()
            && self.grams.occurrences.len().saturating_add(token.len()) > self.most
        {
            self.spill()?;
        }
        self.grams.word(text, id)?;
        self.next = self
            .next
            .checked_add(1)
            .ok_or_else(|| Error::Invalid("word dictionary token count".into()))?;
        Ok(())
    }
    fn spill(&mut self) -> Result<()> {
        let mut spill = Spill::new(&mut self.scratch, self.memory);
        self.grams.lists(LIST_IDS, |gram, words| {
            spill.key(gram, words[0])?;
            words
                .windows(2)
                .try_for_each(|pair| spill.gap(pair[1] - pair[0]))
        })?;
        let spool = spill.finish()?;
        self.memory -= spool.in_memory();
        self.spills.push(spool);
        self.grams.clear(self.next);
        Ok(())
    }
    /// Write the gram file of the dictionary that `binding`, `tokens` and
    /// `table_crc` describe: the words fed must be exactly its words.
    pub(crate) fn finish(
        self,
        path: &Path,
        binding: Binding,
        tokens: u64,
        table_crc: u32,
    ) -> Result<WordBuildStats> {
        self.prepare()?.finish(path, binding, tokens, table_crc)
    }
    /// The gram lists, written after a zero header to a temporary file: all
    /// but the header that binds them to their dictionary.
    pub(crate) fn prepare(mut self) -> Result<PreparedGrams> {
        let mut stats = WordBuildStats {
            tokens: u64::from(self.next),
            ..WordBuildStats::default()
        };
        let temporary = self.temporary.clone();
        let result = (|| -> Result<(File, u64, u64, u32)> {
            let file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temporary)?;
            let mut out = BufWriter::with_capacity(BLOCK as usize, Paced::new(file));
            out.write_all(&[0u8; HEADER as usize])?;
            // The lists go to their place in the file as they are made; the
            // directory follows them.
            let out = Checked {
                out,
                blocks: Blocks {
                    block: Vec::with_capacity(BLOCK as usize),
                    table: Vec::new(),
                },
            };
            let (out, mut directory, fences, postings_len) = if self.spills.is_empty() {
                let mut out = GramSections::new(out, &mut self.scratch);
                self.grams
                    .lists(LIST_IDS, |gram, words| out.add(gram, words, &mut stats))?;
                out.finish()?
            } else {
                self.spill()?;
                self.grams = MemoryGrams::default();
                let merged = Merger::of_spills(std::mem::take(&mut self.spills))?;
                gram_sections(merged, out, &mut self.scratch, &mut stats)?
            };
            let Checked {
                mut out,
                mut blocks,
            } = out;
            let off_directory = HEADER + postings_len;
            let data_end = off_directory + stats.grams * GRAM_ENTRY + fences.len() as u64;
            copy_spool(&mut directory, &mut out, &mut blocks)?;
            blocks.feed(&fences);
            out.write_all(&fences)?;
            let table = blocks.finish();
            out.write_all(&table)?;
            stats.bytes = data_end + table.len() as u64;
            let out = out.into_inner().map_err(|e| Error::Io(e.into_error()))?;
            Ok((out.file, off_directory, data_end, crc(&table)))
        })();
        match result {
            Ok((file, off_directory, data_end, block_crc)) => Ok(PreparedGrams {
                file: Some(file),
                temporary,
                off_directory,
                data_end,
                block_crc,
                stats,
            }),
            Err(e) => {
                let _ = std::fs::remove_file(&temporary);
                Err(e)
            }
        }
    }
}

/// Gram lists written but for their header; removed when dropped unfinished.
pub(crate) struct PreparedGrams {
    file: Option<File>,
    temporary: PathBuf,
    off_directory: u64,
    data_end: u64,
    block_crc: u32,
    stats: WordBuildStats,
}

impl PreparedGrams {
    /// Bind the gram lists to their dictionary, sync and publish at `path`.
    pub(crate) fn finish(
        mut self,
        path: &Path,
        binding: Binding,
        tokens: u64,
        table_crc: u32,
    ) -> Result<WordBuildStats> {
        if self.stats.tokens != tokens {
            return Err(Error::Corrupt("word dictionary token count".into()));
        }
        let b = binding;
        let mut h = [0u8; HEADER as usize];
        h[..8].copy_from_slice(GRAMS_MAGIC);
        h[8..12].copy_from_slice(&GRAMS_VERSION.to_le_bytes());
        h[12..16].copy_from_slice(&(BLOCK as u32).to_le_bytes());
        h[16..24].copy_from_slice(&b.run.to_le_bytes());
        h[24..32].copy_from_slice(&b.end.to_le_bytes());
        h[32..36].copy_from_slice(&b.checksum.to_le_bytes());
        h[40..48].copy_from_slice(&b.sequence.to_le_bytes());
        h[48..56].copy_from_slice(&b.slots.to_le_bytes());
        h[56..64].copy_from_slice(&tokens.to_le_bytes());
        h[64..68].copy_from_slice(&table_crc.to_le_bytes());
        h[72..80].copy_from_slice(&self.stats.grams.to_le_bytes());
        h[80..88].copy_from_slice(&HEADER.to_le_bytes());
        h[88..96].copy_from_slice(&self.off_directory.to_le_bytes());
        h[96..104].copy_from_slice(&self.data_end.to_le_bytes());
        h[112..116].copy_from_slice(&self.block_crc.to_le_bytes());
        let header_crc = crc(&h[..124]);
        h[124..128].copy_from_slice(&header_crc.to_le_bytes());
        let result = (|| -> Result<()> {
            let mut file = self
                .file
                .take()
                .ok_or_else(|| Error::Invalid("gram file finished twice".into()))?;
            file.seek(SeekFrom::Start(0))?;
            file.write_all(&h)?;
            crate::durable::sync(&file)?;
            drop(file);
            crate::durable::rename(&self.temporary, path)?;
            crate::manifest::sync_dir(path.parent().unwrap_or(Path::new(".")))
        })();
        match result {
            Ok(()) => Ok(std::mem::take(&mut self.stats)),
            Err(e) => Err(e),
        }
    }
}

impl Drop for PreparedGrams {
    fn drop(&mut self) {
        // After a publish the temporary name no longer exists.
        drop(self.file.take());
        let _ = std::fs::remove_file(&self.temporary);
    }
}

/// Gram lists over the words of `words`, in their own file at `path`:
/// built from the word records, without reading documents. The file binds
/// the dictionary's run, word count and block table.
pub(crate) fn build_grams(
    words: &super::words::WordIndex,
    path: &Path,
    budget: usize,
) -> Result<WordBuildStats> {
    build_grams_with(words, path, budget, MEMORY_GRAM_TOKENS)
}

/// `build_grams`; dictionaries of at most `memory_tokens` words build in
/// memory, larger ones through sorted spills. Both write the same bytes.
pub(crate) fn build_grams_with(
    words: &super::words::WordIndex,
    path: &Path,
    budget: usize,
    memory_tokens: u64,
) -> Result<WordBuildStats> {
    let mut grams = GramCollector::with_limit(path, budget, words.tokens(), memory_tokens)?;
    let mut records = words.records();
    while let Some(text) = records.next_word()? {
        grams.word(text)?;
    }
    grams.finish(path, words.binding(), words.tokens(), words.table_crc())
}

/// Where a word stream's words go besides the dictionary.
pub(crate) trait WordSink {
    fn word(&mut self, token: &[u8]) -> Result<()>;
    /// After the last word.
    fn end(&mut self) -> Result<()> {
        Ok(())
    }
}
impl WordSink for &mut GramCollector {
    fn word(&mut self, token: &[u8]) -> Result<()> {
        GramCollector::word(self, token)
    }
}

/// Words sent to another thread in batches (length-prefixed), so a gram
/// collector there runs beside the dictionary writer.
pub(crate) struct WordBatches {
    sender: Option<std::sync::mpsc::SyncSender<Vec<u8>>>,
    batch: Vec<u8>,
}
const WORD_BATCH: usize = 64 * 1024;
impl WordBatches {
    pub(crate) fn new(sender: std::sync::mpsc::SyncSender<Vec<u8>>) -> Self {
        Self {
            sender: Some(sender),
            batch: Vec::with_capacity(WORD_BATCH),
        }
    }
    fn send(&mut self) -> Result<()> {
        let batch = std::mem::replace(&mut self.batch, Vec::with_capacity(WORD_BATCH));
        self.sender
            .as_ref()
            .ok_or_else(|| Error::Invalid("word batches ended".into()))?
            .send(batch)
            // The collector stopped: its own error is the one reported.
            .map_err(|_| Error::Invalid("gram collector stopped".into()))
    }
    /// Feed every word of the batches from `receiver` to `grams`.
    pub(crate) fn collect(
        receiver: std::sync::mpsc::Receiver<Vec<u8>>,
        grams: &mut GramCollector,
    ) -> Result<()> {
        for batch in receiver {
            let mut at = 0;
            while at < batch.len() {
                let len = batch
                    .get(at..at + 4)
                    .map(|b| u32::from_le_bytes(b.try_into().unwrap()) as usize)
                    .ok_or_else(|| Error::Invalid("word batch".into()))?;
                let word = batch
                    .get(at + 4..at + 4 + len)
                    .ok_or_else(|| Error::Invalid("word batch".into()))?;
                grams.word(word)?;
                at += 4 + len;
            }
        }
        Ok(())
    }
}
impl WordSink for WordBatches {
    fn word(&mut self, token: &[u8]) -> Result<()> {
        let len = u32::try_from(token.len())
            .map_err(|_| Error::Invalid("word dictionary token length".into()))?;
        // Sent before the word would grow the batch past its capacity.
        if !self.batch.is_empty() && self.batch.len() + 4 + token.len() > WORD_BATCH {
            self.send()?;
        }
        self.batch.extend_from_slice(&len.to_le_bytes());
        self.batch.extend_from_slice(token);
        Ok(())
    }
    fn end(&mut self) -> Result<()> {
        if !self.batch.is_empty() {
            self.send()?;
        }
        self.sender = None;
        Ok(())
    }
}

/// A word stream that also feeds its words to a sink.
pub(crate) struct Collecting<S, K> {
    pub(crate) inner: S,
    pub(crate) grams: K,
}
impl<S: WordGroups, K: WordSink> WordGroups for Collecting<S, K> {
    fn advance(&mut self) -> Result<bool> {
        if !self.inner.advance()? {
            self.grams.end()?;
            return Ok(false);
        }
        self.grams.word(self.inner.word())?;
        Ok(true)
    }
    fn word(&self) -> &[u8] {
        self.inner.word()
    }
    fn slots(&self) -> &[u32] {
        self.inner.slots()
    }
    fn counts(&self) -> &[u8] {
        self.inner.counts()
    }
    fn lengths(&mut self, slots: usize) -> Result<Vec<u16>> {
        self.inner.lengths(slots)
    }
}

/// Words and slot lists only, written straight into `path` for a run that
/// is not published yet: no copy or rename of the output. The slot lists
/// stream to the file; the front-coded words go to one scratch file and are
/// appended after them, and the block table (8 bytes per 16 words) stays in
/// memory. Block checksums are computed as the bytes are written. A crash leaves the file of an unpublished run, which
/// maintenance collects with that run's other files.
#[cfg(test)]
fn write_records_direct(
    source: &mut impl WordGroups,
    path: &Path,
    binding: Binding,
    stats: &mut WordBuildStats,
) -> Result<()> {
    *stats = write_records(source, path, binding.slots)?.finish(binding)?;
    Ok(())
}

/// Word records written into a new run's dictionary file before the run's
/// source exists: `finish` writes the header that binds them to the run and
/// syncs. The header is zero until then, so a file left by a crash before
/// `finish` never loads; maintenance collects it with the unpublished run.
pub(crate) struct PendingRecords {
    file: File,
    path: PathBuf,
    slots: u64,
    off_text: u64,
    off_blocks: u64,
    off_counts: u64,
    data_end: u64,
    table_crc: u32,
    stats: WordBuildStats,
}

/// Write the records of `source` (slots below `slots`) after a zero header.
pub(crate) fn write_records(
    source: &mut impl WordGroups,
    path: &Path,
    slots: u64,
) -> Result<PendingRecords> {
    // Read access too: a commit loads the dictionary through this handle.
    let file = super::deny_writers(OpenOptions::new().read(true).write(true).create_new(true))
        .open(path)?;
    let mut stats = WordBuildStats::default();
    let result = (|| -> Result<PendingRecords> {
        let mut out = BufWriter::with_capacity(BLOCK as usize, Paced::new(file));
        out.write_all(&[0u8; HEADER as usize])?;
        let mut blocks = Blocks {
            block: Vec::with_capacity(BLOCK as usize),
            table: Vec::new(),
        };
        // Front-coded words are set aside (a file is removed on drop; strict
        // open removes one left by a crash) and follow the slot lists.
        let mut text = Scratch {
            base: temporary_for(path)?,
            next: 0,
            files: Vec::new(),
        }
        .spool(MEMORY);
        let mut counts = Counts::new(
            source,
            slots,
            &mut Scratch {
                base: temporary_for(path)?,
                next: 0,
                files: Vec::new(),
            },
        )?;
        let mut words = Vec::new();
        let mut encoder = BlockEncoder::default();
        let mut table = Vec::new();
        let mut postings_len = 0u64;
        let mut list = slot_lists::Writer::default();
        let mut previous: Vec<u8> = Vec::new();
        while source.advance()? {
            crate::engine::maintenance::check()?;
            let (token, run_slots) = (source.word(), source.slots());
            if token.is_empty()
                || (stats.tokens > 0 && previous.as_slice() >= token)
                || run_slots.is_empty()
                || run_slots.windows(2).any(|w| w[0] >= w[1])
                || u64::from(*run_slots.last().unwrap()) >= slots
            {
                return Err(Error::Corrupt("word dictionary input order".into()));
            }
            previous.clear();
            previous.extend_from_slice(token);
            stats.word_postings += run_slots.len() as u64;
            list.put(run_slots);
            blocks.feed(&list.bytes);
            out.write_all(&list.bytes)?;
            postings_len += list.bytes.len() as u64;
            counts.push(run_slots, &list.starts, source.counts())?;
            words.clear();
            encoder.push(token, list.bytes.len() as u64, &mut words, &mut table)?;
            text.write_all(&words)?;
            stats.tokens += 1;
            if stats.tokens >= u64::from(u32::MAX) {
                return Err(Error::Invalid("word dictionary token count".into()));
            }
        }
        let text_len = encoder.finish(&mut table)?;
        copy_spool(&mut text, &mut out, &mut blocks)?;
        drop(text);
        blocks.feed(&table);
        out.write_all(&table)?;
        let off_text = HEADER + postings_len;
        let off_blocks = off_text + text_len;
        let off_counts = off_blocks + table.len() as u64;
        let data_end = off_counts + counts.finish(&mut out, &mut blocks)?;
        let table = blocks.finish();
        out.write_all(&table)?;
        stats.bytes = data_end + table.len() as u64;
        let out = out.into_inner().map_err(|e| Error::Io(e.into_error()))?;
        Ok(PendingRecords {
            file: out.file,
            path: path.to_path_buf(),
            slots,
            off_text,
            off_blocks,
            off_counts,
            data_end,
            table_crc: crc(&table),
            stats,
        })
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(path);
    }
    result
}

impl PendingRecords {
    /// Words written.
    pub(crate) fn tokens(&self) -> u64 {
        self.stats.tokens
    }
    /// Checksum of the block table, which the gram file header binds.
    pub(crate) fn table_crc(&self) -> u32 {
        self.table_crc
    }
    /// `finish`, then the dictionary loaded through the writer's handle:
    /// opening the just-written file again by path is slow on Windows. A
    /// dictionary that does not load leaves the run on the trigram path.
    pub(crate) fn finish_loaded(
        self,
        binding: Binding,
    ) -> Result<(WordBuildStats, Option<super::words::WordIndex>)> {
        let file = self.file.try_clone()?;
        let path = self.path.clone();
        let stats = self.finish(binding)?;
        Ok((
            stats,
            super::words::WordIndex::from_file(&path, file, binding).ok(),
        ))
    }
    /// Write the header binding the records to their run, and sync.
    pub(crate) fn finish(mut self, binding: Binding) -> Result<WordBuildStats> {
        let result = (|| -> Result<()> {
            if binding.slots != self.slots {
                return Err(Error::Corrupt("word dictionary slot binding".into()));
            }
            let mut h = [0u8; HEADER as usize];
            h[..8].copy_from_slice(MAGIC);
            h[8..12].copy_from_slice(&VERSION.to_le_bytes());
            h[12..16].copy_from_slice(&(BLOCK as u32).to_le_bytes());
            h[16..24].copy_from_slice(&binding.run.to_le_bytes());
            h[24..32].copy_from_slice(&binding.end.to_le_bytes());
            h[32..36].copy_from_slice(&binding.checksum.to_le_bytes());
            // Flags 0: no gram lists.
            h[40..48].copy_from_slice(&binding.sequence.to_le_bytes());
            h[48..56].copy_from_slice(&binding.slots.to_le_bytes());
            h[56..64].copy_from_slice(&self.stats.tokens.to_le_bytes());
            h[72..80].copy_from_slice(&self.off_text.to_le_bytes());
            h[80..88].copy_from_slice(&self.off_blocks.to_le_bytes());
            h[88..96].copy_from_slice(&self.off_counts.to_le_bytes());
            h[96..104].copy_from_slice(&self.off_counts.to_le_bytes());
            h[104..112].copy_from_slice(&self.data_end.to_le_bytes());
            h[112..116].copy_from_slice(&self.table_crc.to_le_bytes());
            h[116..124].copy_from_slice(&self.off_counts.to_le_bytes());
            let header_crc = crc(&h[..124]);
            h[124..128].copy_from_slice(&header_crc.to_le_bytes());
            self.file.seek(SeekFrom::Start(0))?;
            self.file.write_all(&h)?;
            crate::durable::sync(&self.file)?;
            #[cfg(test)]
            if let Some(marker) = std::env::var_os("FDB_TEST_WORDS_MARKER") {
                std::fs::write(marker, "written")?;
                loop {
                    std::thread::park();
                }
            }
            Ok(())
        })();
        match result {
            Ok(()) => Ok(self.stats),
            Err(e) => {
                drop(self.file);
                let _ = std::fs::remove_file(&self.path);
                Err(e)
            }
        }
    }
}

fn write_groups(
    source: &mut impl WordGroups,
    path: &Path,
    binding: Binding,
    budget: usize,
    with_grams: bool,
    stats: &mut WordBuildStats,
    phase: std::time::Instant,
) -> Result<()> {
    let temporary = temporary_for(path)?;
    let mut scratch = Scratch {
        base: temporary.clone(),
        next: 0,
        files: Vec::new(),
    };
    // 2. Slot lists and front-coded words in scratch files, the block table
    // in memory; trigram pairs for the gram lists.
    let (_, postings_file) = scratch.create()?;
    let (_, text_file) = scratch.create()?;
    let mut counts = Counts::new(source, binding.slots, &mut scratch)?;
    let mut word_postings = BufWriter::with_capacity(READ_BUFFER, postings_file);
    let mut word_text = BufWriter::with_capacity(READ_BUFFER, text_file);
    let mut table = Vec::new();
    let mut encoder = BlockEncoder::default();
    let mut grams = Sorter::new(budget);
    let mut slots_len = 0u64;
    let mut list = slot_lists::Writer::default();
    let (mut bounds, mut windows) = (Vec::new(), Vec::new());
    let mut token_id = 0u32;
    let mut previous: Vec<u8> = Vec::new();
    while source.advance()? {
        let (token, slots) = (source.word(), source.slots());
        let text = std::str::from_utf8(token)
            .map_err(|_| Error::Corrupt("word dictionary spill UTF-8".into()))?;
        if token.is_empty()
            || (token_id > 0 && previous.as_slice() >= token)
            || slots.is_empty()
            || slots.windows(2).any(|w| w[0] >= w[1])
            || u64::from(*slots.last().unwrap()) >= binding.slots
        {
            return Err(Error::Corrupt("word dictionary input order".into()));
        }
        previous.clear();
        previous.extend_from_slice(token);
        stats.word_postings += slots.len() as u64;
        list.put(slots);
        word_postings.write_all(&list.bytes)?;
        slots_len += list.bytes.len() as u64;
        counts.push(slots, &list.starts, source.counts())?;
        encoder.push(token, list.bytes.len() as u64, &mut word_text, &mut table)?;
        if with_grams {
            for_each_gram(text, &mut bounds, &mut windows, |g| {
                grams.push(&mut scratch, g, token_id)
            })?;
        }
        token_id = token_id
            .checked_add(1)
            .filter(|&t| t < u32::MAX)
            .ok_or_else(|| Error::Invalid("word dictionary token count".into()))?;
    }
    let text_len = encoder.finish(&mut table)?;
    stats.tokens = u64::from(token_id);
    let mut word_postings = word_postings
        .into_inner()
        .map_err(|e| Error::Io(e.into_error()))?;
    let mut word_text = word_text
        .into_inner()
        .map_err(|e| Error::Io(e.into_error()))?;

    stats.phase_us[2] = phase.elapsed().as_micros() as u64;
    let phase = std::time::Instant::now();
    // 3. Gram lists, directory and fences.
    let (_, postings_file) = scratch.create()?;
    let postings = BufWriter::with_capacity(READ_BUFFER, postings_file);
    let (postings, mut directory, fences, postings_len) =
        gram_sections(grams.finish(&mut scratch)?, postings, &mut scratch, stats)?;
    let mut postings = postings
        .into_inner()
        .map_err(|e| Error::Io(e.into_error()))?;

    let off_text = HEADER + slots_len;
    let off_blocks = off_text + text_len;
    let off_gram_postings = off_blocks + table.len() as u64;
    let off_gram_directory = off_gram_postings + postings_len;
    let off_counts = off_gram_directory + stats.grams * GRAM_ENTRY + fences.len() as u64;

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
        copy_section(&mut word_postings, &mut out, &mut blocks, &mut chunk)?;
        copy_section(&mut word_text, &mut out, &mut blocks, &mut chunk)?;
        blocks.feed(&table);
        out.write_all(&table)?;
        copy_section(&mut postings, &mut out, &mut blocks, &mut chunk)?;
        copy_spool(&mut directory, &mut out, &mut blocks)?;
        blocks.feed(&fences);
        out.write_all(&fences)?;
        let data_end = off_counts + counts.finish(&mut out, &mut blocks)?;
        let table = blocks.finish();
        out.write_all(&table)?;
        let mut h = [0u8; HEADER as usize];
        h[..8].copy_from_slice(MAGIC);
        h[8..12].copy_from_slice(&VERSION.to_le_bytes());
        h[12..16].copy_from_slice(&(BLOCK as u32).to_le_bytes());
        h[16..24].copy_from_slice(&binding.run.to_le_bytes());
        h[24..32].copy_from_slice(&binding.end.to_le_bytes());
        h[32..36].copy_from_slice(&binding.checksum.to_le_bytes());
        let flags = if with_grams { FLAG_GRAMS } else { 0 };
        h[36..40].copy_from_slice(&flags.to_le_bytes());
        h[40..48].copy_from_slice(&binding.sequence.to_le_bytes());
        h[48..56].copy_from_slice(&binding.slots.to_le_bytes());
        h[56..64].copy_from_slice(&stats.tokens.to_le_bytes());
        h[64..72].copy_from_slice(&stats.grams.to_le_bytes());
        h[72..80].copy_from_slice(&off_text.to_le_bytes());
        h[80..88].copy_from_slice(&off_blocks.to_le_bytes());
        h[88..96].copy_from_slice(&off_gram_postings.to_le_bytes());
        h[96..104].copy_from_slice(&off_gram_directory.to_le_bytes());
        h[104..112].copy_from_slice(&data_end.to_le_bytes());
        h[112..116].copy_from_slice(&crc(&table).to_le_bytes());
        h[116..124].copy_from_slice(&off_counts.to_le_bytes());
        let header_crc = crc(&h[..124]);
        h[124..128].copy_from_slice(&header_crc.to_le_bytes());
        let mut file = out.into_inner().map_err(|e| Error::Io(e.into_error()))?;
        file.seek(SeekFrom::Start(0))?;
        file.write_all(&h)?;
        crate::durable::sync(&file)?;
        drop(file);
        #[cfg(test)]
        if let Some(marker) = std::env::var_os("FDB_TEST_WORDS_MARKER") {
            std::fs::write(marker, "temporary")?;
            loop {
                std::thread::park();
            }
        }
        crate::durable::rename(&temporary, path)?;
        crate::manifest::sync_dir(path.parent().unwrap_or(Path::new(".")))?;
        Ok(data_end + table.len() as u64)
    })();
    drop(scratch);
    stats.phase_us[4] = phase.elapsed().as_micros() as u64;
    match result {
        Ok(bytes) => {
            stats.bytes = bytes;
            Ok(())
        }
        Err(e) => {
            let _ = std::fs::remove_file(&temporary);
            Err(e)
        }
    }
}

/// Bytes a commit's word table holds before it spills its words, sorted, to
/// a scratch file; its own bound, outside the index admission.
pub(crate) const COMMIT_WORDS_BUDGET: usize = 3 * 1024 * 1024;
const NO_ENTRY: u32 = u32::MAX;
/// Slot pool block: next block, used count, then `POOL_SLOTS` slots.
const POOL_BLOCK: usize = 8;
const POOL_SLOTS: u32 = 6;

/// One distinct word of the commit. Its first builder slot is kept here, so
/// a word of one document needs nothing else; later slots go to linked
/// blocks of the shared pool.
struct Entry {
    at: u32,
    len: u32,
    hash: u32,
    first: u32,
    last: u32,
    head: u32,
    tail: u32,
    /// Occurrences in document `last` (`counts::IN_TITLE`). That document
    /// joins the lists when the next one comes: a word met again only counts.
    count: u32,
}

/// Slots of `e`, with their codes, in insertion order.
fn entry_slots(pool: &[u32], e: &Entry, out: &mut Vec<u32>) {
    if e.first != NO_ENTRY {
        out.push(e.first);
    }
    let mut block = e.head;
    while block != NO_ENTRY {
        let at = block as usize * POOL_BLOCK;
        let n = pool[at + 1] as usize;
        out.extend_from_slice(&pool[at + 2..at + 2 + n]);
        block = pool[at];
    }
    out.push(with_code(e.last, e.count));
}

/// Words of the documents of one commit, collected while its run index is
/// built: a hash table from each distinct word to its builder slots. A word
/// met again in the same document is not added again, so nothing is sorted
/// per document; only the distinct words are sorted, once. Above
/// `COMMIT_WORDS_BUDGET` the table spills its words, sorted, to a scratch
/// file and starts empty. `into_groups` maps the slots to the run's IDs.
pub(crate) struct WordPairs {
    arena: Vec<u8>,
    entries: Vec<Entry>,
    /// Linked blocks of later slots, `POOL_BLOCK` words each.
    pool: Vec<u32>,
    /// Open addressing over `entries`; `NO_ENTRY` is free.
    table: Vec<u32>,
    bytes: usize,
    /// Words of each document, and of its title.
    lengths: Vec<(u32, u32)>,
    spills: Vec<PathBuf>,
    scratch: Scratch,
}

/// FxHash-style hash of a word; equal words hash equally in one process.
fn word_hash(bytes: &[u8]) -> u32 {
    const K: u64 = 0x517c_c1b7_2722_0a95;
    let mut h = 0u64;
    let (chunks, rest) = bytes.as_chunks::<8>();
    for c in chunks {
        h = (h.rotate_left(5) ^ u64::from_le_bytes(*c)).wrapping_mul(K);
    }
    let mut tail = [0u8; 8];
    tail[..rest.len()].copy_from_slice(rest);
    h = (h.rotate_left(5) ^ u64::from_le_bytes(tail) ^ bytes.len() as u64).wrapping_mul(K);
    (h >> 32) as u32
}

impl WordPairs {
    /// Spill files go to `dir` under a scratch name strict open removes.
    pub(crate) fn new(dir: &Path) -> Self {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let base = dir.join(format!(
            "run-0000000000000000.build-{}-{}-3",
            std::process::id(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        Self {
            arena: Vec::new(),
            entries: Vec::new(),
            pool: Vec::new(),
            table: Vec::new(),
            bytes: 0,
            lengths: Vec::new(),
            spills: Vec::new(),
            scratch: Scratch {
                base,
                next: 0,
                files: Vec::new(),
            },
        }
    }

    /// Add the distinct words of one part of a document's folded title and
    /// text.
    /// Parts of one document arrive together, and a repeated word adds its
    /// slot once per table. The table spills whenever it is over budget, in
    /// the middle of a large document too; a word of that document can then
    /// be in two spill files, and `MappedGroups` joins the repeated slot; its
    /// count is then only close.
    pub(crate) fn add_part(&mut self, title: &str, text: &str, slot: u32) -> Result<()> {
        // One less: `NO_ENTRY` is no slot with its code.
        if u64::from(slot) >= counts::MAX_SLOTS - 1 {
            return Err(Error::Invalid("commit word slot".into()));
        }
        let (mut in_title, mut in_text) = (0u32, 0u32);
        for word in super::words::words_of(title) {
            self.insert(word.as_bytes(), slot, counts::IN_TITLE | 1)?;
            in_title += 1;
        }
        for word in super::words::words_of(text) {
            self.insert(word.as_bytes(), slot, 1)?;
            in_text += 1;
        }
        if self.lengths.len() <= slot as usize {
            self.lengths.resize(slot as usize + 1, (0, 0));
        }
        let length = &mut self.lengths[slot as usize];
        length.0 = length.0.saturating_add(in_title).saturating_add(in_text);
        length.1 = length.1.saturating_add(in_title);
        if self.bytes > COMMIT_WORDS_BUDGET {
            self.spill()?;
        }
        Ok(())
    }

    fn insert(&mut self, word: &[u8], slot: u32, add: u32) -> Result<()> {
        if self.entries.len() * 2 >= self.table.len() {
            self.grow();
        }
        let hash = word_hash(word);
        let mask = self.table.len() - 1;
        let mut at = hash as usize & mask;
        loop {
            let e = self.table[at];
            if e == NO_ENTRY {
                break;
            }
            let entry = &mut self.entries[e as usize];
            if entry.hash == hash
                && &self.arena[entry.at as usize..(entry.at + entry.len) as usize] == word
            {
                // Slots arrive in document order: one check finds repeats.
                if entry.last == slot {
                    entry.count = counts::add(entry.count, add);
                    return Ok(());
                }
                let value = with_code(entry.last, entry.count);
                (entry.last, entry.count) = (slot, add);
                if entry.first == NO_ENTRY {
                    entry.first = value;
                    return Ok(());
                }
                let tail = entry.tail;
                if tail == NO_ENTRY || self.pool[tail as usize * POOL_BLOCK + 1] == POOL_SLOTS {
                    let block = u32::try_from(self.pool.len() / POOL_BLOCK)
                        .map_err(|_| Error::Invalid("commit word pool".into()))?;
                    self.pool
                        .extend_from_slice(&[NO_ENTRY, 0, 0, 0, 0, 0, 0, 0]);
                    if tail == NO_ENTRY {
                        entry.head = block;
                    } else {
                        self.pool[tail as usize * POOL_BLOCK] = block;
                    }
                    entry.tail = block;
                    self.bytes += POOL_BLOCK * 4;
                }
                let at = entry.tail as usize * POOL_BLOCK;
                let n = self.pool[at + 1];
                self.pool[at + 2 + n as usize] = value;
                self.pool[at + 1] = n + 1;
                return Ok(());
            }
            at = (at + 1) & mask;
        }
        let start = u32::try_from(self.arena.len())
            .map_err(|_| Error::Invalid("commit word buffer".into()))?;
        self.arena.extend_from_slice(word);
        self.table[at] = self.entries.len() as u32;
        self.entries.push(Entry {
            at: start,
            len: word.len() as u32,
            hash,
            first: NO_ENTRY,
            last: slot,
            head: NO_ENTRY,
            tail: NO_ENTRY,
            count: add,
        });
        // The entry, its word and its share of a half-full table.
        self.bytes += word.len() + std::mem::size_of::<Entry>() + 8;
        Ok(())
    }

    fn grow(&mut self) {
        let size = (self.table.len() * 2).max(1024);
        self.table = vec![NO_ENTRY; size];
        let mask = size - 1;
        for (n, entry) in self.entries.iter().enumerate() {
            let mut at = entry.hash as usize & mask;
            while self.table[at] != NO_ENTRY {
                at = (at + 1) & mask;
            }
            self.table[at] = n as u32;
        }
    }

    /// Entry indices in word order.
    fn sorted(&self) -> Vec<u32> {
        let word = |e: &Entry| &self.arena[e.at as usize..(e.at + e.len) as usize];
        let mut order: Vec<(u64, u32)> = self
            .entries
            .iter()
            .enumerate()
            .map(|(n, e)| (prefix(word(e)), n as u32))
            .collect();
        order.sort_unstable_by(|a, b| {
            a.0.cmp(&b.0).then_with(|| {
                word(&self.entries[a.1 as usize]).cmp(word(&self.entries[b.1 as usize]))
            })
        });
        order.into_iter().map(|(_, n)| n).collect()
    }

    /// Write the table's words, sorted, to a scratch file and empty it.
    fn spill(&mut self) -> Result<()> {
        if self.entries.is_empty() {
            return Ok(());
        }
        let (path, file) = self.scratch.create()?;
        let mut out = BufWriter::with_capacity(64 * 1024, file);
        let mut head = Vec::with_capacity(16);
        let mut slots = Vec::new();
        for n in self.sorted() {
            let e = &self.entries[n as usize];
            slots.clear();
            entry_slots(&self.pool, e, &mut slots);
            head.clear();
            put_varint(&mut head, u64::from(e.len));
            out.write_all(&head)?;
            out.write_all(&self.arena[e.at as usize..(e.at + e.len) as usize])?;
            head.clear();
            put_varint(&mut head, slots.len() as u64);
            out.write_all(&head)?;
            for s in &slots {
                out.write_all(&s.to_le_bytes())?;
            }
        }
        out.flush()?;
        self.spills.push(path);
        self.arena = Vec::new();
        self.entries = Vec::new();
        self.pool = Vec::new();
        self.table = Vec::new();
        self.bytes = 0;
        Ok(())
    }

    /// Add the words of `other`, a table of other documents.
    pub(crate) fn join(&mut self, mut other: Self) -> Result<()> {
        // Both go to scratch files, which the groups merge.
        self.spill()?;
        other.spill()?;
        self.spills.append(&mut other.spills);
        self.scratch.files.append(&mut other.scratch.files);
        if self.lengths.len() < other.lengths.len() {
            self.lengths.resize(other.lengths.len(), (0, 0));
        }
        for (all, one) in self.lengths.iter_mut().zip(&other.lengths) {
            all.0 = all.0.saturating_add(one.0);
            all.1 = all.1.saturating_add(one.1);
        }
        Ok(())
    }

    /// Sorted groups with slots replaced by `ids[slot]`.
    pub(crate) fn into_groups(mut self, ids: &[u32]) -> Result<MappedGroups<'_>> {
        let source = if self.spills.is_empty() {
            let order = self.sorted();
            TableSource::Memory {
                order,
                at: 0,
                arena: std::mem::take(&mut self.arena),
                entries: std::mem::take(&mut self.entries),
                pool: std::mem::take(&mut self.pool),
            }
        } else {
            self.spill()?;
            let mut readers = Vec::with_capacity(self.spills.len());
            for path in &self.spills {
                let mut r = SpillWords {
                    input: BufReader::with_capacity(MERGE_READ_BUFFER, File::open(path)?),
                    word: Vec::new(),
                    slots: Vec::new(),
                    live: true,
                };
                r.advance()?;
                readers.push(r);
            }
            TableSource::Files { readers }
        };
        Ok(MappedGroups {
            source,
            ids,
            word: Vec::new(),
            slots: Vec::new(),
            counts: Vec::new(),
            lengths: std::mem::take(&mut self.lengths),
            _scratch: self.scratch,
        })
    }
}

/// One spilled table: (word, builder slots) in word order.
struct SpillWords {
    input: BufReader<File>,
    word: Vec<u8>,
    slots: Vec<u32>,
    live: bool,
}
impl SpillWords {
    fn varint(&mut self) -> Result<Option<u64>> {
        let mut value = 0u64;
        let mut byte = [0u8; 1];
        for shift in (0..64).step_by(7) {
            if self.input.read(&mut byte)? == 0 {
                if shift == 0 {
                    return Ok(None);
                }
                return Err(Error::Corrupt("commit word spill varint".into()));
            }
            value |= u64::from(byte[0] & 0x7f) << shift;
            if byte[0] & 0x80 == 0 {
                return Ok(Some(value));
            }
        }
        Err(Error::Corrupt("commit word spill varint".into()))
    }
    fn advance(&mut self) -> Result<()> {
        let Some(len) = self.varint()? else {
            self.live = false;
            return Ok(());
        };
        self.word.resize(len as usize, 0);
        self.input.read_exact(&mut self.word)?;
        let count = self
            .varint()?
            .ok_or_else(|| Error::Corrupt("commit word spill count".into()))?;
        self.slots.clear();
        let mut b = [0u8; 4];
        for _ in 0..count {
            self.input.read_exact(&mut b)?;
            self.slots.push(u32::from_le_bytes(b));
        }
        Ok(())
    }
}

enum TableSource {
    Memory {
        order: Vec<u32>,
        at: usize,
        arena: Vec<u8>,
        entries: Vec<Entry>,
        pool: Vec<u32>,
    },
    Files {
        readers: Vec<SpillWords>,
    },
}

/// Sorted commit words as a `WordGroups` stream.
pub(crate) struct MappedGroups<'a> {
    source: TableSource,
    ids: &'a [u32],
    word: Vec<u8>,
    slots: Vec<u32>,
    counts: Vec<u8>,
    lengths: Vec<(u32, u32)>,
    /// Keeps the spill files until the stream is dropped.
    _scratch: Scratch,
}

impl MappedGroups<'_> {
    fn map(&mut self, slots: &[u32]) -> Result<()> {
        for &slot in slots {
            self.slots.push(
                *self
                    .ids
                    .get(slot as usize >> 4)
                    .filter(|id| **id != u32::MAX)
                    .ok_or_else(|| Error::Corrupt("commit word slot".into()))?
                    << 4
                    | slot & 15,
            );
        }
        Ok(())
    }
}

impl WordGroups for MappedGroups<'_> {
    fn advance(&mut self) -> Result<bool> {
        self.slots.clear();
        self.word.clear();
        let mut taken: Vec<u32> = Vec::new();
        match &mut self.source {
            TableSource::Memory {
                order,
                at,
                arena,
                entries,
                pool,
            } => {
                let Some(&n) = order.get(*at) else {
                    return Ok(false);
                };
                *at += 1;
                let e = &entries[n as usize];
                self.word
                    .extend_from_slice(&arena[e.at as usize..(e.at + e.len) as usize]);
                entry_slots(pool, e, &mut taken);
            }
            TableSource::Files { readers } => {
                let Some(least) = readers
                    .iter()
                    .filter(|r| r.live)
                    .map(|r| r.word.as_slice())
                    .min()
                    .map(<[u8]>::to_vec)
                else {
                    return Ok(false);
                };
                for r in readers.iter_mut().filter(|r| r.live && r.word == least) {
                    taken.extend_from_slice(&r.slots);
                    r.advance()?;
                }
                self.word = least;
            }
        }
        self.map(&taken)?;
        // Builder slots are in intake order, record IDs in key order. A
        // document split over spill files gives its slot more than once.
        self.slots.sort_unstable();
        split_codes(&mut self.slots, &mut self.counts);
        Ok(true)
    }
    fn word(&self) -> &[u8] {
        &self.word
    }
    fn slots(&self) -> &[u32] {
        &self.slots
    }
    fn counts(&self) -> &[u8] {
        &self.counts
    }
    fn lengths(&mut self, slots: usize) -> Result<Vec<u16>> {
        let mut out = vec![0; slots];
        for (at, &n) in self.lengths.iter().enumerate() {
            if let Some(&id) = self.ids.get(at).filter(|id| **id != u32::MAX) {
                *(out.get_mut(id as usize))
                    .ok_or_else(|| Error::Corrupt("commit word slot".into()))? =
                    counts::document_code(n.0, n.1);
            }
        }
        Ok(out)
    }
}

/// Merge of several runs' dictionaries: words in order, each input's slots
/// mapped through its merge map (`u32::MAX`: not in the output). Every input
/// reuses its own buffers; nothing is allocated per word.
pub(crate) struct MergedWords<'a> {
    inputs: Vec<MergeInput<'a>>,
    word: Vec<u8>,
    slots: Vec<u32>,
    counts: Vec<u8>,
}

struct MergeInput<'a> {
    records: super::words::Records<'a>,
    map: &'a [u32],
    word: Vec<u8>,
    /// Mapped slots of `word`, ascending (merge maps keep key order).
    slots: Vec<u32>,
    live: bool,
}

impl MergeInput<'_> {
    fn read(&mut self) -> Result<()> {
        let Some((word, slots, counts)) = self.records.next_counted()? else {
            self.live = false;
            return Ok(());
        };
        if !self.word.is_empty() && word <= self.word.as_slice() {
            return Err(Error::Corrupt("merge word order".into()));
        }
        self.word.clear();
        self.word.extend_from_slice(word);
        self.slots.clear();
        for (&slot, &code) in slots.iter().zip(counts) {
            let id = *self
                .map
                .get(slot as usize)
                .ok_or_else(|| Error::Corrupt("merge word slot".into()))?;
            if id != u32::MAX {
                self.slots.push(id << 4 | u32::from(code));
            }
        }
        Ok(())
    }
}

impl<'a> MergedWords<'a> {
    pub(crate) fn new(inputs: Vec<(super::words::Records<'a>, &'a [u32])>) -> Result<Self> {
        let mut merged = Self {
            inputs: inputs
                .into_iter()
                .map(|(records, map)| MergeInput {
                    records,
                    map,
                    word: Vec::new(),
                    slots: Vec::new(),
                    live: true,
                })
                .collect(),
            word: Vec::new(),
            slots: Vec::new(),
            counts: Vec::new(),
        };
        for input in &mut merged.inputs {
            input.read()?;
        }
        Ok(merged)
    }
}

impl WordGroups for MergedWords<'_> {
    fn advance(&mut self) -> Result<bool> {
        loop {
            // The least word among the live inputs (few inputs: a scan).
            let mut least: Option<usize> = None;
            for (n, input) in self.inputs.iter().enumerate() {
                if input.live
                    && least.is_none_or(|l| input.word.as_slice() < self.inputs[l].word.as_slice())
                {
                    least = Some(n);
                }
            }
            let Some(least) = least else {
                return Ok(false);
            };
            self.word.clear();
            self.word.extend_from_slice(&self.inputs[least].word);
            self.slots.clear();
            let mut contributors = 0;
            for n in 0..self.inputs.len() {
                let input = &mut self.inputs[n];
                if input.live && input.word == self.word {
                    if contributors == 0 {
                        // `read` starts its list afresh.
                        std::mem::swap(&mut self.slots, &mut input.slots);
                    } else {
                        self.slots.extend_from_slice(&input.slots);
                    }
                    contributors += 1;
                    input.read()?;
                }
            }
            // A word only in deleted or replaced documents leaves the output.
            if self.slots.is_empty() {
                continue;
            }
            // One input's mapped slots are already ascending.
            if contributors > 1 {
                self.slots.sort_unstable();
                if self.slots.windows(2).any(|w| w[0] >> 4 == w[1] >> 4) {
                    return Err(Error::Corrupt("merge word duplicate slot".into()));
                }
            }
            split_codes(&mut self.slots, &mut self.counts);
            return Ok(true);
        }
    }
    fn word(&self) -> &[u8] {
        &self.word
    }
    fn slots(&self) -> &[u32] {
        &self.slots
    }
    fn counts(&self) -> &[u8] {
        &self.counts
    }
    fn lengths(&mut self, slots: usize) -> Result<Vec<u16>> {
        let mut out = vec![0; slots];
        for input in &self.inputs {
            for (&id, code) in input.map.iter().zip(input.records.lengths()?) {
                if id != u32::MAX {
                    *(out.get_mut(id as usize))
                        .ok_or_else(|| Error::Corrupt("merge word slot".into()))? = code;
                }
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod buffer_tests {
    use super::*;

    fn scratch_in(name: &str) -> (PathBuf, Scratch) {
        let dir =
            std::env::temp_dir().join(format!("siftwake-buffer-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let base = dir.join("sort");
        (
            dir,
            Scratch {
                base,
                next: 0,
                files: Vec::new(),
            },
        )
    }

    #[test]
    fn sorter_capacity_stays_within_its_budget() {
        let (dir, mut scratch) = scratch_in("sorter");
        let budget = 64 * 1024;
        let mut sorter = Sorter::new(budget);
        let mut expected = Vec::new();
        for n in 0..50_000u32 {
            let key = format!("k{}", (n * 7919) % 9973).into_bytes();
            sorter.push(&mut scratch, &key, n).unwrap();
            expected.push((key, n));
            let held = sorter.arena.capacity()
                + sorter.items.capacity() * std::mem::size_of::<(u64, u32, u32, u32)>();
            assert!(
                held <= budget,
                "{held} bytes held for a {budget} byte budget"
            );
        }
        assert!(sorter.spills.len() > 1);
        expected.sort();
        let files = || std::fs::read_dir(&dir).unwrap().count();
        // The first spills stay in memory, the others are files.
        assert!(files() > 0 && files() < sorter.spills.len());
        let mut merged = sorter.finish(&mut scratch).unwrap();
        let mut got = Vec::new();
        while let Some((k, v)) = merged.next().unwrap() {
            got.push((k.to_vec(), v));
        }
        assert_eq!(got, expected);
        drop(merged);
        assert_eq!(files(), 0);
        drop(scratch);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_damaged_sort_spill_is_an_error() {
        let (dir, mut scratch) = scratch_in("damaged");
        for (damage, memory) in [(0, false), (1, false), (2, false), (1, true), (2, true)] {
            let mut sorter = Sorter::new(1024);
            if !memory {
                sorter.memory = 0;
            }
            for n in 0..200u32 {
                sorter
                    .push(&mut scratch, format!("k{}", n % 9).as_bytes(), n)
                    .unwrap();
            }
            let change = |bytes: &mut Vec<u8>| match damage {
                0 => bytes.clear(),
                1 => bytes.truncate(bytes.len() - 1),
                _ => *bytes.last_mut().unwrap() ^= 1,
            };
            let first = &mut sorter.spills[0];
            if memory {
                change(first.memory().unwrap());
            } else {
                let mut bytes = std::fs::read(first.path()).unwrap();
                change(&mut bytes);
                std::fs::write(first.path(), bytes).unwrap();
            }
            let result = sorter.finish(&mut scratch).and_then(|mut merged| {
                while merged.next()?.is_some() {}
                Ok(())
            });
            assert!(matches!(result, Err(Error::Corrupt(_))), "damage {damage}");
        }
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
        drop(scratch);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn long_gram_lists_are_written_in_pieces_as_one_list() {
        let (dir, mut scratch) = scratch_in("sections");
        let list: Vec<u32> = (0..20_000).map(|n| n * 3 + 1).collect();
        let mut out = GramSections::new(Vec::new(), &mut scratch);
        let mut stats = WordBuildStats::default();
        out.add(b"abc", &list, &mut stats).unwrap();
        out.add(b"abd", &[5], &mut stats).unwrap();
        // A list is written as it comes, never held whole.
        assert!(out.buffer.capacity() < 2 * LIST_PIECE);
        let (bytes, mut directory, _, postings_len) = out.finish().unwrap();
        let mut want = Vec::new();
        let mut previous = None;
        for &v in &list {
            put_varint(
                &mut want,
                previous.map_or(u64::from(v), |p: u32| u64::from(v - p)),
            );
            previous = Some(v);
        }
        let first = want.len() as u64;
        put_varint(&mut want, 5);
        assert_eq!(postings_len, want.len() as u64);
        assert_eq!(bytes, want);
        let mut entries = Vec::new();
        let mut reader = directory.reader(100).unwrap();
        reader
            .chunks(|chunk| {
                entries.extend_from_slice(chunk);
                Ok(())
            })
            .unwrap();
        drop(reader);
        let entry = |n: usize, at: usize| {
            u32::from_le_bytes(
                entries[n * GRAM_ENTRY as usize + at..][..4]
                    .try_into()
                    .unwrap(),
            )
        };
        assert_eq!(entry(0, 24) as u64, first);
        assert_eq!(entry(0, 28), list.len() as u32);
        assert_eq!(entry(1, 28), 1);
        assert_eq!(stats.gram_postings, list.len() as u64 + 1);
        assert!(out_of_order_is_refused(&mut scratch));
        drop(directory);
        drop(scratch);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Words share their beginnings in whole and in half characters, repeat
    /// their own grams, and may be shorter than one.
    #[test]
    fn grams_taken_from_the_word_before_are_those_of_a_lookup() {
        let mut seed = 20_261_226_u64;
        let mut next = |n: usize| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            (seed >> 33) as usize % n
        };
        let letters = ['a', 'b', 'ç', 'ğ', 'ı', '漢', '漣', '𐍈', '𐍉'];
        let words: std::collections::BTreeSet<String> = (0..3000)
            .map(|_| {
                (0..=next(9))
                    .map(|_| letters[next(letters.len())])
                    .collect()
            })
            .collect();
        // From 40 on, as after a spill.
        let mut grams = MemoryGrams::default();
        grams.word("abcabc", 0).unwrap();
        grams.clear(40);
        let mut want = std::collections::BTreeMap::<Vec<u8>, Vec<u32>>::new();
        for (id, word) in (40..).zip(&words) {
            grams.word(word, id).unwrap();
            for_each_gram(word, &mut Vec::new(), &mut Vec::new(), |gram| {
                want.entry(gram.to_vec()).or_default().push(id);
                Ok(())
            })
            .unwrap();
        }
        let longest = want.values().map(Vec::len).max().unwrap() as u32;
        assert!(longest > 20);
        // Every list alone, some lists longer than a reading, all at once.
        for most in [1, longest / 2, longest * 3, u32::MAX] {
            let mut got = Vec::new();
            grams
                .lists(most, |gram, ids| {
                    got.push((gram.to_vec(), ids.to_vec()));
                    Ok(())
                })
                .unwrap();
            assert!(got.iter().map(|(g, l)| (g, l)).eq(&want), "{most}");
        }
    }

    fn out_of_order_is_refused(scratch: &mut Scratch) -> bool {
        let mut out = GramSections::new(Vec::new(), scratch);
        out.add(b"abc", &[4, 4], &mut WordBuildStats::default())
            .is_err()
    }
}
