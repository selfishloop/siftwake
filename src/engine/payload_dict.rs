//! Payload dictionaries for the runs maintenance writes (FDBLOG05).
//!
//! A merge or rewrite output keeps the dictionary of its largest input that
//! has one, so payloads already compressed with it are copied as they are.
//! Without one, a dictionary is sampled from the inputs: the first bytes
//! after the OFF1 head of documents spread over all live slots. Small outputs
//! get none: 64 KiB would cost more than it saves.
use super::Run;
use crate::Result;
use crate::payload::{COMPRESS_MAX, Dict};
use std::sync::Arc;

/// Inputs (source bytes) below this get no dictionary (smaller in unit
/// tests, which write a few dozen documents).
const MIN_SOURCE: u64 = if cfg!(test) { 256 * 1024 } else { 4 << 20 };
/// Documents sampled, and bytes taken from each after the OFF1 head.
const SAMPLES: usize = 64;
const SAMPLE_BYTES: usize = Dict::MAX / SAMPLES;
/// Live slots tried after a sample position that is deleted or large.
const PROBE: usize = 16;
/// A sample smaller than this makes no dictionary.
const MIN_DICT: usize = 8 * 1024;
const OFF1_HEAD: usize = 44;

/// The dictionary of a run written from `inputs`, or `None`.
pub(super) fn for_output(inputs: &[Run]) -> Result<Option<Arc<Dict>>> {
    if inputs.iter().map(|r| r.source.end).sum::<u64>() < MIN_SOURCE {
        return Ok(None);
    }
    let inherited = inputs
        .iter()
        .filter_map(|r| r.index.dictionary().map(|d| (r.source.end, d)))
        .max_by_key(|(end, _)| *end);
    if let Some((_, dict)) = inherited {
        return Ok(Some(dict.clone()));
    }
    let total: usize = inputs.iter().map(|r| r.index.len()).sum();
    let mut bytes = Vec::with_capacity(Dict::MAX);
    for sample in 0..SAMPLES {
        let start = sample * total / SAMPLES;
        for at in start..(start + PROBE).min(total) {
            crate::engine::maintenance::check()?;
            let (run, slot) = locate(inputs, at);
            let index = &inputs[run].index;
            if index.deleted(slot) || index.stored_record(slot)?.0 as usize > COMPRESS_MAX {
                continue;
            }
            let stored = index.read_stored_payload(slot)?;
            let raw = crate::payload::inflated_with(&stored, index.dictionary().map(|d| &**d))?;
            let end = raw.len().min(OFF1_HEAD + SAMPLE_BYTES);
            bytes.extend_from_slice(raw.get(OFF1_HEAD..end).unwrap_or_default());
            break;
        }
    }
    if bytes.len() < MIN_DICT {
        return Ok(None);
    }
    Ok(Some(Arc::new(Dict::new(bytes)?)))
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
