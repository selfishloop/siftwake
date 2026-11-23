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
