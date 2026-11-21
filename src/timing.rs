//! Opt-in wall-time diagnostics. Nested/worker spans overlap; never sum them
//! as elapsed time or treat them as CPU attribution. Normal builds omit this.
use std::collections::BTreeMap;
use std::sync::{Mutex, OnceLock};
use std::time::Instant;
pub mod maintenance;
pub mod mask;
pub mod request;

#[derive(Clone, Debug, Default, serde::Serialize)]
pub struct Counter {
    pub calls: u64,
    pub elapsed_ns: u64,
    pub before_drain_ns: u64,
    pub after_drain_ns: u64,
    pub started_before_drain: u64,
}
fn drain_boundary() -> &'static Mutex<Option<Instant>> {
    static BOUNDARY: OnceLock<Mutex<Option<Instant>>> = OnceLock::new();
    BOUNDARY.get_or_init(Mutex::default)
}
/// A single ingest/drain boundary for an isolated diagnostic process. Completed
/// spans may arrive in a later snapshot; their wall portions remain explicit.
pub fn mark_drain() {
    let mut boundary = drain_boundary().lock().expect("timing boundary poisoned");
    assert!(boundary.is_none(), "drain boundary already marked");
    *boundary = Some(Instant::now());
}
fn counters() -> &'static Mutex<BTreeMap<&'static str, Counter>> {
    static VALUES: OnceLock<Mutex<BTreeMap<&'static str, Counter>>> = OnceLock::new();
    VALUES.get_or_init(Mutex::default)
}
pub struct Span {
    name: &'static str,
    start: Option<Instant>,
}
fn disabled() -> bool {
    static DISABLED: OnceLock<bool> = OnceLock::new();
    *DISABLED.get_or_init(|| std::env::var_os("FDB_TIMING_DISABLED").is_some())
        && !request::active()
}
pub fn span(name: &'static str) -> Span {
    Span {
        name,
        start: (!disabled()).then(Instant::now),
    }
}
impl Drop for Span {
    fn drop(&mut self) {
        let Some(start) = self.start else {
            return;
        };
        let end = Instant::now();
        let elapsed = end.duration_since(start).as_nanos().min(u64::MAX as u128) as u64;
        if request::record(self.name, 1, elapsed) {
            return;
        }
        let boundary = *drain_boundary().lock().expect("timing boundary poisoned");
        let before = boundary.map_or(elapsed, |boundary| {
            boundary
                .min(end)
                .saturating_duration_since(start)
                .as_nanos()
                .min(u64::MAX as u128) as u64
        });
        let mut values = counters().lock().expect("timing mutex poisoned");
        let value = values.entry(self.name).or_default();
        value.calls = value.calls.saturating_add(1);
        value.elapsed_ns = value.elapsed_ns.saturating_add(elapsed);
        value.before_drain_ns = value.before_drain_ns.saturating_add(before);
        value.after_drain_ns = value.after_drain_ns.saturating_add(elapsed - before);
        value.started_before_drain += u64::from(boundary.is_none_or(|boundary| start < boundary));
    }
}
/// Call after workers finish for a complete phase. Taking a snapshot while a
/// span is active records that span only in the next snapshot.
pub fn take() -> BTreeMap<&'static str, Counter> {
    std::mem::take(&mut *counters().lock().expect("timing mutex poisoned"))
}

/// Add one call with an elapsed time measured elsewhere.
#[cfg(feature = "experimental-word-dictionary")]
pub(crate) fn add_us(name: &'static str, us: u64) {
    if disabled() {
        return;
    }
    let mut values = counters().lock().expect("timing mutex poisoned");
    let value = values.entry(name).or_default();
    value.calls = value.calls.saturating_add(1);
    value.elapsed_ns = value.elapsed_ns.saturating_add(us.saturating_mul(1000));
}

pub(crate) fn count(name: &'static str, calls: usize) {
    if disabled() {
        return;
    }
    if request::record(name, calls as u64, 0) {
        return;
    }
    let mut values = counters().lock().expect("timing mutex poisoned");
    let value = values.entry(name).or_default();
    value.calls = value.calls.saturating_add(calls as u64);
}

/// Sparse samples of the existing per-document gram loop. These are wall time
/// samples, not CPU attribution or an extrapolated whole-loop duration.
#[cfg(feature = "bounded-engine")]
#[derive(Default)]
pub(crate) struct GramInsertWork {
    pub grams: u64,
    pub samples: u64,
    pub lookup_ns: u64,
    pub insert_ns: u64,
    pub tiny: u64,
    pub sparse: u64,
    pub dense: u64,
    pub missing: u64,
    pub append: u64,
}
#[cfg(feature = "bounded-engine")]
impl Drop for GramInsertWork {
    fn drop(&mut self) {
        let mut values = counters().lock().expect("timing mutex poisoned");
        for (name, calls, elapsed_ns) in [
            ("index.gram_insert_inputs", self.grams, 0),
            ("index.sample_gram_lookup", self.samples, self.lookup_ns),
            (
                "index.sample_posting_insert",
                self.samples - self.missing,
                self.insert_ns,
            ),
            ("index.sample_posting_tiny", self.tiny, 0),
            ("index.sample_posting_sparse", self.sparse, 0),
            ("index.sample_posting_dense", self.dense, 0),
            ("index.sample_posting_missing", self.missing, 0),
            ("index.sample_posting_append", self.append, 0),
        ] {
            let value = values.entry(name).or_default();
            value.calls = value.calls.saturating_add(calls);
            value.elapsed_ns = value.elapsed_ns.saturating_add(elapsed_ns);
        }
    }
}

/// One aggregate publication per long-text extraction, never per scalar.
#[cfg(feature = "bounded-engine")]
#[derive(Default)]
pub(crate) struct GramWork {
    pub windows: u64,
    pub hits: u64,
    pub distinct: u64,
    pub tree_probes: u64,
}
#[cfg(feature = "bounded-engine")]
impl Drop for GramWork {
    fn drop(&mut self) {
        let mut values = counters().lock().expect("timing mutex poisoned");
        for (name, calls) in [
            ("index.gram_windows", self.windows),
            ("index.gram_cache_hits", self.hits),
            ("index.gram_cache_misses", self.windows - self.hits),
            ("index.gram_tree_probes", self.tree_probes),
            ("index.distinct_grams", self.distinct),
        ] {
            let value = values.entry(name).or_default();
            value.calls = value.calls.saturating_add(calls);
        }
    }
}

/// Per-segment query totals, published once to avoid a mutex per candidate.
#[derive(Default)]
pub(crate) struct PayloadReads {
    pub requests: u64,
    pub hits: u64,
    pub read_bytes: u64,
    pub requested_bytes: u64,
    previous_end: Option<u64>,
    ranges: u64,
    neighbor: u64,
    gap_le_4k: u64,
    gap_le_64k: u64,
    gap_far_or_reverse: u64,
    positive_gap_bytes: u64,
}
impl PayloadReads {
    pub fn observe(&mut self, offset: u64, len: u64) {
        if !request::active() {
            return;
        }
        self.ranges += 1;
        if let Some(end) = self.previous_end {
            match offset.checked_sub(end) {
                Some(gap) => {
                    self.positive_gap_bytes = self.positive_gap_bytes.saturating_add(gap);
                    if gap <= 42 {
                        self.neighbor += 1;
                    } else if gap <= 4096 {
                        self.gap_le_4k += 1;
                    } else if gap <= 65536 {
                        self.gap_le_64k += 1;
                    } else {
                        self.gap_far_or_reverse += 1;
                    }
                }
                None => self.gap_far_or_reverse += 1,
            }
        }
        self.previous_end = offset.checked_add(len);
    }
}
#[cfg(test)]
mod payload_diagnostic_tests {
    use super::*;
    #[test]
    fn request_range_histogram_counts_gaps_once_without_payload_storage() {
        let request = request::Request::new();
        let mut reads = PayloadReads::default();
        for (offset, len) in [(100, 100), (205, 10), (300, 10), (10000, 10), (0, 10)] {
            reads.observe(offset, len);
        }
        assert_eq!(reads.ranges, 5);
        assert_eq!(reads.neighbor, 1);
        assert_eq!(reads.gap_le_4k, 1);
        assert_eq!(reads.gap_le_64k, 1);
        assert_eq!(reads.gap_far_or_reverse, 1);
        assert_eq!(reads.positive_gap_bytes, 9780);
        drop(reads);
        let work = QueryWork {
            candidates: 7,
            ..QueryWork::default()
        };
        drop(work);
        let sample = request.finish();
        assert_eq!(sample.counters["query.payload_ranges"].calls, 5);
        assert_eq!(sample.counters["query.payload_candidates"].calls, 7);
    }
}
impl Drop for PayloadReads {
    fn drop(&mut self) {
        let mut values = counters().lock().expect("timing mutex poisoned");
        for (name, count) in [
            ("query.payload_read_requests", self.requests),
            ("query.payload_window_hits", self.hits),
            ("query.payload_read_bytes", self.read_bytes),
            ("query.payload_requested_bytes", self.requested_bytes),
            ("query.payload_ranges", self.ranges),
            ("query.payload_neighbor_le42", self.neighbor),
            ("query.payload_gap_le4k", self.gap_le_4k),
            ("query.payload_gap_le64k", self.gap_le_64k),
            ("query.payload_gap_far_reverse", self.gap_far_or_reverse),
            ("query.payload_gap_bytes", self.positive_gap_bytes),
        ] {
            if request::record(name, count, 0) {
                continue;
            }
            let value = values.entry(name).or_default();
            value.calls = value.calls.saturating_add(count);
        }
    }
}

#[derive(Default)]
pub(crate) struct QueryWork {
    pub seed_ids: u64,
    pub hidden_skipped: u64,
    pub deleted_skipped: u64,
    pub cached_hidden_skipped: u64,
    pub visible: u64,
    pub covered: u64,
    pub candidates: u64,
    pub accepted: u64,
    pub intersection_ns: u64,
}
impl Drop for QueryWork {
    fn drop(&mut self) {
        let mut values = counters().lock().expect("timing mutex poisoned");
        for (name, calls, elapsed_ns) in [
            ("query.seed_ids", self.seed_ids, 0),
            ("query.hidden_skipped", self.hidden_skipped, 0),
            ("query.deleted_skipped", self.deleted_skipped, 0),
            ("query.cached_hidden_skipped", self.cached_hidden_skipped, 0),
            ("query.visible_seed_ids", self.visible, 0),
            ("query.covered_candidates", self.covered, 0),
            ("query.payload_candidates", self.candidates, 0),
            ("query.accepted_ids", self.accepted, 0),
            (
                "query.posting_intersection",
                self.visible,
                self.intersection_ns,
            ),
        ] {
            if request::record(name, calls, elapsed_ns) {
                continue;
            }
            let value = values.entry(name).or_default();
            value.calls = value.calls.saturating_add(calls);
            value.elapsed_ns = value.elapsed_ns.saturating_add(elapsed_ns);
        }
    }
}
