use super::*;
use std::time::{Duration, Instant};

/// Result of a host-driven maintenance step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum MaintenanceStep {
    Idle = 0,
    Progressed = 1,
    Pending = 2,
}

/// Current publication and optional logical disk measurements.
pub struct ContentStats {
    pub document_count: usize,
    pub sequence: u64,
    pub generation: u64,
    pub run_count: usize,
    pub active_wal_bytes: u64,
    pub retained_bytes: Option<u64>,
    pub live_payload_bytes: Option<u64>,
    pub live_disk_bytes: Option<u64>,
    pub pinned_retired_bytes: Option<u64>,
    pub revision_state: u32,
    pub pending_revision_jobs: u32,
    pub cleanup_pending: bool,
    /// `Database::damaged_index_runs`.
    pub damaged_index_runs: usize,
}

impl Database {
    pub(super) fn visit_content_keys(
        &self,
        mut visit: impl FnMut(&Key) -> Result<()>,
    ) -> Result<()> {
        self.scan_visible(|key, _| visit(key))
    }

    fn scan_visible(&self, mut visit: impl FnMut(&Key, Option<u64>) -> Result<()>) -> Result<()> {
        self.healthy()?;
        self.ensure_sources()?;
        let mut shadow = self
            .shadow
            .iter()
            .map(std::borrow::Borrow::<Key>::borrow)
            .peekable();
        for row in MergeKeys::new(&self.runs)? {
            let (run, slot) = row?;
            let index = &self.runs[run].index;
            let key = index.key(slot)?;
            while let Some(delta) = shadow.next_if(|delta| *delta < &key) {
                if self.version(delta)?.is_some() {
                    visit(delta, None)?;
                }
            }
            if let Some(delta) = shadow.next_if(|delta| *delta == &key) {
                if self.version(delta)?.is_some() {
                    visit(delta, None)?;
                }
                continue;
            }
            let (bytes, _, _, deleted) = index.payload_binding(slot)?;
            if !deleted {
                visit(&key, Some(bytes.into()))?;
            }
        }
        for delta in shadow {
            if self.version(delta)?.is_some() {
                visit(delta, None)?;
            }
        }
        Ok(())
    }

    /// True when a prior write failed across an uncertain publication boundary.
    pub fn is_poisoned(&self) -> bool {
        self.poisoned
    }

    fn gc_state(&self) -> Result<(bool, BTreeSet<(Kind, u64)>)> {
        self.snapshot_context
            .as_ref()
            .map_or_else(|| Ok(Default::default()), |c| c.gc.content_state())
    }

    fn gc_pending(&self) -> Result<bool> {
        self.snapshot_context
            .as_ref()
            .map_or(Ok(false), |c| c.gc.content_pending())
    }

    fn host_maintenance_pending(&self) -> Result<bool> {
        if self.light_flush.is_some() || self.light_flush_can_start() {
            return Ok(true);
        }
        Ok(self.jobs().next().is_some()
            || self.merge_all.is_some()
            || self.large_merge_due()
            || self.background_revision.pending()
            || self.background_revision.cleanup_pending()
            || self.revision_can_start()
            || self.normal_compaction_range(false).is_some()
            || self.gc_pending()?
            || self.derived_pending()
            || self.scrub_pending()
            || self.check_running())
    }

    /// Run at most one maintenance step. Zero budget only probes for work.
    /// The budget is soft once an I/O or publication step starts.
    pub fn poll_maintenance(&mut self, budget: Duration) -> Result<MaintenanceStep> {
        self.healthy()?;
        let start = Instant::now();
        if budget.is_zero() {
            return Ok(if self.host_maintenance_pending()? {
                MaintenanceStep::Pending
            } else {
                MaintenanceStep::Idle
            });
        }
        let progressed = self.maintenance_tick()?;
        let pending = if progressed && start.elapsed() < budget {
            return Ok(MaintenanceStep::Progressed);
        } else {
            self.host_maintenance_pending()?
        };
        if !pending && !progressed {
            // A host that only polls may end without a close.
            self.save_masks(false);
        }
        Ok(if pending {
            MaintenanceStep::Pending
        } else if progressed {
            MaintenanceStep::Progressed
        } else {
            MaintenanceStep::Idle
        })
    }

    /// Cheap publication counters. Disk totals are absent until explicitly scanned.
    pub(crate) fn content_stats(&self) -> Result<ContentStats> {
        self.healthy()?;
        let pending = self.background_revision.pending();
        let cleanup = self.background_revision.cleanup_pending();
        let (revision_state, pending_revision_jobs) =
            if let Some(job) = self.job.as_ref().filter(|job| job.revision) {
                (if job.handle.is_finished() { 2 } else { 1 }, 1)
            } else if pending {
                (
                    if self.background_revision.running() {
                        1
                    } else {
                        2
                    },
                    1,
                )
            } else {
                (if cleanup { 3 } else { 0 }, 0)
            };
        Ok(ContentStats {
            document_count: self.count,
            sequence: self.sequence,
            generation: self.generation,
            run_count: self.runs.len(),
            active_wal_bytes: self.log.metadata()?.len(),
            retained_bytes: None,
            live_payload_bytes: None,
            live_disk_bytes: None,
            pinned_retired_bytes: None,
            revision_state,
            pending_revision_jobs,
            cleanup_pending: cleanup || self.gc_pending()?,
            damaged_index_runs: self.damaged_index_runs(),
        })
    }

    /// Scan payload lengths and owned file metadata. Disk byte fields become
    /// unknown when concurrent maintenance changes the sampled inventory.
    pub(crate) fn content_stats_detailed(&self) -> Result<ContentStats> {
        let mut stats = self.content_stats()?;
        let mut live_payload = self.delta_bytes as u64;
        self.scan_visible(|_, bytes| {
            live_payload += bytes.unwrap_or_default();
            Ok(())
        })?;
        stats.live_payload_bytes = Some(live_payload);
        let sources: BTreeSet<_> = self
            .runs
            .iter()
            .map(|run| (run.source.kind, run.source.id))
            .chain(std::iter::once((Kind::Legacy, self.active.id)))
            .collect();
        let (_, pins) = self.gc_state()?;
        let before = owned_file_sizes(&self.dir)?;
        let after = owned_file_sizes(&self.dir)?;
        let (_, current_pins) = self.gc_state()?;
        if let Some(before) = before.filter(|before| Some(before) == after.as_ref()) {
            let mut live_bytes = 0;
            let mut retired_bytes = 0;
            stats.retained_bytes = Some(before.values().sum());
            for (name, bytes) in before {
                if let Some((kind, id, suffix)) = crate::reclaim::owned(&name) {
                    let source = (kind, id);
                    match suffix {
                        "ready" if id == self.generation => live_bytes += bytes,
                        "ready" | "pending" => (),
                        _ if sources.contains(&source) => live_bytes += bytes,
                        _ if pins.contains(&source) => retired_bytes += bytes,
                        _ => (),
                    }
                }
            }
            stats.live_disk_bytes = Some(live_bytes);
            stats.pinned_retired_bytes = (pins == current_pins).then_some(retired_bytes);
        }
        Ok(stats)
    }
}

fn owned_file_sizes(dir: &Path) -> Result<Option<BTreeMap<String, u64>>> {
    let mut sizes = BTreeMap::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if crate::reclaim::owned(&name).is_none() && !crate::reclaim::temporary(&name) {
            continue;
        }
        let metadata = match entry.metadata() {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        if metadata.is_file() {
            sizes.insert(name, metadata.len());
        }
    }
    Ok(Some(sizes))
}
