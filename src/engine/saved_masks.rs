//! SWMSK001: which slots newer runs hide, kept from one open to the next.
//!
//! Runs whose key ranges overlap make an open read every key to find the
//! superseded versions. `run-<newest>.masks.idx` holds the result for the
//! list of runs that ends with that run, so it goes away with it. The list is
//! compared run by run and the whole file has a CRC: a missing, stale or
//! damaged file only means the keys are read again. Little-endian:
//! magic, run count u32, per run {id u64, end u64, checksum u32, sequence
//! u64, keys u64, dense u32, n u32, n words u64 or slots u32}, CRC u32.
use super::*;
use std::io::{Read, Write};

const MAGIC: &[u8; 8] = b"SWMSK001";
pub(super) const SUFFIX: &str = "masks.idx";
/// 16 bytes per run and a bit per key at most; bounds the reader.
const MAX_BYTES: u64 = 256 * 1024 * 1024;

fn encode(runs: &[Source], cache: &MaskCache) -> Option<Vec<u8>> {
    let mut out = MAGIC.to_vec();
    out.extend_from_slice(&u32::try_from(runs.len()).ok()?.to_le_bytes());
    for run in runs {
        let entry = cache.entries.iter().find(|e| e.source == run.id)?;
        out.extend_from_slice(&run.id.to_le_bytes());
        out.extend_from_slice(&run.end.to_le_bytes());
        out.extend_from_slice(&run.checksum.to_le_bytes());
        out.extend_from_slice(&run.sequence.to_le_bytes());
        out.extend_from_slice(&(run.keys as u64).to_le_bytes());
        let (dense, n) = match &entry.mask {
            HiddenMask::Sparse(ids) => (0u32, ids.len()),
            HiddenMask::Dense(words) => (1, words.len()),
        };
        out.extend_from_slice(&dense.to_le_bytes());
        out.extend_from_slice(&u32::try_from(n).ok()?.to_le_bytes());
        match &entry.mask {
            HiddenMask::Sparse(ids) => ids
                .iter()
                .for_each(|id| out.extend_from_slice(&id.to_le_bytes())),
            HiddenMask::Dense(words) => words
                .iter()
                .for_each(|w| out.extend_from_slice(&w.to_le_bytes())),
        }
    }
    let crc = crc32fast::hash(&out);
    out.extend_from_slice(&crc.to_le_bytes());
    Some(out)
}

struct Input<'a>(&'a [u8]);
impl<'a> Input<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (head, rest) = self.0.split_at_checked(n)?;
        self.0 = rest;
        Some(head)
    }
    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }
    fn u64(&mut self) -> Option<u64> {
        Some(u64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }
}

/// The masks of `runs`; None unless the file is whole and about these runs.
fn decode(bytes: &[u8], runs: &[Source]) -> Option<Vec<Vec<u64>>> {
    let (data, crc) = bytes.split_at_checked(bytes.len().checked_sub(4)?)?;
    if crc32fast::hash(data).to_le_bytes() != crc {
        return None;
    }
    let mut input = Input(data);
    if input.take(8)? != MAGIC || input.u32()? as usize != runs.len() {
        return None;
    }
    let mut masks = Vec::with_capacity(runs.len());
    for run in runs {
        let same = input.u64()? == run.id
            && input.u64()? == run.end
            && input.u32()? == run.checksum
            && input.u64()? == run.sequence
            && input.u64()? == run.keys as u64;
        let dense = input.u32()?;
        let n = input.u32()? as usize;
        if !same || dense > 1 {
            return None;
        }
        let mut mask = vec![0u64; run.keys.div_ceil(64)];
        if dense == 1 {
            if n != mask.len() {
                return None;
            }
            for (word, bytes) in mask.iter_mut().zip(input.take(n * 8)?.as_chunks().0) {
                *word = u64::from_le_bytes(*bytes);
            }
            let used = run.keys % 64;
            if used != 0 && mask.last()? >> used != 0 {
                return None;
            }
        } else {
            for bytes in input.take(n.checked_mul(4)?)?.as_chunks().0 {
                let id = u32::from_le_bytes(*bytes) as usize;
                if id >= run.keys {
                    return None;
                }
                mask[id / 64] |= 1 << (id % 64);
            }
        }
        masks.push(mask);
    }
    input.0.is_empty().then_some(masks)
}

/// The longest list of the oldest runs with saved masks, and those masks.
pub(super) fn load(dir: &Path, runs: &[Run]) -> Option<Vec<Vec<u64>>> {
    let sources: Vec<_> = runs.iter().map(|run| run.source.clone()).collect();
    (1..=sources.len()).rev().find_map(|n| {
        if sources[..n].iter().any(|s| s.kind != Kind::Run) {
            return None;
        }
        let file = File::open(sources[n - 1].path(dir, SUFFIX)).ok()?;
        let mut bytes = Vec::new();
        file.take(MAX_BYTES).read_to_end(&mut bytes).ok()?;
        decode(&bytes, &sources[..n])
    })
}

impl Database {
    /// Keeps the masks for the next open. `scan`: read every key when they are
    /// not known. Best effort: without the file an open only takes longer.
    pub(super) fn save_masks(&mut self, scan: bool) {
        let runs = self.descriptors();
        let done = self.saved_masks.as_ref().is_none_or(|saved| *saved == runs);
        if done || self.poisoned || runs.len() < 2 || runs.iter().any(|s| s.kind != Kind::Run) {
            return;
        }
        let _writer = crate::access::WriterScope::enter();
        if self.write_masks(&runs, scan).is_some() {
            self.saved_masks = Some(runs);
        }
    }
    fn write_masks(&self, runs: &[Source], scan: bool) -> Option<()> {
        let cache = match self.known_masks(runs) {
            Some(cache) => cache,
            None if scan => open_masks::build(&self.runs, &BTreeSet::new()).ok()?.0,
            None => return None,
        };
        let bytes = encode(runs, &cache)?;
        let path = runs.last()?.path(&self.dir, SUFFIX);
        let name = path.file_name()?.to_str()?.split_once('.')?.0;
        // The name of a build file: an open removes one that is left over.
        let temporary = path.with_file_name(format!("{name}.build-{}-0-3", std::process::id()));
        // Not synced: the CRC tells whether a power loss left it whole.
        let write = || -> Result<()> {
            File::create(&temporary)?.write_all(&bytes)?;
            crate::durable::rename(&temporary, &path)
        };
        let written = write();
        if written.is_err() {
            let _ = fs::remove_file(&temporary);
        }
        written.ok()
    }
    /// The masks of all runs without the active WAL, if they are at hand.
    fn known_masks(&self, runs: &[Source]) -> Option<MaskCache> {
        let newest = runs.last()?.id;
        let complete = |cache: &MaskCache, shadow: bool| {
            runs.iter().all(|run| {
                (cache.entries.iter())
                    .any(|e| e.source == run.id && e.through == newest && (shadow || !e.shadow))
            })
        };
        {
            let own = self.mask_cache.lock().ok()?;
            if complete(&own, self.shadow.is_empty()) {
                return Some(own.clone());
            }
        }
        self.snapshot_context.as_ref()?.published(|view| {
            let cache = view.mask_cache.lock().ok()?;
            (view.shadow.is_empty() && view.descriptors() == runs && complete(&cache, true))
                .then(|| cache.clone())
        })
    }
}

#[cfg(test)]
mod tests;
