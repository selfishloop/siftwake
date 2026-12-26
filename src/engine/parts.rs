//! Commits too large for one run. Each full part of the batch becomes a run
//! of its own, unpublished; one manifest then publishes all of them, and that
//! publication is the commit. Until then nothing refers to the parts: after a
//! crash they stay until the next publication, after an error the commit
//! removes them.
//! While parts exist nothing else is published, so no cleanup pass sees them.
use super::*;

#[derive(Default)]
pub(super) struct Parts {
    runs: Vec<Run>,
    /// A merge of some of them, so that a large commit leaves as few runs as
    /// maintenance would.
    merging: Option<Job>,
    /// The first ID they use.
    first: Option<u64>,
}

impl Parts {
    pub(super) fn is_empty(&self) -> bool {
        self.runs.is_empty()
    }
    pub(super) fn begin(&mut self, next_id: u64) {
        self.first.get_or_insert(next_id);
    }
    pub(super) fn first(&self) -> Option<u64> {
        self.first
    }
    fn sources(&self) -> Vec<Source> {
        self.runs.iter().map(|r| r.source.clone()).collect()
    }
    /// The runs to publish, in order.
    pub(super) fn take(&mut self) -> Vec<Run> {
        std::mem::take(&mut self.runs)
    }
    /// No key is in two parts.
    fn check_keys(&self) -> Result<()> {
        if self.runs.len() < 2 {
            return Ok(());
        }
        let mut distinct = 0;
        for key in MergeKeys::new(&self.runs)? {
            key?;
            distinct += 1;
        }
        let keys: usize = self.runs.iter().map(|r| r.index.len()).sum();
        if distinct == keys {
            Ok(())
        } else {
            Err(duplicate())
        }
    }
}
impl Drop for Parts {
    /// The worker writes to files the caller is about to remove.
    fn drop(&mut self) {
        if let Some(job) = self.merging.take() {
            let _ = job.handle.join();
        }
    }
}

fn duplicate() -> Error {
    Error::Invalid("duplicate batch key".into())
}

impl Database {
    pub(super) fn add_part(&mut self, parts: &mut Parts, run: Run) -> Result<()> {
        parts.runs.push(run);
        let pending = |parts: &Parts| {
            mergeable(&parts.sources(), &BTreeSet::new(), self.large_merge) >= PENDING_RUN_LIMIT
        };
        let wait = pending(parts);
        self.take_merged(parts, wait)?;
        if parts.merging.is_none()
            && let Some((start, end)) =
                select_merge(&parts.sources(), true, &BTreeSet::new(), self.large_merge)
        {
            let inputs = parts.runs[start..end].to_vec();
            parts.merging = Some(self.spawn_merge_of(inputs, Lane::Large, None)?);
        }
        Ok(())
    }

    /// All parts are written: what is left to do before they are published.
    pub(super) fn finish_parts(&mut self, parts: &mut Parts) -> Result<()> {
        self.take_merged(parts, true)?;
        parts.check_keys()
    }

    fn take_merged(&mut self, parts: &mut Parts, wait: bool) -> Result<()> {
        let Some(job) = parts
            .merging
            .take_if(|job| wait || job.handle.is_finished())
        else {
            return Ok(());
        };
        let output = job
            .handle
            .join()
            .map_err(|_| Error::Invalid("compaction worker panicked".into()))??;
        let JobOutput::Replace(run, _) = output else {
            return Err(Error::Invalid("part merge without a run".into()));
        };
        // The merge kept the later one of two equal keys.
        if run.index.len() != job.inputs.iter().map(|s| s.keys).sum::<usize>() {
            return Err(duplicate());
        }
        let start = (parts.runs.iter())
            .position(|r| r.source == job.inputs[0])
            .ok_or_else(|| Error::Corrupt("part merge inputs changed".into()))?;
        // Closed before their files are removed.
        drop(
            parts
                .runs
                .splice(start..start + job.inputs.len(), [run])
                .collect::<Vec<_>>(),
        );
        self.discard_sources(&job.inputs);
        Ok(())
    }
}
