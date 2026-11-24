//! Diagnostic search entry points for measurements and tests. They expose
//! execution settings and internal read paths that `search` chooses by
//! itself. Every method returns key-order pages with the same matching and
//! visibility as `search`; a query with `Sort::Field` is `Invalid`.
//!
//! ```ignore
//! use siftwake::diag::DiagnosticSearch;
//! let page = db.search_with_execution(&query, execution)?;
//! ```
#[cfg(feature = "bounded-engine")]
use crate::{CancelToken, SearchExecution};
use crate::{Database, Error, Page, Query, Result, Snapshot, Sort};

fn key_order(q: &Query) -> Result<()> {
    match q.sort {
        Sort::Key => Ok(()),
        Sort::Field { .. } => Err(Error::Invalid("diagnostic search is key order only".into())),
    }
}

pub trait DiagnosticSearch {
    /// Key order, exact count, with explicit execution settings.
    #[cfg(feature = "bounded-engine")]
    fn search_with_execution(&self, q: &Query, e: SearchExecution) -> Result<Page>;
    /// `search_with_execution` that stops at the token's cancellation.
    #[cfg(feature = "bounded-engine")]
    fn search_exact_cancellable(
        &self,
        q: &Query,
        e: SearchExecution,
        token: &CancelToken,
    ) -> Result<Page>;
    /// Key-order first page (offset 0, limit 1..200, `Count::Fast`) with
    /// explicit execution settings; serial unless `e` asks for workers.
    #[cfg(feature = "bounded-engine")]
    fn search_first_with_execution(&self, q: &Query, e: SearchExecution) -> Result<Page>;
    /// `search_first_with_execution` that stops at the token's cancellation.
    #[cfg(feature = "bounded-engine")]
    fn search_first_cancellable(
        &self,
        q: &Query,
        e: SearchExecution,
        token: &CancelToken,
    ) -> Result<Page>;
    /// Exact key-order search into a caller-owned page, reusing eligible
    /// result text buffers. Old results are consumed even on error; an error
    /// leaves an empty page.
    #[cfg(feature = "bounded-engine")]
    fn search_into(&self, q: &Query, page: &mut Page) -> Result<()>;
    /// Exact key-order search with run/slot hydration.
    #[cfg(feature = "direct-slot")]
    fn search_direct_slots(&self, q: &Query) -> Result<Page>;
    /// Exact key-order search with grouped payload reads.
    #[cfg(feature = "grouped-read")]
    fn search_grouped_slots(&self, q: &Query) -> Result<Page>;
}

impl DiagnosticSearch for Database {
    #[cfg(feature = "bounded-engine")]
    fn search_with_execution(&self, q: &Query, e: SearchExecution) -> Result<Page> {
        key_order(q)?;
        self.exact_with_execution(q, e, None)
    }
    #[cfg(feature = "bounded-engine")]
    fn search_exact_cancellable(
        &self,
        q: &Query,
        e: SearchExecution,
        token: &CancelToken,
    ) -> Result<Page> {
        key_order(q)?;
        self.exact_with_execution(q, e, Some(token))
    }
    #[cfg(feature = "bounded-engine")]
    fn search_first_with_execution(&self, q: &Query, e: SearchExecution) -> Result<Page> {
        key_order(q)?;
        self.first_with_execution(q, e)
    }
    #[cfg(feature = "bounded-engine")]
    fn search_first_cancellable(
        &self,
        q: &Query,
        e: SearchExecution,
        token: &CancelToken,
    ) -> Result<Page> {
        key_order(q)?;
        self.first_cancellable(q, e, token)
    }
    #[cfg(feature = "bounded-engine")]
    fn search_into(&self, q: &Query, page: &mut Page) -> Result<()> {
        if let Err(e) = key_order(q) {
            *page = Page::default();
            return Err(e);
        }
        self.search_into_page(q, page)
    }
    #[cfg(feature = "direct-slot")]
    fn search_direct_slots(&self, q: &Query) -> Result<Page> {
        key_order(q)?;
        self.direct_slots_page(q)
    }
    #[cfg(feature = "grouped-read")]
    fn search_grouped_slots(&self, q: &Query) -> Result<Page> {
        key_order(q)?;
        self.grouped_slots_page(q)
    }
}

impl DiagnosticSearch for Snapshot {
    #[cfg(feature = "bounded-engine")]
    fn search_with_execution(&self, q: &Query, e: SearchExecution) -> Result<Page> {
        self.view().search_with_execution(q, e)
    }
    #[cfg(feature = "bounded-engine")]
    fn search_exact_cancellable(
        &self,
        q: &Query,
        e: SearchExecution,
        token: &CancelToken,
    ) -> Result<Page> {
        self.view().search_exact_cancellable(q, e, token)
    }
    #[cfg(feature = "bounded-engine")]
    fn search_first_with_execution(&self, q: &Query, e: SearchExecution) -> Result<Page> {
        self.view().search_first_with_execution(q, e)
    }
    #[cfg(feature = "bounded-engine")]
    fn search_first_cancellable(
        &self,
        q: &Query,
        e: SearchExecution,
        token: &CancelToken,
    ) -> Result<Page> {
        self.view().search_first_cancellable(q, e, token)
    }
    #[cfg(feature = "bounded-engine")]
    fn search_into(&self, q: &Query, page: &mut Page) -> Result<()> {
        self.view().search_into(q, page)
    }
    #[cfg(feature = "direct-slot")]
    fn search_direct_slots(&self, q: &Query) -> Result<Page> {
        self.view().search_direct_slots(q)
    }
    #[cfg(feature = "grouped-read")]
    fn search_grouped_slots(&self, q: &Query) -> Result<Page> {
        self.view().search_grouped_slots(q)
    }
}

/// Snapshot reads that also report how long they waited on the writer.
pub trait DiagnosticSnapshot {
    /// Exact key-order search on the snapshot with its writer waits.
    fn search_with_waits(&self, q: &Query) -> Result<(Page, crate::SnapshotReadWait)>;
}

impl DiagnosticSnapshot for Snapshot {
    fn search_with_waits(&self, q: &Query) -> Result<(Page, crate::SnapshotReadWait)> {
        key_order(q)?;
        self.search_with_waits_page(q)
    }
}

/// Maintenance steps that `poll_maintenance` and `maintain_idle` combine.
/// For tests and measurements; applications do not need them.
pub trait DiagnosticMaintenance {
    /// Flush, then schedule at most one bounded merge; does not wait.
    fn compact(&mut self) -> Result<crate::Stats>;
    fn start_compaction(&mut self) -> Result<bool>;
    fn poll_compaction(&mut self) -> Result<bool>;
    fn wait_for_compaction(&mut self) -> Result<bool>;
    /// Full integrity check, then removal of obsolete engine-owned files.
    fn reclaim_obsolete(&mut self) -> Result<crate::ReclaimStats>;
    fn start_revision_reclamation(&mut self) -> Result<bool>;
    fn revision_reclamation_running(&self) -> bool;
    /// Write missing word dictionaries now; used after the next open.
    #[cfg(feature = "word-dictionary")]
    fn prepare_word_indexes(&mut self) -> Result<crate::WordIndexReport>;
    fn prepare_open_checks(&self) -> Result<()>;
    fn prepare_record_reads(&self) -> Result<()>;
    #[cfg(feature = "bounded-engine")]
    fn repack_index_cache(self, layout: crate::IndexCacheLayout) -> Result<()>
    where
        Self: Sized;
    /// One maintenance step without a budget; true when it made progress.
    fn maintenance_tick(&mut self) -> Result<bool>;
}

impl DiagnosticMaintenance for Database {
    fn compact(&mut self) -> Result<crate::Stats> {
        Database::compact(self)
    }
    fn start_compaction(&mut self) -> Result<bool> {
        Database::start_compaction(self)
    }
    fn poll_compaction(&mut self) -> Result<bool> {
        Database::poll_compaction(self)
    }
    fn wait_for_compaction(&mut self) -> Result<bool> {
        Database::wait_for_compaction(self)
    }
    fn reclaim_obsolete(&mut self) -> Result<crate::ReclaimStats> {
        Database::reclaim_obsolete(self)
    }
    fn start_revision_reclamation(&mut self) -> Result<bool> {
        Database::start_revision_reclamation(self)
    }
    fn revision_reclamation_running(&self) -> bool {
        Database::revision_reclamation_running(self)
    }
    #[cfg(feature = "word-dictionary")]
    fn prepare_word_indexes(&mut self) -> Result<crate::WordIndexReport> {
        Database::prepare_word_indexes(self)
    }
    fn prepare_open_checks(&self) -> Result<()> {
        Database::prepare_open_checks(self)
    }
    fn prepare_record_reads(&self) -> Result<()> {
        Database::prepare_record_reads(self)
    }
    #[cfg(feature = "bounded-engine")]
    fn repack_index_cache(self, layout: crate::IndexCacheLayout) -> Result<()> {
        Database::repack_index_cache(self, layout)
    }
    fn maintenance_tick(&mut self) -> Result<bool> {
        Database::maintenance_tick(self)
    }
}

/// Settings changed during a session. Applications set them once in
/// `Options`; tests and measurements switch them on an open handle.
pub trait DiagnosticSettings {
    #[cfg(feature = "word-dictionary")]
    fn set_derived_indexes(&mut self, enabled: bool);
    fn set_revision_reclamation(&mut self, enabled: bool);
    #[cfg(feature = "bounded-engine")]
    fn set_streamed_wal_layer(&mut self, enabled: bool) -> Result<()>;
    #[cfg(feature = "experimental-wal-sync-control")]
    fn set_wal_sync(&mut self, enabled: bool) -> Result<()>;
    fn set_query_visibility_pruning(&mut self, enabled: bool);
    fn set_revision_maintenance_responsive(&mut self, responsive: bool);
}

impl DiagnosticSettings for Database {
    #[cfg(feature = "word-dictionary")]
    fn set_derived_indexes(&mut self, enabled: bool) {
        Database::set_derived_indexes(self, enabled)
    }
    fn set_revision_reclamation(&mut self, enabled: bool) {
        Database::set_revision_reclamation(self, enabled)
    }
    #[cfg(feature = "bounded-engine")]
    fn set_streamed_wal_layer(&mut self, enabled: bool) -> Result<()> {
        Database::set_streamed_wal_layer(self, enabled)
    }
    #[cfg(feature = "experimental-wal-sync-control")]
    fn set_wal_sync(&mut self, enabled: bool) -> Result<()> {
        Database::set_wal_sync(self, enabled)
    }
    fn set_query_visibility_pruning(&mut self, enabled: bool) {
        Database::set_query_visibility_pruning(self, enabled)
    }
    fn set_revision_maintenance_responsive(&mut self, responsive: bool) {
        Database::set_revision_maintenance_responsive(self, responsive)
    }
}

/// Internal state for measurements: layouts, liveness, profiles, counters.
pub trait DiagnosticInfo {
    fn segment_liveness(&self) -> Result<Vec<crate::SegmentLiveness>>;
    fn index_memory_layout(&self) -> Result<Vec<crate::IndexMemoryLayout>>;
    fn pending_source_checks(&self) -> Result<usize>;
    /// Cheap publication counters (the C ABI stats).
    fn content_stats(&self) -> Result<crate::ContentStats>;
    /// Publication counters with logical disk totals (scans the folder).
    fn content_stats_detailed(&self) -> Result<crate::ContentStats>;
    fn snapshot_publication_stats(&self) -> Option<crate::SnapshotPublication>;
    #[cfg(feature = "bounded-engine")]
    fn start_write_profile(&mut self, capacity: usize) -> Result<()>;
    #[cfg(feature = "bounded-engine")]
    fn take_write_profile(&mut self) -> Option<crate::WriteTrace>;
    #[cfg(feature = "diagnostic-timing")]
    fn diagnostic_run_owners(&self) -> Vec<(u64, Option<u64>)>;
    #[cfg(all(feature = "diagnostic-timing", feature = "bounded-engine"))]
    fn diagnostic_mask_pair(&mut self, keys: &[crate::Key]) -> Result<crate::timing::mask::Sample>;
    #[cfg(feature = "experimental-rkyv-payload")]
    fn attach_payload_benchmark(
        &mut self,
        path: impl AsRef<std::path::Path>,
        codec: crate::rkyv_payload::bench::Codec,
    ) -> Result<u64>;
}

impl DiagnosticInfo for Database {
    fn segment_liveness(&self) -> Result<Vec<crate::SegmentLiveness>> {
        Database::segment_liveness(self)
    }
    fn index_memory_layout(&self) -> Result<Vec<crate::IndexMemoryLayout>> {
        Database::index_memory_layout(self)
    }
    fn pending_source_checks(&self) -> Result<usize> {
        Database::pending_source_checks(self)
    }
    fn content_stats(&self) -> Result<crate::ContentStats> {
        Database::content_stats(self)
    }
    fn content_stats_detailed(&self) -> Result<crate::ContentStats> {
        Database::content_stats_detailed(self)
    }
    fn snapshot_publication_stats(&self) -> Option<crate::SnapshotPublication> {
        Database::snapshot_publication_stats(self)
    }
    #[cfg(feature = "bounded-engine")]
    fn start_write_profile(&mut self, capacity: usize) -> Result<()> {
        Database::start_write_profile(self, capacity)
    }
    #[cfg(feature = "bounded-engine")]
    fn take_write_profile(&mut self) -> Option<crate::WriteTrace> {
        Database::take_write_profile(self)
    }
    #[cfg(feature = "diagnostic-timing")]
    fn diagnostic_run_owners(&self) -> Vec<(u64, Option<u64>)> {
        Database::diagnostic_run_owners(self)
    }
    #[cfg(all(feature = "diagnostic-timing", feature = "bounded-engine"))]
    fn diagnostic_mask_pair(&mut self, keys: &[crate::Key]) -> Result<crate::timing::mask::Sample> {
        Database::diagnostic_mask_pair(self, keys)
    }
    #[cfg(feature = "experimental-rkyv-payload")]
    fn attach_payload_benchmark(
        &mut self,
        path: impl AsRef<std::path::Path>,
        codec: crate::rkyv_payload::bench::Codec,
    ) -> Result<u64> {
        Database::attach_payload_benchmark(self, path, codec)
    }
}

/// Snapshot reader counters for measurements.
pub trait DiagnosticReader {
    fn publication_stats(&self) -> crate::SnapshotPublication;
    /// `acquire` with its admission wait.
    fn acquire_timed(&self) -> Result<(Snapshot, crate::SnapshotAdmission)>;
}

impl DiagnosticReader for crate::SnapshotReader {
    fn publication_stats(&self) -> crate::SnapshotPublication {
        crate::SnapshotReader::publication_stats(self)
    }
    fn acquire_timed(&self) -> Result<(Snapshot, crate::SnapshotAdmission)> {
        crate::SnapshotReader::acquire_timed(self)
    }
}

/// The owned batch commit path, for measurements comparing it with the
/// default streamed path of `Database::commit`.
pub trait DiagnosticWrite {
    fn commit_owned(&mut self, mutations: Vec<crate::Mutation>) -> Result<u64>;
}

impl DiagnosticWrite for Database {
    fn commit_owned(&mut self, mutations: Vec<crate::Mutation>) -> Result<u64> {
        Database::commit_owned(self, mutations)
    }
}

/// Estimated index-builder bytes for one document, as the streamed commit
/// admission counts them (the large-document measurement uses it).
#[cfg(feature = "bounded-engine")]
pub fn builder_cost(document: &crate::Document) -> Result<usize> {
    let mut index = crate::index::Index::default();
    index.add_builder(&crate::StoredDocument {
        document: document.clone(),
        version: 1,
    })?;
    Ok(index.builder_memory_bytes())
}
