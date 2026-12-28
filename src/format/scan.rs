//! A tolerant pass over a native source or log for recovery: every frame that
//! still matches its checksum, and what can be told about the others.
use super::*;

/// Where one entry's payload is, and what its frame says about it.
pub(crate) struct Found {
    /// A frame of the checkpoint a log or run begins with.
    pub checkpoint: bool,
    /// 0: a document, 1: a deletion.
    pub tag: u8,
    pub offset: u64,
    pub len: u32,
    /// The frame matches its checksum.
    pub sound: bool,
}

#[derive(Default)]
pub(crate) struct Scan {
    pub found: Vec<Found>,
    /// Highest sequence of a valid frame header.
    pub sequence: Option<u64>,
    /// Damaged places whose entries cannot be told.
    pub lost_places: u32,
}

/// Length and sequence of a valid frame header.
fn header(bytes: &[u8]) -> Option<(usize, u64)> {
    let valid = &bytes[..4] == b"TXN2"
        && crc(&bytes[..20]) == u32::from_le_bytes(bytes[20..24].try_into().unwrap());
    let len = u32::from_le_bytes(bytes[4..8].try_into().unwrap()) as usize;
    (valid && (5..=MAX_FRAME).contains(&len))
        .then(|| (len, u64::from_le_bytes(bytes[8..16].try_into().unwrap())))
}

/// The next valid frame header after `at`.
fn next_header(file: &File, at: u64, end: u64) -> Option<u64> {
    const WINDOW: usize = 1024 * 1024;
    let mut start = at + 1;
    let mut bytes = Vec::new();
    while start + HEADER as u64 <= end {
        let n = ((end - start) as usize).min(WINDOW);
        bytes.resize(n, 0);
        // An unreadable stretch has no frame to go on with; look behind it.
        if crate::segment::read_at(file, start, &mut bytes).is_ok()
            && let Some(at) = bytes.windows(HEADER).position(|h| header(h).is_some())
        {
            return Some(start + at as u64);
        }
        if n < WINDOW {
            return None;
        }
        start += (n - HEADER + 1) as u64;
    }
    None
}

/// Scans the first `end` bytes. `log`: the last frame may be a write that was
/// cut short, which was never acknowledged and is no damage.
pub(crate) fn scan(file: &mut File, end: u64, log: bool) -> Result<Scan> {
    let mut out = Scan::default();
    let end = end.min(file.metadata()?.len());
    let mut magic = [0; 8];
    let mut at = 8;
    if end < 8 || crate::segment::read_at(file, 0, &mut magic).is_err() {
        out.lost_places = 1;
        return Ok(out);
    }
    if let Some(e) = newer_magic(&magic, b"FDBLOG", NEWEST_MAGIC) {
        return Err(e);
    }
    if &magic == MAGIC || &magic == MAGIC_V3 {
        return Err(Error::Invalid(
            "recovery does not read sources written before 0.3".into(),
        ));
    }
    if has_dictionary(&magic) {
        let mut len = [0; 4];
        if crate::segment::read_at(file, 8, &mut len).is_ok() {
            at += u64::from(u32::from_le_bytes(len)) + 8;
        }
        // A damaged length: the search for the next frame starts here.
        if at >= end {
            at = 8;
        }
    }
    let mut payload = Vec::new();
    while at < end {
        let mut head = [0; HEADER];
        let frame = (end - at >= HEADER as u64
            && crate::segment::read_at(file, at, &mut head).is_ok())
        .then(|| header(&head))
        .flatten();
        let fits = frame.filter(|(len, _)| (HEADER + len + 8) as u64 <= end - at);
        let Some((len, sequence)) = fits else {
            if let Some(next) = next_header(file, at, end) {
                out.lost_places += 1;
                at = next;
                continue;
            }
            let short = frame.is_some() || end - at < HEADER as u64;
            let last = out.sequence.unwrap_or_default();
            if !(log && (short || torn_tail(file, at, end, end, last)?)) {
                out.lost_places += 1;
            }
            break;
        };
        let start = at + HEADER as u64;
        let next = start + len as u64 + 8;
        payload.resize(len + 8, 0);
        if crate::segment::read_at(file, start, &mut payload).is_err() {
            out.lost_places += 1;
            at = next;
            continue;
        }
        let sound = payload[len..] == *FOOTER
            && crc(&payload[..len]) == u32::from_le_bytes(head[16..20].try_into().unwrap());
        if !sound
            && log
            && next_header(file, at, end).is_none()
            && torn_tail(file, at, next, end, out.sequence.unwrap_or_default())?
        {
            break;
        }
        out.sequence = out.sequence.max(Some(sequence));
        // A damaged flag must not hide a commit: recovery reports its entries.
        let checkpoint = sound && payload[0] != 0;
        let mut left = u32::from_le_bytes(payload[1..5].try_into().unwrap());
        let mut position = 5;
        while left > 0 && position + 5 <= len {
            let tag = payload[position];
            let n = u32::from_le_bytes(payload[position + 1..position + 5].try_into().unwrap());
            position += 5;
            if tag > 1 || n as usize > len - position {
                break;
            }
            out.found.push(Found {
                checkpoint,
                tag,
                offset: start + position as u64,
                len: n,
                sound,
            });
            position += n as usize;
            left -= 1;
        }
        // Lengths that do not add up: entries of this frame are missing.
        if left > 0 || position != len {
            out.lost_places += 1;
        }
        if payload.capacity() > 16 * 1024 * 1024 {
            payload = Vec::new();
        }
        at = next;
    }
    Ok(out)
}
