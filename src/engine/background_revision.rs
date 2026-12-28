//! Prepare one revision rewrite off the writer. Only the writer publishes it.
use super::*;
use std::sync::OnceLock;

#[derive(Default)]
pub(super) struct State {
    job: Option<Pending>,
    examined: Option<Vec<Source>>,
    pub(super) collect: bool,
    /// A run with as much stale content as is worth a rewrite, but larger than
    /// a revision takes: left to an automatic large merge.
    pub(super) oversized: Option<u64>,
    /// `revisions::RECORDS` when not set; tests make it small.
    pub(super) records: Option<usize>,
    /// Collections in a row that met a file in use, and when the next is due.
    refused: (u32, Option<std::time::Instant>),
}

struct Pending {
    base: Vec<Source>,
    /// The runs of `base` it rewrites, once chosen.
    planned: Arc<OnceLock<std::ops::Range<usize>>>,
    oversized: Arc<OnceLock<u64>>,
    id: u64,
    control: Arc<maintenance::Control>,
    handle: JoinHandle<Result<Option<Prepared>>>,
}

struct Prepared {
    range: std::ops::Range<usize>,
    output: JobOutput,
}

impl State {
    pub(super) fn cleanup_pending(&self) -> bool {
        self.collect
    }

    pub(super) fn pending(&self) -> bool {
        self.job.is_some()
    }

    /// Runs the pending revision reads; its output replaces them.
    pub(super) fn base(&self) -> &[Source] {
        self.job.as_ref().map_or(&[], |job| &job.base)
    }

    /// Runs a merge would take away from the pending revision: the ones it
    /// rewrites, all it was given until it has chosen.
    pub(super) fn inputs(&self) -> &[Source] {
        let Some(job) = &self.job else { return &[] };
        job.planned
            .get()
            .map_or(&job.base[..], |range| &job.base[range.clone()])
    }

    pub(super) fn running(&self) -> bool {
        self.job
            .as_ref()
            .is_some_and(|job| !job.handle.is_finished())
    }

    pub(super) fn cancel(&self) {
        if let Some(job) = &self.job {
            job.control.cancel();
        }
    }

    pub(super) fn finish_on_close(&mut self) {
        if let Some(job) = self.job.take() {
            let _ = job.handle.join();
        }
    }

    pub(super) fn protect(&self, live: &mut BTreeSet<(Kind, u64)>) {
        if let Some(job) = &self.job {
            live.insert((Kind::Run, job.id));
            live.extend(job.base.iter().map(|source| (source.kind, source.id)));
        }
    }
}

fn prefix_matches(runs: &[Run], base: &[Source]) -> bool {
    runs.len() >= base.len()
        && runs
            .iter()
            .zip(base)
            .all(|(run, source)| &run.source == source)
}

impl Database {
    pub(super) fn revision_can_start(&self) -> bool {
        let state = &self.background_revision;
        self.revision_reclamation
            && self.revision_responsive
            && self.job.is_none()
            && self.merge_all.is_none()
            && !state.pending()
            && !self.runs.is_empty()
            && self.damaged_runs.is_empty()
            && !state.examined.as_ref().is_some_and(|base| {
                base.len() == self.runs.len() && prefix_matches(&self.runs, base)
            })
    }

    pub(super) fn schedule_background_revision(&mut self) -> Result<bool> {
        if !self.revision_can_start() {
            return Ok(false);
        }

        let base = self.descriptors();
        let runs = self.runs.clone();
        let dir = self.dir.clone();
        let id = self.allocate()?;
        let control = Arc::new(maintenance::Control::new(self.maintenance_activity.clone()));
        let worker_control = control.clone();
        let dictionary = !self.derived.disabled;
        let order = self.writer_order();
        let planned = Arc::new(OnceLock::new());
        let chosen = planned.clone();
        let oversized = Arc::new(OnceLock::new());
        let found = oversized.clone();
        let records = self.background_revision.records;
        let records = records.unwrap_or(revisions::RECORDS);
        let handle = std::thread::Builder::new()
            .name("fdb-revision".into())
            .spawn(move || {
                let _memory = crate::heap::GiveBack;
                super::enter_lane(super::Lane::Large);
                let _scope = maintenance::Scope::enter(Some(worker_control.clone()));
                #[cfg(test)]
                test_jobs::wait_revision(&dir);
                let (plan, oversized) = revisions::plan(&runs, true, records)?;
                if let Some(n) = oversized {
                    let _ = found.set(runs[n].source.id);
                }
                let Some(plan) = plan else {
                    return Ok(None);
                };
                let range = plan.start..plan.end;
                let _ = chosen.set(range.clone());
                let output = revisions::rewrite(
                    &dir,
                    &runs[range.clone()],
                    super::payload_dict::shared(&runs),
                    plan,
                    revisions::Output {
                        id,
                        responsive: true,
                        dictionary,
                        order,
                    },
                    Some(worker_control),
                )?;
                Ok(Some(Prepared { range, output }))
            })?;
        self.background_revision.job = Some(Pending {
            base,
            planned,
            oversized,
            id,
            control,
            handle,
        });
        Ok(true)
    }

    pub(super) fn finish_background_revision(&mut self, wait: bool) -> Result<bool> {
        let state = &mut self.background_revision;
        if !state
            .job
            .as_ref()
            .is_some_and(|job| wait || job.handle.is_finished())
        {
            return Ok(false);
        }
        let job = state.job.take().unwrap();
        let prepared = job
            .handle
            .join()
            .map_err(|_| Error::Invalid("revision worker panicked".into()))
            .and_then(|prepared| prepared);
        if job.control.is_cancelled() {
            state.collect = true;
            return Ok(false);
        }
        state.oversized = job.oversized.get().copied();
        let prepared = match prepared {
            Ok(prepared) => prepared,
            Err(e) => {
                self.discard_unpublished(job.id..job.id + 1);
                return self.without_damaged(Err(e), &job.base);
            }
        };
        let Some(prepared) = prepared else {
            self.background_revision.examined = Some(job.base);
            return Ok(false);
        };
        self.background_revision.collect = true;
        // Commits and merges of other runs since the capture change nothing for
        // the rewritten ones: what was hidden there stays hidden, and older
        // runs gain no keys. Under a steady write load there always are some.
        let inputs = &job.base[prepared.range];
        let there =
            (self.runs.windows(inputs.len())).any(|runs| runs.iter().map(|r| &r.source).eq(inputs));
        let merging = self
            .jobs()
            .any(|m| m.inputs.iter().any(|s| inputs.contains(s)));
        if !there || merging {
            return Ok(false);
        }
        let result = self.install_output(inputs, prepared.output, false);
        if result.is_err() {
            self.discard_unpublished(job.id..job.id + 1);
        }
        result
    }

    pub(super) fn collect_background_revision(&mut self) -> Result<bool> {
        if !self.background_revision.collect {
            return Ok(false);
        }
        let (refused, due) = self.background_revision.refused;
        if due.is_some_and(|due| std::time::Instant::now() < due) {
            return Ok(false);
        }
        self.syncers.closed();
        match self.collect_obsolete() {
            // Again after 10 ms, 20 ms and so on, 2.5 s in all; then what
            // is left waits for the next publication.
            Err(e) if crate::reclaim::in_use(&e) && refused < 8 => {
                let wait = std::time::Duration::from_millis(10 << refused);
                self.background_revision.refused =
                    (refused + 1, Some(std::time::Instant::now() + wait));
                return Ok(false);
            }
            Err(e) if !crate::reclaim::in_use(&e) => return Err(e),
            _ => {}
        }
        self.background_revision.refused = (0, None);
        self.background_revision.collect = false;
        Ok(true)
    }
}

#[cfg(test)]
mod tests;
