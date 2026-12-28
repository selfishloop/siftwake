//! Payload dictionaries for the runs maintenance writes (FDBLOG07).
//!
//! The database keeps one dictionary: every merge or rewrite output that gets
//! one uses the dictionary of the largest run that has one (`shared`), so
//! payloads already compressed with it are copied as they are and a document
//! is compressed with a dictionary once. Per-output dictionaries made merges
//! of two dictionary runs decode and compress one side again (50k: 1.4 times
//! per document). Without any, one is trained on the first bytes of documents
//! spread over all live slots. Small outputs get none: 64 KiB would cost more
//! than it saves.
use super::Run;
use crate::Result;
use crate::payload::{COMPRESS_MAX, Dict};
use std::sync::Arc;

/// Inputs (source bytes) below this get no dictionary (smaller in unit
/// tests, which write a few dozen documents).
const MIN_SOURCE: u64 = if cfg!(test) { 256 * 1024 } else { 4 << 20 };
/// Documents sampled, and bytes taken from each: at most 2 MiB for a moment,
/// once per database. Six times as much saves another 0.5%.
const SAMPLES: usize = 2048;
const SAMPLE_BYTES: usize = 1024;
/// Live slots tried after a sample position that is deleted or large.
const PROBE: usize = 16;
/// A sample smaller than this makes no dictionary.
const MIN_DICT: usize = 8 * 1024;

/// The database's dictionary: that of its largest run with one.
pub(super) fn shared(runs: &[Run]) -> Option<Arc<Dict>> {
    runs.iter()
        .filter_map(|r| r.index.dictionary().map(|d| (r.source.end, d)))
        .filter(|(_, d)| !d.outdated)
        .max_by_key(|(end, _)| *end)
        .map(|(_, d)| d.clone())
}

/// The dictionary of a run written from `inputs`, or `None`; `shared` is
/// the database's (`shared` over all runs when the job was planned).
pub(super) fn for_output(inputs: &[Run], shared: Option<Arc<Dict>>) -> Result<Option<Arc<Dict>>> {
    if inputs.iter().map(|r| r.source.end).sum::<u64>() < MIN_SOURCE {
        return Ok(None);
    }
    if shared.is_some() {
        return Ok(shared);
    }
    if let Some(inherited) = self::shared(inputs) {
        return Ok(Some(inherited));
    }
    let total: usize = inputs.iter().map(|r| r.index.len()).sum();
    let samples = SAMPLES.min(total);
    let (mut bytes, mut lengths) = (Vec::new(), Vec::new());
    for sample in 0..samples {
        let start = sample * total / samples;
        for at in start..(start + PROBE).min(total) {
            crate::engine::maintenance::check()?;
            let (run, slot) = locate(inputs, at);
            let index = &inputs[run].index;
            if index.deleted(slot) || index.stored_record(slot)?.0 as usize > COMPRESS_MAX {
                continue;
            }
            let stored = index.read_stored_payload(slot)?;
            let raw = crate::payload::inflated_with(&stored, index.dictionary().map(|d| &**d))?;
            let taken = &raw[..raw.len().min(SAMPLE_BYTES)];
            bytes.extend_from_slice(taken);
            lengths.push(taken.len());
            break;
        }
    }
    if bytes.len() < MIN_DICT {
        return Ok(None);
    }
    Ok(Some(Dict::trained(&bytes, &lengths)?.shared()))
}

/// The run and slot of position `at` over all inputs' slots.
fn locate(inputs: &[Run], mut at: usize) -> (usize, u32) {
    for (n, run) in inputs.iter().enumerate() {
        if at < run.index.len() {
            return (n, at as u32);
        }
        at -= run.index.len();
    }
    unreachable!("position beyond the inputs")
}
