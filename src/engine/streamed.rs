//! Streamed transactions. Existing codecs are retained.
use super::*;
use std::io::{Read, Seek, SeekFrom, Write};

/// One encoded entry: a document up to `MAX_DOCUMENT_BYTES` and its header.
const INPUT_ENTRY_LIMIT: usize = crate::MAX_DOCUMENT_BYTES + 64;
/// Key string bytes of one commit.
const KEY_ALLOWANCE: usize = 1024 * 1024;
/// Entries above this are large documents, indexed as they are staged.
const LARGE_ENTRY: usize = 256 * 1024;
/// Estimated index-builder bytes of one commit. The 64 MiB frame holds at
/// most two 32 MiB documents (2 x 6.7 MiB measured).
const INDEX_CEILING: usize = 24 * 1024 * 1024;
/// The estimate walks the whole index, so it is taken once per this many
/// staged documents or `LARGE_ENTRY` bytes, not for each document.
const ESTIMATE_ROWS: usize = 64;
const HEADER: usize = 24;
/// Staged entry bytes collected before one write to the stage file; the
/// buffer never grows past it. Larger entries are written on their own.
const STAGE_WRITE: usize = 128 * 1024;
/// Largest commit the WAL layer takes as a WAL frame.
const WAL_LAYER_BYTES: usize = 8 * 1024 * 1024;
static TEMP: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// One mutation for the stage: a borrowed put or a delete.
#[derive(Clone, Copy)]
enum Item<'a> {
    Put(crate::DocView<'a>),
    Delete(&'a Key),
}

struct Stage {
    path: PathBuf,
    file: Option<File>,
    /// Per key: entry offset, length, entry CRC, deleted, payload CRC, and
    /// the put's mtime (`i64::MIN` when missing or deleted) for the run's
    /// order columns.
    rows: BTreeMap<Key, (u64, usize, u32, bool, u32, i64)>,
    key_bytes: usize,
    length: usize,
    index: Index,
    /// `rows` and `length` at the last index estimate.
    estimated: (usize, usize),
    filters: BTreeMap<Key, Arc<super::light::LightFilter>>,
    build_filters: bool,
    /// Large documents indexed as they were staged, inside the small-commit
    /// allowance: replays skip them, so they are never read back whole.
    indexed: std::collections::BTreeSet<Key>,
    /// The commit's sequence, set by `finish`: every staged put's version.
    sequence: u64,
    /// The last entries, not written to the file yet: they end at
    /// `HEADER + length`. Written before the file is read.
    pending: Vec<u8>,
}
impl Stage {
    fn new(dir: &Path) -> Result<Self> {
        let path = dir.join(format!(
            "input-{}-{}.tmp",
            std::process::id(),
            TEMP.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&path)?;
        // Dropping the stage removes the file, also when this write fails.
        let mut stage = Self {
            path,
            file: Some(file),
            rows: BTreeMap::new(),
            key_bytes: 0,
            length: 5,
            index: Index::default(),
            estimated: (0, 0),
            filters: BTreeMap::new(),
            build_filters: false,
            indexed: Default::default(),
            sequence: 0,
            pending: Vec::new(),
        };
        (stage.file.as_mut().unwrap()).write_all(&[0; HEADER + 5])?;
        Ok(stage)
    }
    fn write_pending(&mut self) -> Result<()> {
        if self.pending.is_empty() {
            return Ok(());
        }
        let start = (HEADER + self.length - self.pending.len()) as u64;
        // Windows seek_read on a cloned staging handle may move its shared
        // cursor. Earlier-entry indexing must never change the append offset.
        let file = self.file.as_mut().unwrap();
        file.seek(SeekFrom::Start(start))?;
        file.write_all(&self.pending)?;
        self.pending.clear();
        Ok(())
    }
    #[cfg(test)]
    fn push_change(&mut self, change: &Change) -> Result<()> {
        match change {
            Change::Put { stored } => self.push(Item::Put(stored.document.view()), stored.version),
            Change::Delete { key } => self.push(Item::Delete(key), 0),
        }
    }
    /// Stage one mutation. A put larger than `COMPRESS_MAX` (always OFF1) is
    /// written from the caller's title and text, never encoded whole; a large
    /// one is indexed here, so no replay reads it back.
    fn push(&mut self, item: Item<'_>, version: u64) -> Result<()> {
        let (key, mtime) = match item {
            Item::Put(d) => (d.key, crate::segment::order::document_mtime(d.fields)),
            Item::Delete(key) => (key, i64::MIN),
        };
        if self.rows.contains_key(key) {
            return Err(Error::Invalid("duplicate batch key".into()));
        }
        let delete = || Change::Delete { key: key.clone() };
        let length = match item {
            Item::Put(d) => crate::binary_batch::put_entry_len(d)?,
            Item::Delete(_) => crate::binary_batch::entry_len(&delete())?,
        };
        if length > INPUT_ENTRY_LIMIT {
            return Err(crate::document_too_large(key, length - 5));
        }
        if self.length + length > format::MAX_FRAME {
            return Err(Error::Invalid(format!(
                "commit is over {} MiB encoded at {}/{}/{}; the limit per commit is {} MiB",
                (self.length + length) / (1024 * 1024),
                key.scope,
                key.collection,
                key.id,
                format::MAX_FRAME / (1024 * 1024)
            )));
        }
        // Key string bytes of one commit. The per-row map cost is bounded by
        // the 10,000-mutation limit, not by this allowance. Admission, not an
        // allocator/RSS measurement; caller-created input is outside it.
        let cost = key.scope.len() + key.collection.len() + key.id.len();
        if self.key_bytes + cost > KEY_ALLOWANCE {
            return Err(Error::Invalid("streamed transaction key allowance".into()));
        }
        let deferred = if self.build_filters { 128 } else { 32 };
        // Not for a commit too large for the WAL layer.
        if self.build_filters
            && self.rows.len() < deferred
            && self.length + length <= WAL_LAYER_BYTES
            && let Item::Put(d) = item
        {
            self.filters
                .insert(key.clone(), super::light::LightFilter::of(d.title, d.text));
        }
        // Small transactions need no inverted index until explicit flush.
        // When the small allowance is exceeded, build its earlier entries once.
        if self.rows.len() == deferred {
            self.write_pending()?;
            let mut index = std::mem::take(&mut self.index);
            for previous in self.changes()? {
                if let Change::Put { stored } = previous? {
                    index.add_builder(&stored)?;
                }
            }
            self.index = index;
        }
        // A large document can not be a WAL-layer frame: index it now.
        let eager = length > LARGE_ENTRY && (!self.build_filters || length > WAL_LAYER_BYTES);
        if let Item::Put(d) = item
            && (self.rows.len() >= deferred || eager)
        {
            if self.rows.len() < deferred {
                self.indexed.insert(key.clone());
            }
            self.index.add_view(d)?;
        }
        let index = if self.rows.len() >= self.estimated.0 + ESTIMATE_ROWS
            || self.length + length > self.estimated.1 + LARGE_ENTRY
        {
            self.estimated = (self.rows.len(), self.length + length);
            self.index.builder_memory_bytes()
        } else {
            0
        };
        if index > INDEX_CEILING {
            return Err(Error::Invalid(format!(
                "commit index estimate is {:.1} MiB at {}/{}/{}; the limit per commit is {} MiB",
                index as f64 / (1024.0 * 1024.0),
                key.scope,
                key.collection,
                key.id,
                INDEX_CEILING / (1024 * 1024)
            )));
        }
        let start = (HEADER + self.length) as u64;
        if let Item::Put(d) = item
            && length - 5 >= crate::payload::COMPRESS_MAX
        {
            // OFF1, never compressed: head, title, text, tail.
            self.write_pending()?;
            let (head, tail) = crate::payload::off1_parts(version, d)?;
            if head.len() + d.title.len() + d.text.len() + tail.len() != length - 5 {
                return Err(Error::Invalid("staged payload length".into()));
            }
            let mut entry = [0u8; 5];
            entry[1..].copy_from_slice(&((length - 5) as u32).to_le_bytes());
            let file = self.file.as_mut().unwrap();
            file.seek(SeekFrom::Start(start))?;
            file.write_all(&entry)?;
            let mut whole = format::crc_extend(!0, &entry);
            let mut payload = !0;
            for part in [&head[..], d.title.as_bytes(), d.text.as_bytes(), &tail[..]] {
                file.write_all(part)?;
                whole = format::crc_extend(whole, part);
                payload = format::crc_extend(payload, part);
            }
            self.rows
                .insert(key.clone(), (start, length, !whole, false, !payload, mtime));
            self.length += length;
            self.key_bytes += cost;
            return Ok(());
        }
        let bytes = match item {
            Item::Put(d) => crate::binary_batch::put_entry(version, d)?,
            Item::Delete(_) => crate::binary_batch::entry(&delete())?,
        };
        if self.pending.len() + bytes.len() > STAGE_WRITE {
            self.write_pending()?;
        }
        if bytes.len() >= STAGE_WRITE {
            let file = self.file.as_mut().unwrap();
            file.seek(SeekFrom::Start(start))?;
            file.write_all(&bytes)?;
        } else {
            if self.pending.capacity() == 0 {
                self.pending.reserve_exact(STAGE_WRITE);
            }
            self.pending.extend_from_slice(&bytes);
        }
        self.rows.insert(
            key.clone(),
            (
                start,
                bytes.len(),
                format::crc(&bytes),
                matches!(item, Item::Delete(_)),
                format::crc(&bytes[5..]),
                mtime,
            ),
        );
        self.length += bytes.len();
        self.key_bytes += cost;
        Ok(())
    }
    fn finish(&mut self, sequence: u64) -> Result<()> {
        self.sequence = sequence;
        self.write_pending()?;
        let file = self.file.as_mut().unwrap();
        file.seek(SeekFrom::Start(HEADER as u64))?;
        file.write_all(&[0])?;
        file.write_all(&(self.rows.len() as u32).to_le_bytes())?;
        file.seek(SeekFrom::Start(HEADER as u64))?;
        let mut block = [0; 64 * 1024];
        let mut remaining = self.length;
        let mut state = !0;
        while remaining != 0 {
            let n = remaining.min(block.len());
            file.read_exact(&mut block[..n])?;
            state = format::crc_extend(state, &block[..n]);
            remaining -= n;
        }
        file.write_all(b"FDBDONE1")?;
        let mut header = [0; HEADER];
        header[..4].copy_from_slice(b"TXN2");
        header[4..8].copy_from_slice(&(self.length as u32).to_le_bytes());
        header[8..16].copy_from_slice(&sequence.to_le_bytes());
        header[16..20].copy_from_slice(&(!state).to_le_bytes());
        let checksum = format::crc(&header[..20]);
        header[20..].copy_from_slice(&checksum.to_le_bytes());
        file.seek(SeekFrom::Start(0))?;
        file.write_all(&header)?;
        Ok(())
    }
    /// Appends the frame; it is not a commit before `wal` is synced.
    fn append(&mut self, wal: &mut File) -> Result<()> {
        let file = self.file.as_mut().unwrap();
        file.seek(SeekFrom::Start(0))?;
        wal.seek(SeekFrom::End(0))?;
        let mut bytes = [0; 64 * 1024];
        let mut remaining = HEADER + self.length + 8;
        while remaining != 0 {
            let n = remaining.min(bytes.len());
            file.read_exact(&mut bytes[..n])?;
            wal.write_all(&bytes[..n])?;
            remaining -= n;
        }
        Ok(())
    }
    /// The staged entries not indexed yet, decoded, in key order.
    fn changes(&self) -> Result<impl Iterator<Item = Result<Change>> + '_> {
        debug_assert!(self.pending.is_empty(), "staged entries written");
        let file = self.file.as_ref().unwrap().try_clone()?;
        Ok(self
            .rows
            .iter()
            .filter(|(key, _)| !self.indexed.contains(*key))
            .map(move |(key, &(offset, len, checksum, ..))| {
                let mut bytes = vec![0; len];
                crate::segment::read_at(&file, offset, &mut bytes)?;
                if format::crc(&bytes) != checksum
                    || len < 5
                    || u32::from_le_bytes(bytes[1..5].try_into().unwrap()) as usize != len - 5
                {
                    return Err(Error::Corrupt("staged entry bounds".into()));
                }
                let change = crate::binary_batch::decode_entry(bytes[0], &bytes[5..])?;
                let actual = match &change {
                    Change::Put { stored } => &stored.document.key,
                    Change::Delete { key } => key,
                };
                if actual != key {
                    return Err(Error::Corrupt("staged entry identity".into()));
                }
                Ok(change)
            }))
    }
}
/// A staged entry copied into the run source as stored: the payload bytes
/// (OFF1 or OFZ1) are not decoded or compressed again.
struct Staged {
    key: Key,
    version: u64,
    entry: format::Copied,
    /// A put larger than `COMPRESS_MAX`: copied from the stage file in
    /// pieces (payload offset, length, CRC), never held whole.
    pieces: Option<(Arc<File>, u64, usize, u32)>,
}
impl format::SourceEntry for Staged {
    fn entry_len(&self) -> Result<usize> {
        match &self.pieces {
            Some((_, _, len, _)) => Ok(5 + len),
            None => self.entry.entry_len(),
        }
    }
    fn parts<'a>(&'a self, scratch: &'a mut Vec<u8>) -> Result<(u8, &'a [u8])> {
        self.entry.parts(scratch)
    }
    fn piece_len(&self) -> Option<usize> {
        self.pieces.as_ref().map(|(_, _, len, _)| *len)
    }
    /// The payload in pieces with its CRC, UTF-8 and structure checked as
    /// it passes; its key and version are checked against the stage row.
    fn copy_pieces(&self, out: &mut dyn FnMut(&[u8]) -> Result<()>) -> Result<()> {
        let Some((file, offset, len, checksum)) = &self.pieces else {
            return Err(Error::Invalid("entry has no pieces".into()));
        };
        let mut at = *offset;
        let mut state = !0;
        let (head, _) = crate::payload::read_without_text(*len, &mut state, |piece| {
            crate::segment::read_at(file, at, piece)?;
            at += piece.len() as u64;
            out(piece)
        })?;
        if !state != *checksum {
            return Err(Error::Corrupt("staged entry checksum".into()));
        }
        let view = crate::payload::checked(&head)?;
        let key = &self.key;
        if view.key_parts() != (key.scope.as_str(), key.collection.as_str(), key.id.as_str())
            || view.version() != self.version
        {
            return Err(Error::Corrupt("staged entry identity".into()));
        }
        Ok(())
    }
}
impl super::Recorded for Staged {
    fn written(&self, offset: u64, payload: &[u8]) -> Result<crate::segment::Written> {
        if let Some((_, _, len, checksum)) = &self.pieces {
            return Ok(crate::segment::Written::Put {
                key: self.key.clone(),
                offset,
                len: u32::try_from(*len)
                    .map_err(|_| Error::Invalid("checkpoint entry too large".into()))?,
                checksum: *checksum,
                version: self.version,
            });
        }
        Ok(match self.entry {
            format::Copied::Put(_) => {
                super::recorded_put(self.key.clone(), self.version, offset, payload)?
            }
            format::Copied::Delete(_) => crate::segment::Written::Delete {
                key: self.key.clone(),
            },
            // Staged WAL entries are read whole; pieces are merge copies only.
            format::Copied::Stored(..) => {
                return Err(Error::Invalid("staged entry copied in pieces".into()));
            }
        })
    }
}
impl Stage {
    /// The staged entries in key order with their stored bytes. Each entry's
    /// CRC and bounds are checked; a put is opened (not decoded) to check its
    /// key and read its version.
    fn copied(&self) -> Result<impl Iterator<Item = Result<Staged>> + '_> {
        debug_assert!(self.pending.is_empty(), "staged entries written");
        let file = Arc::new(self.file.as_ref().unwrap().try_clone()?);
        let mut inflated = Vec::new();
        let sequence = self.sequence;
        Ok(self.rows.iter().map(
            move |(key, &(offset, len, checksum, deleted, payload, _))| {
                if !deleted && len - 5 >= crate::payload::COMPRESS_MAX {
                    // Only the entry head is read here; the payload's CRC,
                    // key and version are checked as it is copied.
                    let mut head = [0; 5];
                    crate::segment::read_at(&file, offset, &mut head)?;
                    if head[0] != 0
                        || u32::from_le_bytes(head[1..].try_into().unwrap()) as usize != len - 5
                    {
                        return Err(Error::Corrupt("staged entry bounds".into()));
                    }
                    return Ok(Staged {
                        key: key.clone(),
                        version: sequence,
                        entry: format::Copied::Put(Vec::new()),
                        pieces: Some((file.clone(), offset + 5, len - 5, payload)),
                    });
                }
                let mut bytes = vec![0; len];
                crate::segment::read_at(&file, offset, &mut bytes)?;
                if format::crc(&bytes) != checksum
                    || len < 5
                    || u32::from_le_bytes(bytes[1..5].try_into().unwrap()) as usize != len - 5
                    || bytes[0] != u8::from(deleted)
                {
                    return Err(Error::Corrupt("staged entry bounds".into()));
                }
                let identity = || Error::Corrupt("staged entry identity".into());
                if deleted {
                    let change = crate::binary_batch::decode_entry(1, &bytes[5..])?;
                    if !matches!(&change, Change::Delete { key: actual } if actual == key) {
                        return Err(identity());
                    }
                    return Ok(Staged {
                        key: key.clone(),
                        version: 0,
                        entry: format::Copied::Delete(change),
                        pieces: None,
                    });
                }
                bytes.drain(..5);
                let view = if crate::payload::inflate_into(&bytes, None, &mut inflated)? {
                    crate::payload::checked(&inflated)?
                } else {
                    crate::payload::checked(&bytes)?
                };
                if view.key_parts()
                    != (key.scope.as_str(), key.collection.as_str(), key.id.as_str())
                {
                    return Err(identity());
                }
                let version = view.version();
                Ok(Staged {
                    key: key.clone(),
                    version,
                    entry: format::Copied::Put(bytes),
                    pieces: None,
                })
            },
        ))
    }
}
impl Drop for Stage {
    fn drop(&mut self) {
        // A removed file is not scanned when it is closed (`durable::close`).
        if std::fs::remove_file(&self.path).is_err() {
            self.file.take();
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

impl Database {
    /// Stream one atomic transaction without collecting its documents in a Vec.
    /// Documents up to `MAX_DOCUMENT_BYTES` encoded, <=1 MiB key admission,
    /// <=4 MiB estimated index admission (not an exact heap measurement);
    /// at most 10k mutations and the existing 64 MiB frame limit. The staged
    /// entries are copied as stored into a run; the manifest that publishes
    /// it is the commit boundary. With set_streamed_wal_layer(true), small
    /// <=128-entry/8MiB calls with no owned delta are a synced WAL frame and
    /// retain checked WAL addresses. A background prefix flush starts at256 keys/8MiB;2048 keys,
    ///64MiB WAL and Options watermarks bound backpressure. Larger calls drain
    /// the prefix worker and flush/build a run.
    /// These workspace allowances do not cap caller allocations or process RSS.
    pub(crate) fn commit_streamed<M: crate::ViewMutation>(
        &mut self,
        mutations: impl IntoIterator<Item = Result<M>>,
    ) -> Result<u64> {
        let _writer = crate::access::WriterScope::enter();
        let _profile = super::profile::Scope::enter(&self.write_profile, self.sequence);
        self.healthy()?;
        self.ensure_sources()?;
        self.collect_finished_derived()?;
        {
            let _phase = super::profile::phase(
                self.write_profile.is_some(),
                "stream.prefix_poll",
                self.sequence,
                self.active.id,
            );
            let flushed = self.light_flush_ready(false);
            self.beside_commit(flushed)?;
        }
        {
            let _phase = super::profile::phase(
                self.write_profile.is_some(),
                "stream.merge_poll",
                self.sequence,
                self.active.id,
            );
            let merged = self.poll_normal_compaction();
            self.beside_commit(merged)?;
            self.merge_backlog()?;
        }
        let sequence = self
            .sequence
            .checked_add(1)
            .ok_or_else(|| Error::Invalid("sequence overflow".into()))?;
        // Six MiB intake can coexist with one eight MiB worker. Release it
        // before a fallback joins a worker or reserves the full builder scope.
        let stage_profile = super::profile::phase(
            self.write_profile.is_some(),
            "stream.stage_frame",
            self.sequence,
            self.active.id,
        );
        let intake = crate::write_budget::reserve_working(6 * 1024 * 1024)?;
        let mut stage = Stage::new(&self.dir)?;
        if !self.derived.disabled {
            // The word dictionary is built on its own thread while intake goes on.
            stage.index.words = Some(crate::index::Words::thread(&self.dir)?);
        }
        stage.build_filters = self.streamed_wal_layer;
        let mut count = self.count;
        let mut large = false;
        for mutation in mutations {
            if stage.rows.len() == 10_000 {
                return Err(Error::Invalid(
                    "batch must contain 1..10000 mutations".into(),
                ));
            }
            let mutation = mutation?;
            let view = mutation.view();
            let (key, guard) = match view {
                crate::MutationView::Put(document, guard) => {
                    large |= crate::validate_view(document)? > crate::LEGACY_DOCUMENT_BYTES;
                    (document.key, guard)
                }
                crate::MutationView::Delete(key, guard) => {
                    validate_key(key)?;
                    (key, guard)
                }
            };
            let old = { self.version(key)? };
            if !match guard {
                Guard::Any => true,
                Guard::Missing => old.is_none(),
                Guard::Version { version } => old == Some(*version),
            } {
                return Err(Error::Conflict(key.clone()));
            }
            match view {
                crate::MutationView::Put(..) if old.is_none() => count += 1,
                crate::MutationView::Delete(..) if old.is_some() => count -= 1,
                _ => {}
            }
            stage.push(
                match view {
                    crate::MutationView::Put(document, _) => Item::Put(document),
                    crate::MutationView::Delete(key, _) => Item::Delete(key),
                },
                sequence,
            )?;
        }
        if stage.rows.is_empty() {
            return Err(Error::Invalid(
                "batch must contain 1..10000 mutations".into(),
            ));
        }
        if large {
            self.mark_large_documents()?;
        }
        stage.finish(sequence)?;
        drop(stage_profile);
        {
            let _phase = super::profile::phase(
                self.write_profile.is_some(),
                "stream.revision_schedule",
                self.sequence,
                self.active.id,
            );
            let revised = self.finish_background_revision(false);
            self.beside_commit(revised)?;
            if self.runs.len() > 1 {
                let scheduled = self.schedule_background_revision();
                self.beside_commit(scheduled)?;
            }
        }
        if self.streamed_wal_layer
            && stage.rows.len() <= 128
            && stage.length <= WAL_LAYER_BYTES
            && self.shadow.len() + stage.rows.len() <= 2048
            && self.log.metadata()?.len() + stage.length as u64 <= 64 * 1024 * 1024
            && !self.needs_flush()
        {
            // A synced existing-codec WAL frame is the commit boundary. No
            // manifest/index/worker drain is needed to expose this active layer.
            use std::io::Seek;
            let base = self.log.seek(SeekFrom::End(0))?;
            let wal_profile = super::profile::phase(
                self.write_profile.is_some(),
                "stream.wal_authoritative_sync",
                self.sequence,
                self.active.id,
            );
            if let Err(error) = stage.append(&mut self.log) {
                // Not synced and taken back: refused, as by a full disk.
                self.poisoned = self.log.set_len(base).is_err();
                return Err(error);
            }
            if let Err(error) = crate::durable::sync(&self.log) {
                // There or not: only the next open tells.
                self.poisoned = true;
                return Err(error);
            }
            drop(wal_profile);
            let mut follow = Ok(false);
            if let Some(pending) = &mut self.light_flush {
                let _phase = super::profile::phase(
                    self.write_profile.is_some(),
                    "stream.wal_tail_sync",
                    self.sequence,
                    self.active.id,
                );
                let keys: Vec<_> = stage.rows.keys().cloned().collect();
                let copied = pending.append(
                    |log| {
                        stage.append(log)?;
                        crate::durable::sync(log)
                    },
                    keys.into_iter(),
                );
                if let Err(error) = copied {
                    // The commit is in the WAL already; only the flush, whose
                    // replacement WAL lacks it now, is given up.
                    let pending = self.light_flush.take().unwrap();
                    self.abandon_light_flush(pending);
                    follow = Err(error);
                }
            }
            #[cfg(test)]
            if let Some(marker) = std::env::var_os("FDB_LIGHT_AFTER_SYNC") {
                std::fs::write(marker, b"synced-before-apply")?;
                loop {
                    std::thread::park();
                }
            }
            for (key, (offset, len, _, deleted, checksum, _)) in &stage.rows {
                remember_delta_key(&mut self.shadow, key);
                if let Some(old) = self.light.remove(key) {
                    self.delta_bytes -= old.location.len as usize;
                }
                if !deleted {
                    let location = crate::wal_delta::Location {
                        offset: base + offset + 5,
                        len: (len - 5) as u32,
                        checksum: *checksum,
                    };
                    self.delta_bytes += location.len as usize;
                    self.light.insert(
                        Arc::new(key.clone()),
                        super::light::LightRow {
                            wal: crate::wal_delta::Row {
                                location,
                                version: sequence,
                            },
                            filter: stage.filters.get(key).expect("small staged proof").clone(),
                        },
                    );
                }
            }
            self.sequence = sequence;
            self.count = count;
            drop(stage);
            drop(intake);
            {
                let _phase = super::profile::phase(
                    self.write_profile.is_some(),
                    "stream.publish_active_snapshot",
                    self.sequence,
                    self.active.id,
                );
                self.refresh_snapshots()?;
            }
            let _phase = super::profile::phase(
                self.write_profile.is_some(),
                "stream.prefix_start",
                self.sequence,
                self.active.id,
            );
            if self.shadow.len() >= 256 || self.log.metadata()?.len() >= 8 * 1024 * 1024 {
                follow = follow.and_then(|_| self.start_light_flush());
            }
            if let Err(error) = self.beside_commit(follow) {
                self.poisoned = true;
                return Err(error);
            }
            return Ok(sequence);
        }
        drop(intake);
        {
            let _phase = super::profile::phase(
                self.write_profile.is_some(),
                "stream.worker_drain",
                self.sequence,
                self.active.id,
            );
            let preempted = self.preempt_revision_work().map(|()| true);
            self.beside_commit(preempted)?;
            self.drain_for_large_commit()?;
        }
        {
            let _phase = super::profile::phase(
                self.write_profile.is_some(),
                "stream.delta_flush",
                self.sequence,
                self.active.id,
            );
            // The commit reclaims once after its own publication.
            self.flush_with(false)?;
        }
        {
            let _phase = super::profile::phase(
                self.write_profile.is_some(),
                "stream.post_flush_drain",
                self.sequence,
                self.active.id,
            );
            self.drain_for_large_commit()?;
        }
        let intake = {
            let _phase = super::profile::phase(
                self.write_profile.is_some(),
                "stream.intake_reserve",
                self.sequence,
                self.active.id,
            );
            crate::write_budget::WorkingScope::streamed()?
        };
        // Large/fallback transactions still reuse the staged inverted index.
        if stage.rows.len() <= if stage.build_filters { 128 } else { 32 } {
            let mut index = std::mem::take(&mut stage.index);
            for change in stage.changes()? {
                if let Change::Put { stored } = change? {
                    index.add_builder(&stored)?;
                }
            }
            stage.index = index;
        }
        // Intake is complete; only key/location and index-only metadata remain.
        // The same working scope includes the following source/builder phase.
        // Existing normal commits may have populated a delta. Publish that delta
        // first; the validated streamed transaction still has the next sequence.
        {
            let _phase = super::profile::phase(
                self.write_profile.is_some(),
                "stream.pre_publish_flush",
                self.sequence,
                self.active.id,
            );
            // The commit reclaims once after its own publication.
            self.flush_with(false)?;
            self.drain_for_large_commit()?;
        }
        // Join the word thread before the WAL frame: a dictionary error fails
        // the commit before anything is durable.
        let step = super::profile::step("stream.words_finish");
        let words = stage
            .index
            .words
            .take()
            .map(crate::index::Words::finish)
            .transpose()?;
        drop(step);
        // No WAL frame: the run source and index are synced before the
        // manifest that publishes them, and that publication is the commit
        // boundary. An unpublished run is collected at the next open.
        let first = self.next_id;
        let together = crate::durable::Together::begin(&mut self.syncers)?;
        let result = (|| {
            let id = self.allocate()?;
            let run_phase = super::profile::phase(
                self.write_profile.is_some(),
                "stream.run_write",
                self.sequence,
                self.active.id,
            );
            let records = stage
                .rows
                .keys()
                .enumerate()
                .map(|(id, key)| (key.clone(), id as u32))
                .collect();
            // The mtime order columns from the staged values: an mtime-ranked
            // query stops early on the new run instead of opening every hit.
            let order = self.writer_order().then(|| {
                crate::segment::order::OrderIndex::from_slots(
                    stage.rows.values().map(|r| (!r.3).then_some(r.5)),
                )
            });
            let run = super::write_commit_run(
                &self.dir,
                id,
                sequence,
                stage.copied()?,
                &stage.index,
                words,
                &records,
                order,
            )?;
            drop(run_phase);
            let id = self.allocate()?;
            let new_active = super::profile::phase(
                self.write_profile.is_some(),
                "stream.new_active",
                self.sequence,
                self.active.id,
            );
            let (log, active) = self.new_active_wal(id, sequence)?;
            drop(new_active);
            let mut runs = self.descriptors();
            runs.push(run.source.clone());
            self.publish(
                id,
                &Manifest {
                    version: 3,
                    runs,
                    active: active.clone(),
                },
            )?;
            crate::durable::close(std::mem::replace(&mut self.log, log));
            self.active = active;
            self.runs.push(run);
            self.sequence = sequence;
            self.count = count;
            Ok(sequence)
        })();
        let step = super::profile::step("stream.syncs_end");
        drop(together);
        drop(step);
        // Only `publish` can leave the outcome open, and it poisons the
        // handle then. After any other I/O error nothing was published and
        // the handle goes on as before the commit. Bytes that read back
        // different, or anything else unexpected, still close it.
        match &result {
            Ok(_) => {}
            Err(Error::Io(_)) => self.discard_unpublished(first..self.next_id),
            Err(_) => self.poisoned = true,
        }
        let step = super::profile::step("stream.stage_drop");
        drop(stage);
        drop(intake);
        drop(step);
        if result.is_ok() {
            {
                let _phase = super::profile::phase(
                    self.write_profile.is_some(),
                    "stream.publish_snapshot",
                    self.sequence,
                    self.active.id,
                );
                self.refresh_snapshots()?;
            }
            let _phase = super::profile::phase(
                self.write_profile.is_some(),
                "stream.reclaim",
                self.sequence,
                self.active.id,
            );
            self.try_reclaim();
        }
        if result.is_ok() && self.runs.len() >= 4 {
            let _phase = super::profile::phase(
                self.write_profile.is_some(),
                "stream.compaction_start",
                self.sequence,
                self.active.id,
            );
            let started = self.start_compaction_mode(true);
            self.beside_commit(started)?;
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::format::Batch;

    #[test]
    fn staged_copy_keeps_the_stored_bytes_and_checks_each_entry() {
        let path = std::env::temp_dir().join(format!(
            "fdb-stage-{}-{}",
            std::process::id(),
            TEMP.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        std::fs::create_dir(&path).unwrap();
        let stored = |id: &str, text: String| StoredDocument {
            version: 7,
            document: crate::Document {
                key: Key::new("shared", "texts", id),
                title: "Başlık".into(),
                text,
                fields: Default::default(),
                links: Vec::new(),
            },
        };
        let long = "İstanbul kitaplarımızdan ŞİRKET ".repeat(40);
        let changes = [
            Change::Put {
                stored: stored("c", long),
            },
            Change::Delete {
                key: Key::new("shared", "texts", "b"),
            },
            Change::Put {
                stored: stored("a", "kısa".into()),
            },
        ];
        let mut stage = Stage::new(&path).unwrap();
        for change in &changes {
            stage.push_change(change).unwrap();
        }
        stage.finish(7).unwrap();
        let copied: Vec<Staged> = stage.copied().unwrap().map(Result::unwrap).collect();
        assert_eq!(
            copied.iter().map(|s| s.key.id.as_str()).collect::<Vec<_>>(),
            ["a", "b", "c"]
        );
        let mut scratch = Vec::new();
        for (entry, change) in copied.iter().zip([&changes[2], &changes[1], &changes[0]]) {
            // A run source gets the staged bytes, not a second encoding.
            let (tag, payload) = format::SourceEntry::parts(entry, &mut scratch).unwrap();
            let staged = crate::binary_batch::entry(change).unwrap();
            assert_eq!(tag, staged[0]);
            assert_eq!(payload, &staged[5..]);
            if let Change::Put { stored } = change {
                assert_eq!(entry.version, 7);
                assert_eq!(crate::payload::decode(payload).unwrap(), *stored);
            }
        }
        let (_, long) = format::SourceEntry::parts(&copied[2], &mut scratch).unwrap();
        assert!(crate::payload::is_compressed(long));
        // A row that points at another key's bytes is an identity error.
        let a = Key::new("shared", "texts", "a");
        let c = Key::new("shared", "texts", "c");
        let row = stage.rows[&c];
        stage.rows.insert(a, row);
        assert!(matches!(
            stage.copied().unwrap().next().unwrap(),
            Err(Error::Corrupt(m)) if m.contains("identity")
        ));
        drop(stage);
        std::fs::remove_dir(path).unwrap();
    }
    /// Entries are collected and written in batches: the file is the
    /// entries back to back, and the earlier entries indexed when the small
    /// allowance is passed are read from it, large entries in between.
    #[test]
    fn large_staged_entries_are_written_indexed_and_copied_in_pieces() {
        use crate::format::SourceEntry;
        use std::io::{Seek, SeekFrom, Write};
        let path = std::env::temp_dir().join(format!(
            "fdb-stage-{}-{}",
            std::process::id(),
            TEMP.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        std::fs::create_dir(&path).unwrap();
        let stored = |id: &str, title: &str, text: String| StoredDocument {
            version: 9,
            document: crate::Document {
                key: Key::new("shared", "texts", id),
                title: title.into(),
                text,
                fields: [("mtime".to_string(), 5.into())].into(),
                links: vec![Key::new("shared", "texts", "a")],
            },
        };
        // Above COMPRESS_MAX, multi-byte characters across every piece edge.
        let large = "İstanbul ğüşıöç kitapları ".repeat(30_000);
        assert!(large.len() > 2 * crate::payload::COMPRESS_MAX);
        let changes = [
            Change::Put {
                stored: stored("a", "kısa", "kısa metin".into()),
            },
            Change::Put {
                stored: stored("b", "Büyük başlık", large),
            },
            Change::Delete {
                key: Key::new("shared", "texts", "c"),
            },
        ];
        let mut stage = Stage::new(&path).unwrap();
        let mut expected = vec![0u8; HEADER + 5];
        for change in &changes {
            stage.push_change(change).unwrap();
            expected.extend_from_slice(&crate::binary_batch::entry(change).unwrap());
        }
        stage.finish(9).unwrap();
        // The pieces written from the document equal the codec's entry.
        let bytes = std::fs::read(&stage.path).unwrap();
        assert_eq!(&bytes[HEADER + 5..bytes.len() - 8], &expected[HEADER + 5..]);
        // The large document was indexed as it was staged; a replay skips it.
        let b = Key::new("shared", "texts", "b");
        assert!(stage.indexed.contains(&b));
        let replayed: Vec<Key> = stage
            .changes()
            .unwrap()
            .map(|c| match c.unwrap() {
                Change::Put { stored } => stored.document.key,
                Change::Delete { key } => key,
            })
            .collect();
        assert!(!replayed.contains(&b) && replayed.len() == 2);
        let records = stage
            .rows
            .keys()
            .enumerate()
            .map(|(id, key)| (key.clone(), id as u32))
            .collect();
        assert_eq!(stage.index.checkpoint_ids(&records).unwrap().map().len(), 1);
        // The copy passes the stored bytes in pieces and records their CRC.
        let payload = crate::binary_batch::entry(&changes[1]).unwrap()[5..].to_vec();
        let copy = |stage: &Stage| -> Result<Vec<u8>> {
            let staged = stage.copied()?.nth(1).unwrap()?;
            assert_eq!(staged.piece_len(), Some(payload.len()));
            let mut out = Vec::new();
            staged.copy_pieces(&mut |piece| {
                assert!(piece.len() <= crate::payload::PIECE);
                out.extend_from_slice(piece);
                Ok(())
            })?;
            let written = super::super::Recorded::written(&staged, 77, &[])?;
            assert!(matches!(
                written,
                crate::segment::Written::Put { offset: 77, len, checksum, version: 9, .. }
                    if len as usize == payload.len() && checksum == format::crc(&payload)
            ));
            Ok(out)
        };
        assert_eq!(copy(&stage).unwrap(), payload);
        // A changed byte inside the text fails the copy.
        let (offset, ..) = stage.rows[&b];
        let at = offset + 5 + payload.len() as u64 / 2;
        let flip = |stage: &Stage| {
            let mut file = crate::durable::OpenOptions::new()
                .read(true)
                .write(true)
                .open(&stage.path)
                .unwrap();
            let mut byte = [0];
            crate::segment::read_at(&file, at, &mut byte).unwrap();
            file.seek(SeekFrom::Start(at)).unwrap();
            file.write_all(&[byte[0] ^ 1]).unwrap();
        };
        flip(&stage);
        assert!(matches!(copy(&stage), Err(Error::Corrupt(_))));
        flip(&stage);
        assert_eq!(copy(&stage).unwrap(), payload);
        // A row whose sequence is not the payload's version is refused.
        stage.sequence = 10;
        assert!(matches!(copy(&stage), Err(Error::Corrupt(_))));
        drop(stage);
        std::fs::remove_dir_all(path).unwrap();
    }
    #[test]
    fn batched_stage_writes_match_the_entries_written_one_by_one() {
        let path = std::env::temp_dir().join(format!(
            "fdb-stage-{}-{}",
            std::process::id(),
            TEMP.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        std::fs::create_dir(&path).unwrap();
        let change = |n: usize| {
            if n % 17 == 5 {
                return Change::Delete {
                    key: Key::new("shared", "texts", &format!("k{n:04}")),
                };
            }
            // Two entries above the batch, not compressible to below it.
            let text = if n == 20 || n == 90 {
                (0..STAGE_WRITE / 4)
                    .map(|i| format!("{:x}", (i as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15)))
                    .collect::<String>()
            } else {
                format!("kitap {n} ").repeat(300 + n * 7)
            };
            Change::Put {
                stored: StoredDocument {
                    version: 3,
                    document: crate::Document {
                        key: Key::new("shared", "texts", &format!("k{n:04}")),
                        title: format!("Başlık {n}"),
                        text,
                        fields: Default::default(),
                        links: Vec::new(),
                    },
                },
            }
        };
        let mut stage = Stage::new(&path).unwrap();
        let mut expected = vec![0u8; HEADER + 5];
        for n in 0..120 {
            let entry = crate::binary_batch::entry(&change(n)).unwrap();
            if n == 20 {
                assert!(entry.len() >= STAGE_WRITE);
            }
            expected.extend_from_slice(&entry);
            stage.push_change(&change(n)).unwrap();
        }
        assert!(expected.len() > 4 * STAGE_WRITE);
        // Every Put past the small allowance is in the index, the earlier ones read back.
        let puts = (0..120).filter(|n| n % 17 != 5).count();
        let records = stage
            .rows
            .keys()
            .enumerate()
            .map(|(id, key)| (key.clone(), id as u32))
            .collect();
        let ids = stage.index.checkpoint_ids(&records).unwrap();
        assert_eq!(ids.map().len(), puts);
        stage.finish(3).unwrap();
        let bytes = std::fs::read(&stage.path).unwrap();
        assert_eq!(&bytes[HEADER + 5..bytes.len() - 8], &expected[HEADER + 5..]);
        // Entry 20 is large: indexed as it was staged, so the replay skips it.
        assert!(stage.indexed.iter().map(|k| k.id.as_str()).eq(["k0020"]));
        let replayed = (0..120).filter(|&n| n != 20);
        let mut count = 0;
        for (n, got) in replayed.zip(stage.changes().unwrap()) {
            count += 1;
            let want = change(n);
            let got = got.unwrap();
            assert_eq!(
                crate::binary_batch::entry(&got).unwrap(),
                crate::binary_batch::entry(&want).unwrap()
            );
        }
        assert_eq!(count, 119);
        drop(stage);
        std::fs::remove_dir(path).unwrap();
    }
    #[test]
    fn staged_frame_matches_existing_codec_torn_frames_are_atomic_and_entry_crc_is_checked() {
        let path = std::env::temp_dir().join(format!(
            "fdb-stage-{}-{}",
            std::process::id(),
            TEMP.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        std::fs::create_dir(&path).unwrap();
        let stored = |id: &str| StoredDocument {
            version: 1,
            document: crate::Document {
                key: Key::new("shared", "texts", id),
                title: "ŞİRKET".into(),
                text: "東京 🦀".into(),
                fields: Default::default(),
                links: Vec::new(),
            },
        };
        let mut stage = Stage::new(&path).unwrap();
        stage
            .push_change(&Change::Put {
                stored: stored("b"),
            })
            .unwrap();
        stage
            .push_change(&Change::Put {
                stored: stored("a"),
            })
            .unwrap();
        stage.finish(1).unwrap();
        let bytes = std::fs::read(&stage.path).unwrap();
        assert_eq!(
            bytes,
            format::encode(
                1,
                &Batch {
                    checkpoint: false,
                    changes: vec![
                        Change::Put {
                            stored: stored("b")
                        },
                        Change::Put {
                            stored: stored("a")
                        }
                    ]
                }
            )
            .unwrap()
        );
        let source = path.join("cut.fdb");
        let mut prefix = format::MAGIC_V4.to_vec();
        prefix.extend(
            format::encode(
                0,
                &Batch {
                    checkpoint: true,
                    changes: Vec::new(),
                },
            )
            .unwrap(),
        );
        for cut in 0..=bytes.len() {
            let mut all = prefix.clone();
            all.extend(&bytes[..cut]);
            std::fs::write(&source, all).unwrap();
            let mut file = OpenOptions::new()
                .read(true)
                .write(true)
                .open(&source)
                .unwrap();
            let mut found = 0;
            let seq = format::replay(&mut file, prefix.len() as u64, |_, batch| {
                found += batch.changes.len();
                Ok(())
            })
            .unwrap();
            assert_eq!(found, if cut == bytes.len() { 2 } else { 0 });
            assert_eq!(seq, if cut == bytes.len() { 1 } else { 0 });
        }
        let offset = stage.rows.values().next().unwrap().0;
        stage
            .file
            .as_mut()
            .unwrap()
            .seek(SeekFrom::Start(offset + 10))
            .unwrap();
        stage.file.as_mut().unwrap().write_all(b"!").unwrap();
        assert!(matches!(
            stage.changes().unwrap().next().unwrap(),
            Err(Error::Corrupt(_))
        ));
        assert!(matches!(
            stage.copied().unwrap().next().unwrap(),
            Err(Error::Corrupt(_))
        ));
        drop(stage);
        std::fs::remove_file(source).unwrap();
        std::fs::remove_dir(path).unwrap();
    }
}
