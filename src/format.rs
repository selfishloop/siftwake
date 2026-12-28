//! FDBLOG06: binary payloads in TXN2 frames; legacy JSON replay retained for fixtures.
//! file magic, then independently checksummed atomic transaction frames.
use crate::durable::File;
use crate::model::StoredDocument;
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::io::{Read, Seek, SeekFrom, Write};

pub(crate) const MAGIC: &[u8; 8] = b"FDBLOG01";
pub(crate) const MAGIC_V4: &[u8; 8] = b"FDBLOG04";
pub(crate) const MAGIC_V3: &[u8; 8] = b"FDBLOG03";
/// Releases 0.3.2 to 0.4.0: FDBLOG07 with an LZ4 dictionary (OFZ2 payloads).
pub(crate) const MAGIC_V5: &[u8; 8] = b"FDBLOG05";
/// Logs and run sources with compact payloads: the frames of FDBLOG04, whose
/// readers do not know those payloads.
pub(crate) const MAGIC_V6: &[u8; 8] = b"FDBLOG06";
/// A run source with a payload dictionary: FDBLOG07, u32 length, the
/// dictionary, u32 CRC of the length and dictionary, then FDBLOG06 frames.
pub(crate) const MAGIC_V7: &[u8; 8] = b"FDBLOG07";
/// The latest FDBLOGnn this release reads.
pub(crate) const NEWEST_MAGIC: u32 = 7;

/// Error for a run source magic this release does not read: a later
/// FDBLOGnn is a newer storage format, anything else is corrupt.
pub(crate) fn unsupported_magic(magic: &[u8; 8]) -> Error {
    newer_magic(magic, b"FDBLOG", NEWEST_MAGIC)
        .unwrap_or_else(|| Error::Corrupt("unsupported file format".into()))
}

/// `FormatTooNew` when `magic` is `family` and a two-digit number above
/// `newest`, the latest member this release reads.
pub(crate) fn newer_magic(magic: &[u8; 8], family: &[u8; 6], newest: u32) -> Option<Error> {
    let digits = magic.strip_prefix(family.as_slice())?;
    let number = std::str::from_utf8(digits).ok()?.parse::<u32>().ok()?;
    (digits.iter().all(u8::is_ascii_digit) && number > newest).then(|| {
        Error::FormatTooNew(format!(
            "{} is a newer storage format",
            String::from_utf8_lossy(magic)
        ))
    })
}

/// FDBLOG04 on: binary frames checked by the native validator.
pub(crate) fn is_native(magic: &[u8; 8]) -> bool {
    [MAGIC_V4, MAGIC_V5, MAGIC_V6, MAGIC_V7].contains(&magic)
}

/// Whether a dictionary block follows this magic.
pub(crate) fn has_dictionary(magic: &[u8; 8]) -> bool {
    magic == MAGIC_V5 || magic == MAGIC_V7
}

/// The bytes of a run source before its first frame.
pub(crate) fn source_head(dict: Option<&crate::payload::Dict>) -> Vec<u8> {
    let Some(dict) = dict else {
        return MAGIC_V6.to_vec();
    };
    let mut head = MAGIC_V7.to_vec();
    head.extend_from_slice(&(dict.bytes().len() as u32).to_le_bytes());
    head.extend_from_slice(dict.bytes());
    let checksum = crc(&head[8..]);
    head.extend_from_slice(&checksum.to_le_bytes());
    head
}

/// After a magic with a dictionary: the dictionary block (`end` bytes at most), as
/// read, and its dictionary.
pub(crate) fn read_dictionary(
    reader: &mut impl Read,
    end: u64,
) -> Result<(Vec<u8>, crate::payload::Dict)> {
    let mut len = [0; 4];
    reader.read_exact(&mut len)?;
    let n = u32::from_le_bytes(len) as usize;
    if n == 0 || n > crate::payload::Dict::MAX || (n + 8) as u64 > end {
        return Err(Error::Corrupt("source dictionary length".into()));
    }
    let mut block = vec![0; n + 8];
    block[..4].copy_from_slice(&len);
    reader.read_exact(&mut block[4..])?;
    let checksum = u32::from_le_bytes(block[n + 4..].try_into().unwrap());
    if crc(&block[..n + 4]) != checksum {
        return Err(Error::Corrupt("source dictionary checksum".into()));
    }
    let dict = crate::payload::Dict::new(block[4..n + 4].to_vec())
        .map_err(|e| Error::Corrupt(e.to_string()))?;
    Ok((block, dict))
}

/// The dictionary of a run source file, if it has one.
pub(crate) fn source_dictionary(file: &File) -> Result<Option<crate::payload::Dict>> {
    let mut magic = [0; 8];
    crate::segment::read_at(file, 0, &mut magic)?;
    if !has_dictionary(&magic) {
        return Ok(None);
    }
    let len = file.metadata()?.len();
    let mut reader = PositionedReader { file, at: 8 };
    let mut dictionary = read_dictionary(&mut reader, len.saturating_sub(8))?.1;
    dictionary.outdated = &magic == MAGIC_V5;
    Ok(Some(dictionary))
}

/// Marks an open log of 0.3 or 0.4.0 as holding compact payloads, before one
/// is appended, so those releases refuse it instead of finding it corrupt.
/// One byte changes: a torn write leaves the old mark or the new one.
pub(crate) fn mark_compact(log: &mut File) -> Result<()> {
    let mut magic = [0; 8];
    crate::segment::read_at(log, 0, &mut magic)?;
    if &magic == MAGIC_V4 {
        log.seek(SeekFrom::Start(7))?;
        log.write_all(&MAGIC_V6[7..])?;
    }
    Ok(())
}

/// The dictionary block of a source whose magic may be damaged; its own CRC
/// tells whether it is one.
pub(crate) fn salvaged_dictionary(file: &File) -> Option<crate::payload::Dict> {
    let len = file.metadata().ok()?.len();
    let mut reader = PositionedReader { file, at: 8 };
    Some(read_dictionary(&mut reader, len.checked_sub(8)?).ok()?.1)
}

struct PositionedReader<'a> {
    file: &'a File,
    at: u64,
}
impl Read for PositionedReader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        crate::segment::read_at(self.file, self.at, buf)
            .map_err(|e| std::io::Error::other(e.to_string()))?;
        self.at += buf.len() as u64;
        Ok(buf.len())
    }
}
pub(crate) const MAX_FRAME: usize = 64 * 1024 * 1024;
const HEADER: usize = 24;
const FOOTER: &[u8; 8] = b"FDBDONE1";

pub(crate) mod native_check;
pub(crate) mod scan;
pub(crate) use native_check::check_native_prefix;
pub(crate) use native_check::visit_native_prefix;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Batch {
    pub checkpoint: bool,
    pub changes: Vec<Change>,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Change {
    Put { stored: StoredDocument },
    Delete { key: crate::model::Key },
}

/// An entry a run source writer appends: a change to encode, or a Put
/// payload copied as another source stored it.
pub(crate) trait SourceEntry {
    /// Upper bound of the entry's length: tag, u32 length and payload.
    fn entry_len(&self) -> Result<usize>;
    /// The entry's tag and payload; `scratch` is reused for encoding.
    fn parts<'a>(&'a self, scratch: &'a mut Vec<u8>) -> Result<(u8, &'a [u8])>;
    /// A Put payload that `parts` does not hold: its length, and a copy that
    /// passes its bytes to `out` in pieces. `None` for other entries.
    fn piece_len(&self) -> Option<usize> {
        None
    }
    fn copy_pieces(&self, _out: &mut dyn FnMut(&[u8]) -> Result<()>) -> Result<()> {
        Err(Error::Invalid("entry has no pieces".into()))
    }
}

impl SourceEntry for Change {
    fn entry_len(&self) -> Result<usize> {
        crate::binary_batch::entry_len(self)
    }
    fn parts<'a>(&'a self, scratch: &'a mut Vec<u8>) -> Result<(u8, &'a [u8])> {
        scratch.clear();
        crate::binary_batch::write_entry(scratch, self)?;
        Ok((scratch[0], &scratch[5..]))
    }
}

/// A merge or rewrite entry: a live document's stored payload bytes, checked against its record's length and CRC and recoded
/// for the new run's dictionary when needed, or a tombstone.
pub(crate) enum Copied {
    Put(Vec<u8>),
    /// A payload larger than `payload::COMPRESS_MAX`, copied in pieces from
    /// its run (slot) while its CRC is checked, so it is never held whole.
    Stored(std::sync::Arc<crate::segment::DiskIndex>, u32, usize),
    Delete(Change),
}

impl Copied {
    /// The copy of a live or deleted slot of `index` for a run whose
    /// dictionary is `dict`.
    pub(crate) fn of(
        index: &std::sync::Arc<crate::segment::DiskIndex>,
        slot: u32,
        dict: Option<&crate::payload::Dict>,
    ) -> Result<Self> {
        if index.deleted(slot) {
            return Ok(Copied::Delete(Change::Delete {
                key: index.key(slot)?,
            }));
        }
        let (len, _, _) = index.stored_record(slot)?;
        Ok(if len as usize > crate::payload::COMPRESS_MAX {
            Copied::Stored(index.clone(), slot, len as usize)
        } else {
            let stored = index.read_stored_payload(slot)?;
            let from = index.dictionary().map(|d| &**d);
            Copied::Put(crate::payload::recode(&stored, from, dict)?.unwrap_or(stored))
        })
    }
    pub(crate) fn is_put(&self) -> bool {
        !matches!(self, Copied::Delete(_))
    }
}

impl SourceEntry for Copied {
    fn entry_len(&self) -> Result<usize> {
        match self {
            Copied::Put(payload) => Ok(5 + payload.len()),
            Copied::Stored(_, _, len) => Ok(5 + len),
            Copied::Delete(change) => change.entry_len(),
        }
    }
    fn parts<'a>(&'a self, scratch: &'a mut Vec<u8>) -> Result<(u8, &'a [u8])> {
        match self {
            Copied::Put(payload) => Ok((0, payload)),
            Copied::Stored(..) => Err(Error::Invalid("stored copy has no parts".into())),
            Copied::Delete(change) => change.parts(scratch),
        }
    }
    fn piece_len(&self) -> Option<usize> {
        match self {
            Copied::Stored(_, _, len) => Some(*len),
            _ => None,
        }
    }
    fn copy_pieces(&self, out: &mut dyn FnMut(&[u8]) -> Result<()>) -> Result<()> {
        match self {
            Copied::Stored(index, slot, _) => index.copy_stored_payload(*slot, out),
            _ => Err(Error::Invalid("entry has no pieces".into())),
        }
    }
}

// CRC32 IEEE; framing and integrity are implemented here, not delegated to a DB.
const fn crc_table() -> [u32; 256] {
    let mut table = [0; 256];
    let mut n = 0;
    while n < 256 {
        let mut value = n as u32;
        let mut bit = 0;
        while bit < 8 {
            value = (value >> 1) ^ (0xedb88320 & 0u32.wrapping_sub(value & 1));
            bit += 1;
        }
        table[n] = value;
        n += 1;
    }
    table
}
const CRC_TABLE: [u32; 256] = crc_table();
const fn crc_slices() -> [[u32; 256]; 8] {
    let mut tables = [[0; 256]; 8];
    tables[0] = CRC_TABLE;
    let mut row = 1;
    while row < 8 {
        let mut n = 0;
        while n < 256 {
            let value = tables[row - 1][n];
            tables[row][n] = (value >> 8) ^ CRC_TABLE[(value & 255) as usize];
            n += 1;
        }
        row += 1;
    }
    tables
}
const CRC_SLICES: [[u32; 256]; 8] = crc_slices();

pub(crate) fn crc_extend(state: u32, bytes: &[u8]) -> u32 {
    // Preserve the raw (unfinalized) state contract. crc32fast accepts and
    // returns finalized IEEE CRCs; complement on both sides, including for
    // chained/nonzero initial states. Tiny frame headers stay on our tables.
    if bytes.len() >= 128 {
        let mut hasher = crc32fast::Hasher::new_with_initial(!state);
        hasher.update(bytes);
        return !hasher.finalize();
    }
    crc_extend_tables(state, bytes)
}

fn crc_extend_tables(state: u32, bytes: &[u8]) -> u32 {
    let (chunks, tail) = bytes.as_chunks::<8>();
    let mut state = state;
    for chunk in chunks {
        let word = state ^ u32::from_le_bytes(chunk[..4].try_into().unwrap());
        state = CRC_SLICES[7][(word & 255) as usize]
            ^ CRC_SLICES[6][((word >> 8) & 255) as usize]
            ^ CRC_SLICES[5][((word >> 16) & 255) as usize]
            ^ CRC_SLICES[4][(word >> 24) as usize]
            ^ CRC_SLICES[3][chunk[4] as usize]
            ^ CRC_SLICES[2][chunk[5] as usize]
            ^ CRC_SLICES[1][chunk[6] as usize]
            ^ CRC_SLICES[0][chunk[7] as usize];
    }
    tail.iter().fold(state, |s, b| {
        (s >> 8) ^ CRC_TABLE[((s ^ *b as u32) & 255) as usize]
    })
}

pub(crate) fn crc(bytes: &[u8]) -> u32 {
    !crc_extend(!0, bytes)
}

const fn crc_transform(matrix: &[u32; 32], mut value: u32) -> u32 {
    let mut result = 0;
    let mut bit = 0;
    while value != 0 {
        if value & 1 != 0 {
            result ^= matrix[bit];
        }
        value >>= 1;
        bit += 1;
    }
    result
}

// IEEE zero-byte shift operators, then powers of two bytes. No heap allocation.
const fn crc_shift_powers() -> [[u32; 32]; 64] {
    let mut powers = [[0; 32]; 64];
    let mut bit = 0;
    while bit < 32 {
        let mut value = 1u32 << bit;
        let mut step = 0;
        while step < 8 {
            value = (value >> 1) ^ (0xedb88320 & 0u32.wrapping_sub(value & 1));
            step += 1;
        }
        powers[0][bit] = value;
        bit += 1;
    }
    let mut power = 1;
    while power < 64 {
        let mut bit = 0;
        while bit < 32 {
            powers[power][bit] = crc_transform(&powers[power - 1], powers[power - 1][bit]);
            bit += 1;
        }
        power += 1;
    }
    powers
}
static CRC_SHIFT_POWERS: [[u32; 32]; 64] = crc_shift_powers();

/// CRC(A || B), using already computed, finalized IEEE CRCs and B's byte length.
pub(crate) fn crc_combine(mut left: u32, right: u32, mut right_len: u64) -> u32 {
    let mut bit = 0;
    while right_len != 0 {
        if right_len & 1 != 0 {
            left = crc_transform(&CRC_SHIFT_POWERS[bit], left);
        }
        right_len >>= 1;
        bit += 1;
    }
    left ^ right
}

pub(crate) fn prefix_crc(file: &mut File, end: u64) -> Result<u32> {
    #[cfg(test)]
    native_check::SOURCE_PASSES.with(|n| n.set(n.get() + 1));
    file.seek(SeekFrom::Start(0))?;
    let mut input = file.take(end);
    let mut buffer = [0; 65536];
    let mut state = !0;
    let mut size = 0u64;
    loop {
        crate::engine::maintenance::check()?;
        let n = input.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        size += n as u64;
        state = crc_extend(state, &buffer[..n]);
    }
    if size != end {
        return Err(Error::Corrupt("truncated checkpoint".into()));
    }
    Ok(!state)
}

pub(crate) fn encode(sequence: u64, batch: &Batch) -> Result<Vec<u8>> {
    // Include the footer so finalization cannot grow/copy the entire payload.
    let payload_len = crate::binary_batch::encoded_len(batch)?;
    let mut bytes = Vec::with_capacity(HEADER + payload_len + FOOTER.len());
    bytes.resize(HEADER, 0);
    crate::binary_batch::encode_into(batch, &mut bytes)?;
    finish_frame(sequence, bytes)
}

fn finish_frame(sequence: u64, mut bytes: Vec<u8>) -> Result<Vec<u8>> {
    let len = bytes.len() - HEADER;
    bytes[..4].copy_from_slice(b"TXN2");
    bytes[4..8].copy_from_slice(&(len as u32).to_le_bytes());
    bytes[8..16].copy_from_slice(&sequence.to_le_bytes());
    let checksum = crc(&bytes[HEADER..]);
    bytes[16..20].copy_from_slice(&checksum.to_le_bytes());
    let checksum = crc(&bytes[..20]);
    bytes[20..24].copy_from_slice(&checksum.to_le_bytes());
    bytes.extend_from_slice(FOOTER);
    Ok(bytes)
}

pub(crate) fn append(file: &mut File, bytes: &[u8]) -> Result<()> {
    append_with_sync(file, bytes, true)
}

pub(crate) fn append_with_sync(file: &mut File, bytes: &[u8], sync: bool) -> Result<()> {
    file.seek(SeekFrom::End(0))?;
    file.write_all(bytes)?;
    if sync {
        crate::durable::sync(file)?;
    }
    Ok(())
}

// Used by the WAL delta writer, and by `wal_delta`'s own tests, whose module
// exists only with one of these features.
#[cfg(test)]
pub(crate) fn encode_located(
    sequence: u64,
    batch: &Batch,
) -> Result<(Vec<u8>, Vec<Option<crate::wal_delta::Location>>)> {
    let bytes = encode(sequence, batch)?;
    let locations = crate::wal_delta::locations(
        &bytes[HEADER..bytes.len() - FOOTER.len()],
        HEADER as u64,
        batch,
    )?;
    Ok((bytes, locations))
}

pub(crate) fn replay_located(
    file: &mut File,
    checkpoint_end: u64,
    mut apply: impl FnMut(u64, Batch, Vec<Option<crate::wal_delta::Location>>) -> Result<()>,
) -> Result<u64> {
    replay_impl(
        file,
        checkpoint_end,
        None,
        None,
        false,
        &mut |seq, batch, payload, start| {
            let locations = crate::wal_delta::locations(payload, start, &batch)?;
            apply(seq, batch, locations)
        },
    )
}

#[cfg(test)]
thread_local! {
    /// Flips one entry byte on disk after the next frame is written.
    pub(crate) static READ_BACK_FAULT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
pub(crate) fn append_checkpoint_changes(
    file: &mut File,
    sequence: u64,
    changes: impl Iterator<Item = Result<Change>>,
) -> Result<()> {
    append_checkpoint_changes_with(file, sequence, changes, |_, _, _| Ok(()))
}

/// Only unpublished immutable run sources; transaction WAL retains atomic encode.
/// `written` sees each entry as it is written: the file offset of its payload,
/// the change, and the payload bytes.
/// Each frame's bytes read back from the file must match the bytes written.
pub(crate) fn append_checkpoint_changes_with<E: SourceEntry>(
    file: &mut File,
    sequence: u64,
    changes: impl Iterator<Item = Result<E>>,
    mut written: impl FnMut(u64, &E, &[u8]) -> Result<()>,
) -> Result<()> {
    use std::io::BufWriter;
    let mut changes = changes.peekable();
    let mut scratch = Vec::new();
    loop {
        crate::engine::maintenance::check()?;
        let lease = crate::write_budget::reserve(64 * 1024, 8 * 1024)?;
        let start = file.seek(SeekFrom::End(0))?;
        file.write_all(&[0; HEADER])?;
        let mut len = 5usize;
        let mut count = 0u32;
        // CRC of the entries as written, without the frame head.
        let mut entries = !0u32;
        {
            let mut writer = BufWriter::with_capacity(lease.bytes, &mut *file);
            writer.write_all(&[1, 0, 0, 0, 0])?;
            while let Some(next) = changes.peek() {
                let entry_len = match next {
                    Ok(entry) => entry.entry_len()?,
                    Err(_) => {
                        changes.next().unwrap()?;
                        unreachable!();
                    }
                };
                if entry_len > MAX_FRAME - 5 {
                    return Err(Error::Invalid("checkpoint exceeds 64 MiB".into()));
                }
                if count != 0 && len + entry_len > 8 * 1024 * 1024 {
                    break;
                }
                let change = changes.next().unwrap()?;
                if let Some(n) = change.piece_len() {
                    let mut head = [0, 0, 0, 0, 0];
                    head[1..].copy_from_slice(
                        &u32::try_from(n)
                            .map_err(|_| Error::Invalid("checkpoint entry too large".into()))?
                            .to_le_bytes(),
                    );
                    writer.write_all(&head)?;
                    entries = crc_extend(entries, &head);
                    let mut copied = 0usize;
                    change.copy_pieces(&mut |piece| {
                        writer.write_all(piece)?;
                        entries = crc_extend(entries, piece);
                        copied += piece.len();
                        Ok(())
                    })?;
                    if copied != n {
                        return Err(Error::Corrupt("stored payload length changed".into()));
                    }
                    // The payload is not held; `written` sees no bytes.
                    written(start + (HEADER + len + 5) as u64, &change, &[])?;
                    len += 5 + n;
                    count += 1;
                    continue;
                }
                let (tag, payload) = change.parts(&mut scratch)?;
                let mut head = [tag, 0, 0, 0, 0];
                head[1..].copy_from_slice(
                    &u32::try_from(payload.len())
                        .map_err(|_| Error::Invalid("checkpoint entry too large".into()))?
                        .to_le_bytes(),
                );
                writer.write_all(&head)?;
                writer.write_all(payload)?;
                written(start + (HEADER + len + 5) as u64, &change, payload)?;
                entries = crc_extend(crc_extend(entries, &head), payload);
                len += 5 + payload.len();
                count += 1;
            }
            writer.flush()?;
        }
        #[cfg(test)]
        if READ_BACK_FAULT.with(|f| f.replace(false)) {
            // A byte that differs on disk from the byte written.
            file.seek(SeekFrom::Start(start + HEADER as u64 + 5))?;
            let mut byte = [0];
            file.read_exact(&mut byte)?;
            file.seek(SeekFrom::Start(start + HEADER as u64 + 5))?;
            file.write_all(&[byte[0] ^ 1])?;
        }
        // Count is known only after streaming. Patch it, then checksum in 64 KiB blocks.
        file.seek(SeekFrom::Start(start + HEADER as u64 + 1))?;
        file.write_all(&count.to_le_bytes())?;
        file.seek(SeekFrom::Start(start + HEADER as u64))?;
        let mut state = !0;
        let mut remaining = len;
        let mut buffer = [0; 64 * 1024];
        while remaining != 0 {
            crate::engine::maintenance::check()?;
            let n = remaining.min(buffer.len());
            file.read_exact(&mut buffer[..n])?;
            state = crc_extend(state, &buffer[..n]);
            remaining -= n;
        }
        let mut head = [1, 0, 0, 0, 0];
        head[1..].copy_from_slice(&count.to_le_bytes());
        if crc_combine(crc(&head), !entries, (len - 5) as u64) != !state {
            return Err(Error::Corrupt("checkpoint frame read back differs".into()));
        }
        file.write_all(FOOTER)?;
        let mut header = [0; HEADER];
        header[..4].copy_from_slice(b"TXN2");
        header[4..8].copy_from_slice(&(len as u32).to_le_bytes());
        header[8..16].copy_from_slice(&sequence.to_le_bytes());
        header[16..20].copy_from_slice(&(!state).to_le_bytes());
        let checksum = crc(&header[..20]);
        header[20..24].copy_from_slice(&checksum.to_le_bytes());
        file.seek(SeekFrom::Start(start))?;
        file.write_all(&header)?;
        file.seek(SeekFrom::Start(start + (HEADER + len + 8) as u64))?;
        {
            crate::durable::sync(file)?;
        }
        drop(lease);
        if changes.peek().is_none() {
            return Ok(());
        }
    }
}

#[cfg(test)]
pub(crate) fn replay(
    file: &mut File,
    checkpoint_end: u64,
    mut apply: impl FnMut(u64, Batch) -> Result<()>,
) -> Result<u64> {
    replay_impl(
        file,
        checkpoint_end,
        None,
        None,
        false,
        &mut |seq, batch, _, _| apply(seq, batch),
    )
}

/// Immutable checkpoints only. CRC/footer are verified before emitting changes.
/// None starts a frame, including an empty checkpoint. Errors prevent publication.
pub(crate) fn replay_prefix_changes(
    file: &mut File,
    end: u64,
    mut emit: impl FnMut(u64, Option<Change>) -> Result<()>,
) -> Result<u64> {
    use std::io::BufReader;
    file.seek(SeekFrom::Start(0))?;
    if end < 8 || file.metadata()?.len() < end {
        return Err(Error::Corrupt("truncated checkpoint".into()));
    }
    let mut magic = [0; 8];
    file.read_exact(&mut magic)?;
    if &magic != MAGIC && &magic != MAGIC_V3 && !is_native(&magic) {
        return Err(unsupported_magic(&magic));
    }
    let mut cursor = 8u64;
    let dict = if has_dictionary(&magic) {
        let (block, dict) = read_dictionary(file, end - 8)?;
        cursor += block.len() as u64;
        Some(dict)
    } else {
        None
    };
    let mut sequence = None;
    let mut buffer = [0; 64 * 1024];
    while cursor < end {
        if end - cursor < HEADER as u64 {
            return Err(Error::Corrupt("short checkpoint header".into()));
        }
        let mut header = [0; HEADER];
        file.read_exact(&mut header)?;
        if ((is_native(&magic) && &header[..4] != b"TXN2")
            || (&header[..4] != b"TXN1" && &header[..4] != b"TXN2"))
            || crc(&header[..20]) != u32::from_le_bytes(header[20..24].try_into().unwrap())
        {
            return Err(Error::Corrupt("checkpoint header checksum".into()));
        }
        let len = u32::from_le_bytes(header[4..8].try_into().unwrap()) as usize;
        let seq = u64::from_le_bytes(header[8..16].try_into().unwrap());
        if len > MAX_FRAME
            || (HEADER + len + 8) as u64 > end - cursor
            || sequence.is_some_and(|previous| previous != seq)
        {
            return Err(Error::Corrupt("checkpoint frame bounds/sequence".into()));
        }
        let start = cursor + HEADER as u64;
        let mut remaining = len;
        let mut state = !0;
        while remaining != 0 {
            let count = remaining.min(buffer.len());
            file.read_exact(&mut buffer[..count])?;
            state = crc_extend(state, &buffer[..count]);
            remaining -= count;
        }
        let mut footer = [0; 8];
        file.read_exact(&mut footer)?;
        if &footer != FOOTER || !state != u32::from_le_bytes(header[16..20].try_into().unwrap()) {
            return Err(Error::Corrupt("checkpoint payload checksum/footer".into()));
        }
        file.seek(SeekFrom::Start(start))?;
        if &header[..4] == b"TXN2" {
            if len < 5 {
                return Err(Error::Corrupt("short binary checkpoint batch".into()));
            }
            let mut reader = BufReader::with_capacity(64 * 1024, (&mut *file).take(len as u64));
            let mut head = [0; 5];
            reader.read_exact(&mut head)?;
            let count = u32::from_le_bytes(head[1..5].try_into().unwrap()) as usize;
            if head[0] != 1 || count > (len - 5) / 17 {
                return Err(Error::Corrupt("binary checkpoint flag/count".into()));
            }
            emit(seq, None)?;
            let mut remaining = len - 5;
            let mut scratch = Vec::new();
            for _ in 0..count {
                if remaining < 5 {
                    return Err(Error::Corrupt("binary checkpoint entry header".into()));
                }
                let mut entry = [0; 5];
                reader.read_exact(&mut entry)?;
                remaining -= 5;
                let n = u32::from_le_bytes(entry[1..5].try_into().unwrap()) as usize;
                if n > remaining {
                    return Err(Error::Corrupt("binary checkpoint entry bounds".into()));
                }
                if scratch.capacity() > 256 * 1024 {
                    scratch = Vec::new();
                }
                scratch.resize(n, 0);
                reader.read_exact(&mut scratch)?;
                emit(
                    seq,
                    Some(crate::binary_batch::decode_entry_with(
                        entry[0],
                        &scratch,
                        dict.as_ref(),
                    )?),
                )?;
                remaining -= n;
            }
            if remaining != 0 {
                return Err(Error::Corrupt("binary checkpoint trailing bytes".into()));
            }
            drop(reader);
            cursor += (HEADER + len + 8) as u64;
            file.seek(SeekFrom::Start(cursor))?;
            sequence = Some(seq);
            continue;
        }
        emit(seq, None)?;
        let mut input = crate::json_stream::Input {
            position: 0,
            reader: BufReader::with_capacity(64 * 1024, (&mut *file).take(len as u64)),
            scratch: Vec::new(),
            limit: MAX_FRAME,
        };
        input.expect(b'{')?;
        let (mut flag_seen, mut changes_seen) = (false, false);
        loop {
            let field: String = input.value()?;
            input.expect(b':')?;
            match field.as_str() {
                "checkpoint" if !flag_seen => {
                    flag_seen = true;
                    if !input.value::<bool>()? {
                        return Err(Error::Corrupt(
                            "normal transaction inside immutable source".into(),
                        ));
                    }
                }
                "changes" if !changes_seen => {
                    changes_seen = true;
                    input.array(|change| emit(seq, Some(change)))?;
                }
                _ => return Err(Error::Corrupt("unknown/duplicate checkpoint field".into())),
            }
            input.whitespace()?;
            match input.byte()? {
                b'}' => break,
                b',' => {}
                _ => return Err(Error::Corrupt("checkpoint object delimiter".into())),
            }
        }
        input.whitespace()?;
        if !flag_seen || !changes_seen || input.peek()?.is_some() {
            return Err(Error::Corrupt("incomplete checkpoint schema".into()));
        }
        drop(input);
        cursor += (HEADER + len + 8) as u64;
        file.seek(SeekFrom::Start(cursor))?;
        sequence = Some(seq);
    }
    sequence.ok_or_else(|| Error::Corrupt("missing checkpoint".into()))
}

/// A full active-log check without truncating an incomplete trailing frame.
pub(crate) fn check_log(
    file: &mut File,
    checkpoint_end: u64,
    mut apply: impl FnMut(u64, Batch) -> Result<()>,
) -> Result<u64> {
    let end = file.metadata()?.len();
    replay_impl(
        file,
        checkpoint_end,
        Some(end),
        None,
        false,
        &mut |seq, batch, _, _| apply(seq, batch),
    )
}

/// Where commit `sequence` ends in a log another handle may be appending to.
/// `end` and `last`: the end and sequence of its checkpoint.
pub(crate) fn log_end(file: &File, mut end: u64, mut last: u64, sequence: u64) -> Result<u64> {
    while last < sequence {
        let mut header = [0; HEADER];
        crate::segment::read_at(file, end, &mut header)?;
        if crc(&header[..20]) != u32::from_le_bytes(header[20..24].try_into().unwrap()) {
            return Err(Error::Corrupt("log frame header".into()));
        }
        let len = u32::from_le_bytes(header[4..8].try_into().unwrap()) as usize;
        last = u64::from_le_bytes(header[8..16].try_into().unwrap());
        end += (HEADER + len + 8) as u64;
    }
    Ok(end)
}

/// Whether the invalid frame in `start..end` of an active log is a write a
/// power loss cut short. The new file size can reach the disk before the
/// bytes, which then read as zeros, at least one whole sector of the frame.
/// A sync that returned leaves none, so the frame was never acknowledged. Any
/// other damage, or a later frame, means data that was: that stays an error.
fn torn_tail(file: &mut File, start: u64, end: u64, size: u64, sequence: u64) -> Result<bool> {
    const SECTOR: u64 = 512;
    file.seek(SeekFrom::Start(start))?;
    let mut bytes = Vec::new();
    (&mut *file).take(size - start).read_to_end(&mut bytes)?;
    let later = bytes.windows(HEADER).skip(1).any(|h| {
        (&h[..4] == b"TXN1" || &h[..4] == b"TXN2")
            && u64::from_le_bytes(h[8..16].try_into().unwrap()) > sequence
            && crc(&h[..20]) == u32::from_le_bytes(h[20..24].try_into().unwrap())
    });
    if later {
        return Ok(false);
    }
    let mut at = start;
    while at < end {
        let next = ((at / SECTOR + 1) * SECTOR).min(end);
        if bytes[(at - start) as usize..(next - start) as usize]
            .iter()
            .all(|b| *b == 0)
        {
            return Ok(true);
        }
        at = next;
    }
    Ok(false)
}

fn replay_impl(
    file: &mut File,
    checkpoint_end: u64,
    prefix: Option<u64>,
    expected_source_crc: Option<u32>,
    native_validation: bool,
    apply: &mut impl FnMut(u64, Batch, &[u8], u64) -> Result<()>,
) -> Result<u64> {
    file.seek(SeekFrom::Start(0))?;
    let actual_size = file.metadata()?.len();
    let size = prefix.unwrap_or(actual_size);
    if actual_size < size || size < checkpoint_end {
        return Err(Error::Corrupt("published checkpoint truncated".into()));
    }
    let mut magic = [0; 8];
    file.read_exact(&mut magic)
        .map_err(|e| crate::durable::short_read(e, "truncated file header"))?;
    // A log or a run source without a dictionary.
    let native = is_native(&magic) && !has_dictionary(&magic);
    if &magic != MAGIC && &magic != MAGIC_V3 && !native {
        return Err(unsupported_magic(&magic));
    }
    if native_validation && !native {
        return Err(Error::Corrupt(
            "native validation requires binary frames".into(),
        ));
    }
    let mut source_crc = crc(&magic);
    let mut valid_end = 8u64;
    let mut sequence = 0;
    let mut first = true;
    while valid_end < size {
        if size - valid_end < HEADER as u64 {
            break;
        }
        let mut header = [0; HEADER];
        file.read_exact(&mut header)?;
        if ((native && &header[..4] != b"TXN2")
            || (&header[..4] != b"TXN1" && &header[..4] != b"TXN2"))
            || crc(&header[..20]) != u32::from_le_bytes(header[20..24].try_into().unwrap())
        {
            if prefix.is_none() && !first && torn_tail(file, valid_end, size, size, sequence)? {
                break;
            }
            return Err(Error::Corrupt(format!(
                "invalid transaction header at {valid_end}"
            )));
        }
        let len = u32::from_le_bytes(header[4..8].try_into().unwrap()) as usize;
        if len > MAX_FRAME {
            return Err(Error::Corrupt("oversized frame".into()));
        }
        if size - valid_end < (HEADER + len + 8) as u64 {
            break;
        }
        let seq = u64::from_le_bytes(header[8..16].try_into().unwrap());
        let mut payload = vec![0; len];
        file.read_exact(&mut payload)?;
        let mut footer = [0; 8];
        file.read_exact(&mut footer)?;
        let payload_crc = crc(&payload);
        if &footer != FOOTER
            || payload_crc != u32::from_le_bytes(header[16..20].try_into().unwrap())
        {
            let end = valid_end + (HEADER + len + 8) as u64;
            if prefix.is_none() && !first && torn_tail(file, valid_end, end, size, sequence)? {
                break;
            }
            return Err(Error::Corrupt(format!(
                "transaction checksum/footer mismatch at {valid_end}"
            )));
        }
        if expected_source_crc.is_some() {
            source_crc = !crc_extend(!source_crc, &header);
            source_crc = crc_combine(source_crc, payload_crc, len as u64);
            source_crc = !crc_extend(!source_crc, &footer);
        }
        let batch: Batch = if native_validation {
            if payload.len() < 5 || payload[0] > 1 {
                return Err(Error::Corrupt("binary checkpoint header".into()));
            }
            // Changes are validated by the borrowed callback after framing and
            // sequence checks. This mode never exposes an empty batch as data.
            Batch {
                checkpoint: payload[0] != 0,
                changes: Vec::new(),
            }
        } else if &header[..4] == b"TXN2" {
            crate::binary_batch::decode(&payload)?
        } else {
            serde_json::from_slice(&payload).map_err(|e| Error::Corrupt(e.to_string()))?
        };
        if (batch.checkpoint && (valid_end >= checkpoint_end || (!first && seq != sequence)))
            || (!batch.checkpoint
                && (valid_end < checkpoint_end
                    || seq
                        != sequence
                            .checked_add(1)
                            .ok_or_else(|| Error::Corrupt("sequence overflow".into()))?))
        {
            return Err(Error::Corrupt("invalid transaction sequence".into()));
        }
        if first && !batch.checkpoint {
            return Err(Error::Corrupt("missing initial checkpoint".into()));
        }
        let checkpoint = batch.checkpoint;
        if native_validation {
            apply(seq, batch, &payload, valid_end + HEADER as u64)?;
        } else {
            {
                apply(seq, batch, &payload, valid_end + HEADER as u64)?;
                drop(payload);
            }
        }
        sequence = seq;
        first = false;
        valid_end += (HEADER + len + 8) as u64;
        if checkpoint && valid_end > checkpoint_end {
            return Err(Error::Corrupt("invalid checkpoint boundary".into()));
        }
    }
    if first || valid_end < checkpoint_end {
        return Err(Error::Corrupt("missing complete checkpoint".into()));
    }
    // An incomplete trailing frame is discarded. This cannot distinguish a torn
    // unacknowledged write from later external truncation of acknowledged data.
    if valid_end != size && prefix.is_some() {
        return Err(Error::Corrupt("incomplete immutable source".into()));
    }
    if expected_source_crc.is_some_and(|expected| source_crc != expected) {
        return Err(Error::Corrupt("source checkpoint checksum mismatch".into()));
    }
    if valid_end != size {
        file.set_len(valid_end)?;
        crate::durable::sync(file)?;
    }
    file.seek(SeekFrom::End(0))?;
    Ok(sequence)
}

#[cfg(test)]
mod crc_tests {
    use super::*;
    #[test]
    fn accelerated_ieee_matches_tables_for_offsets_lengths_states_and_chaining() {
        // Bounded unit bytes, not a document/benchmark corpus.
        let mut random = 0x12345678u32;
        let bytes: Vec<_> = (0..262_177)
            .map(|_| {
                random ^= random << 13;
                random ^= random >> 17;
                random ^= random << 5;
                random as u8
            })
            .collect();
        for offset in 0..32 {
            for len in (0..260).chain([
                511, 1023, 1024, 1025, 4095, 4096, 4097, 65535, 65536, 262144,
            ]) {
                let input = &bytes[offset..offset + len];
                for state in [0, !0, 1, 0x12345678, 0xdeadbeef] {
                    let expected = crc_extend_tables(state, input);
                    assert_eq!(
                        crc_extend(state, input),
                        expected,
                        "offset={offset} len={len} state={state}"
                    );
                    for split in [0, len.min(127), len.min(128), len / 2, len] {
                        assert_eq!(
                            crc_extend(crc_extend(state, &input[..split]), &input[split..]),
                            expected
                        );
                    }
                }
            }
        }
    }
    #[test]
    fn streaming_checkpoint_checks_crc_before_emitting_and_rejects_schema_errors() {
        use crate::durable::OpenOptions;
        let path = std::env::temp_dir().join(format!(
            "fdb-checkpoint-stream-{}-{}.tmp",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let mut file = OpenOptions::new()
            .create_new(true)
            .read(true)
            .write(true)
            .open(&path)
            .unwrap();
        let batch = Batch {
            checkpoint: true,
            changes: vec![Change::Delete {
                key: crate::Key::new("şirket", "東京", "quote\"back\\🦀"),
            }],
        };
        let frame = encode(19, &batch).unwrap();
        let bytes = [
            MAGIC_V3.as_slice(),
            frame.as_slice(),
            encode(
                19,
                &Batch {
                    checkpoint: true,
                    changes: vec![],
                },
            )
            .unwrap()
            .as_slice(),
        ]
        .concat();
        file.write_all(&bytes).unwrap();
        let mut seen = Vec::new();
        assert_eq!(
            replay_prefix_changes(&mut file, bytes.len() as u64, |seq, change| {
                seen.push((seq, change.map(|c| serde_json::to_value(c).unwrap())));
                Ok(())
            })
            .unwrap(),
            19
        );
        assert_eq!(seen.len(), 3);
        assert!(seen[0].1.is_none() && seen[2].1.is_none());
        assert_eq!(
            seen[1].1.as_ref().unwrap(),
            &serde_json::to_value(&batch.changes[0]).unwrap()
        );
        for cut in 8..8 + frame.len() {
            let mut emitted = 0;
            assert!(
                replay_prefix_changes(&mut file, cut as u64, |_, _| {
                    emitted += 1;
                    Ok(())
                })
                .is_err()
            );
            assert_eq!(emitted, 0);
        }
        for position in 8..8 + frame.len() {
            let mut corrupt = bytes.clone();
            corrupt[position] ^= 1;
            file.seek(SeekFrom::Start(0)).unwrap();
            file.write_all(&corrupt).unwrap();
            let mut emitted = 0;
            assert!(
                replay_prefix_changes(&mut file, bytes.len() as u64, |_, _| {
                    emitted += 1;
                    Ok(())
                })
                .is_err()
            );
            assert_eq!(emitted, 0);
        }
        for payload in [
            r#"{"changes":[],"checkpoint":true}"#,
            r#"{"changes":[],"checkpoint":false}"#,
            r#"{"changes":[],"changes":[],"checkpoint":true}"#,
            r#"{"checkpoint":true}"#,
            r#"{"changes":[],"checkpoint":true,}"#,
            r#"{"changes":[],"checkpoint":true}null"#,
        ] {
            let payload = payload.as_bytes();
            let mut raw = b"TXN1".to_vec();
            raw.extend_from_slice(&(payload.len() as u32).to_le_bytes());
            raw.extend_from_slice(&19u64.to_le_bytes());
            raw.extend_from_slice(&crc(payload).to_le_bytes());
            raw.extend_from_slice(&crc(&raw).to_le_bytes());
            raw.extend_from_slice(payload);
            raw.extend_from_slice(FOOTER);
            file.set_len(0).unwrap();
            file.seek(SeekFrom::Start(0)).unwrap();
            file.write_all(MAGIC_V3).unwrap();
            file.write_all(&raw).unwrap();
            let result = replay_prefix_changes(&mut file, 8 + raw.len() as u64, |_, _| Ok(()));
            assert_eq!(
                result.is_ok(),
                payload == br#"{"changes":[],"checkpoint":true}"#
            );
        }
        drop(file);
        std::fs::remove_file(path).unwrap();
    }
    #[test]
    fn binary_frame_has_versioned_header_and_expected_crc() {
        for count in [0, 1, 100] {
            let batch = Batch {
                checkpoint: true,
                changes: (0..count)
                    .map(|n| Change::Delete {
                        key: crate::Key::new("şirket", "東京", &format!("quote\"back\\🦀{n}")),
                    })
                    .collect(),
            };
            let payload = crate::binary_batch::encode(&batch).unwrap();
            let mut reference = b"TXN2".to_vec();
            reference.extend_from_slice(&(payload.len() as u32).to_le_bytes());
            reference.extend_from_slice(&19u64.to_le_bytes());
            reference.extend_from_slice(&crc(&payload).to_le_bytes());
            reference.extend_from_slice(&crc(&reference).to_le_bytes());
            reference.extend_from_slice(&payload);
            reference.extend_from_slice(FOOTER);
            assert_eq!(encode(19, &batch).unwrap(), reference);
        }
    }
    #[test]
    fn streamed_checkpoint_is_byte_compatible_and_every_cut_is_rejected() {
        use crate::durable::OpenOptions;
        let path = std::env::temp_dir().join(format!(
            "fdb-stream-frame-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        for count in [0, 3] {
            let mut file = OpenOptions::new()
                .create(true)
                .truncate(true)
                .read(true)
                .write(true)
                .open(&path)
                .unwrap();
            file.write_all(MAGIC_V3).unwrap();
            let batch = Batch {
                checkpoint: true,
                changes: (0..count)
                    .map(|i| Change::Delete {
                        key: crate::Key::new("şirket", "東京", &format!("quote\"\\🦀{i}")),
                    })
                    .collect(),
            };
            let expected = encode(7, &batch).unwrap();
            append_checkpoint_changes(&mut file, 7, batch.changes.into_iter().map(Ok)).unwrap();
            let bytes = std::fs::read(&path).unwrap();
            assert_eq!(&bytes[8..], expected);
            for position in 8..bytes.len() {
                let mut damaged = bytes.clone();
                damaged[position] ^= 1;
                file.seek(SeekFrom::Start(0)).unwrap();
                file.write_all(&damaged).unwrap();
                assert!(replay(&mut file, bytes.len() as u64, |_, _| Ok(())).is_err());
            }
            file.seek(SeekFrom::Start(0)).unwrap();
            file.write_all(&bytes).unwrap();
            for cut in 8..bytes.len() {
                file.set_len(cut as u64).unwrap();
                assert!(replay(&mut file, bytes.len() as u64, |_, _| Ok(())).is_err());
                file.seek(SeekFrom::Start(0)).unwrap();
                file.write_all(&bytes).unwrap();
            }
        }
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn large_fields_start_another_frame_before_crossing_existing_limit() {
        use crate::durable::OpenOptions;
        let path = std::env::temp_dir().join(format!(
            "fdb-stream-large-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let mut file = OpenOptions::new()
            .create_new(true)
            .read(true)
            .write(true)
            .open(&path)
            .unwrap();
        file.write_all(MAGIC_V3).unwrap();
        let changes = [6usize, 61].into_iter().enumerate().map(|(id, mb)| {
            Ok(Change::Put {
                stored: StoredDocument {
                    version: 7,
                    document: crate::Document {
                        key: crate::Key::new("test", "files", &id.to_string()),
                        title: String::new(),
                        text: String::new(),
                        fields: std::collections::BTreeMap::from([(
                            "large".into(),
                            serde_json::Value::String("x".repeat(mb * 1024 * 1024)),
                        )]),
                        links: vec![],
                    },
                },
            })
        });
        append_checkpoint_changes(&mut file, 7, changes).unwrap();
        let mut frames = 0;
        let end = file.metadata().unwrap().len();
        replay(&mut file, end, |seq, batch| {
            assert_eq!(seq, 7);
            assert!(batch.checkpoint);
            assert_eq!(batch.changes.len(), 1);
            frames += 1;
            Ok(())
        })
        .unwrap();
        assert_eq!(frames, 2);
        assert_eq!(file.metadata().unwrap().len(), end);
        drop(file);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn ieee_crc_and_streaming_boundaries_remain_compatible() {
        assert_eq!(crc(b"123456789"), 0xcbf43926);
        assert_eq!(crc(b""), 0);
        let bytes: Vec<_> = (0..4099).map(|n| ((n * 71) % 256) as u8).collect();
        let mut reference = !0u32;
        for &b in &bytes {
            reference ^= b as u32;
            for _ in 0..8 {
                reference = (reference >> 1) ^ (0xedb88320 & 0u32.wrapping_sub(reference & 1));
            }
        }
        assert_eq!(crc(&bytes), !reference);
        for cut in (0..bytes.len()).step_by(7) {
            assert_eq!(
                !crc_extend(crc_extend(!0, &bytes[..cut]), &bytes[cut..]),
                !reference
            );
            assert_eq!(
                crc_combine(
                    crc(&bytes[..cut]),
                    crc(&bytes[cut..]),
                    (bytes.len() - cut) as u64
                ),
                !reference
            );
        }
        assert_eq!(crc_combine(crc(&bytes), crc(b""), 0), crc(&bytes));
        // Powers beyond a u32 length, without allocating a multi-GB buffer.
        let mut checksum = crc(b"abc");
        let mut length = 3u64;
        for _ in 0..34 {
            let doubled = crc_combine(checksum, checksum, length);
            let tripled = crc_combine(doubled, checksum, length);
            assert_eq!(tripled, crc_combine(checksum, doubled, length * 2));
            checksum = doubled;
            length *= 2;
        }
    }
}
