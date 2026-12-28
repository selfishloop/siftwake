//! Merges beyond `LARGE_MERGE`: of every run when the host asks for it, and of
//! full runs by itself.
//!
//! The usual automatic merges stop at `LARGE_MERGE`, so that no document is
//! rewritten again and again, and a large database keeps many runs. Searches
//! visit each of them. Once `FULL_RUNS` full ones have come together,
//! maintenance merges them, one group at a time. The output is too large for
//! another such group, so a document is written about once more.
//!
//! When the host asks, neighbours are merged in one pass into runs of up to
//! `MergeSize` below, without the versions and deletions nothing needs.
use super::*;

/// Largest output, in live documents: document lengths of larger runs do not
/// stay in memory (`LENGTHS_KEPT`), and their relevance searches slow down.
const LARGEST: MergeSize = MergeSize {
    keys: 1 << 20,
    bytes: 1024 * 1024 * 1024,
};

/// Full runs one automatic large merge takes at least.
const FULL_RUNS: usize = 8;

/// A merge of all runs the host asked for, until no group is left; or one
/// group that maintenance chose.
pub(super) struct Request {
    automatic: bool,
    /// Runs of later commits stay out: writes could prolong it for ever.
    through: u64,
    /// The newest run done with; the next group begins behind it.
    done: Option<u64>,
    size: MergeSize,
}

#[derive(Default)]
pub(super) struct Automatic {
    enabled: bool,
    /// The runs the step under way merges, and the ID of its output.
    step: Option<(u64, Vec<u64>)>,
    /// Runs a step could not merge: it failed, or the disk has no room for the
    /// output. The same runs are not tried again and again.
    given_up: Option<Vec<u64>>,
    #[cfg(test)]
    free: Option<u64>,
}
impl Automatic {
    pub(super) fn new(enabled: bool) -> Self {
        Self {
            enabled,
            ..Self::default()
        }
    }
    pub(super) fn retry(&mut self) {
        self.given_up = None;
    }
}

/// The oldest neighbours with `FULL_RUNS` full runs among them that fit in
/// one, as many as do. `full`: the limit of the usual merges.
fn select_full(
    sources: &[Source],
    blocked: &BTreeSet<u64>,
    full: MergeSize,
    size: MergeSize,
) -> Option<std::ops::Range<usize>> {
    let is_full = |s: &Source| s.keys > full.keys / 2 || s.end > full.bytes / 2;
    for start in 0..sources.len() {
        if !is_full(&sources[start]) {
            continue;
        }
        let (mut keys, mut bytes, mut largest, mut count) = (0usize, 0u64, 0u64, 0);
        let mut best = None;
        for (at, source) in sources.iter().enumerate().skip(start) {
            keys = keys.saturating_add(source.keys);
            bytes = bytes.saturating_add(source.end);
            if blocked.contains(&source.id) || keys > size.keys || bytes > size.bytes {
                break;
            }
            largest = largest.max(source.end);
            if is_full(source) {
                count += 1;
                // None larger than the others together, as in `select_group`.
                if count >= FULL_RUNS && largest <= bytes - largest {
                    best = Some(start..at + 1);
                }
            }
        }
        if best.is_some() {
            return best;
        }
    }
    None
}

impl Database {
    /// The runs maintenance would merge into a large one now.
    fn large_merge_range(&self) -> Option<std::ops::Range<usize>> {
        if !self.large_merges.enabled {
            return None;
        }
        let blocked = self.unmergeable();
        let runs = self.descriptors();
        let given_up = self.large_merges.given_up.as_deref();
        let new = |range: &std::ops::Range<usize>| {
            let ids = runs[range.clone()].iter().map(|run| run.id);
            !given_up.is_some_and(|old| ids.eq(old.iter().copied()))
        };
        let stale = self.background_revision.oversized.and_then(|id| {
            let at = runs.iter().position(|run| run.id == id)?;
            (!blocked.contains(&id)).then_some(at..at + 1)
        });
        stale
            .filter(new)
            .or_else(|| select_full(&runs, &blocked, self.large_merge, LARGEST).filter(new))
    }
    pub(super) fn large_merge_due(&self) -> bool {
        self.merge_all.is_none() && self.job.is_none() && self.large_merge_range().is_some()
    }
    /// Asks for an automatic large merge when one is due. `advance_merge_all`
    /// begins it.
    pub(super) fn request_large_merge(&mut self) -> bool {
        if self.large_merge_due() {
            self.merge_all = Some(Request {
                automatic: true,
                through: self.sequence,
                done: None,
                size: LARGEST,
            });
        }
        self.merge_all.as_ref().is_some_and(|r| r.automatic)
    }
    /// Room for the output beside its inputs, and as much again for commits.
    fn room_for(&self, inputs: &[Run]) -> Result<bool> {
        let free = crate::free_space::of(&self.dir);
        #[cfg(test)]
        let free = self.large_merges.free.or(free);
        let Some(free) = free else {
            return Ok(true);
        };
        let names: Vec<_> = (inputs.iter())
            .map(|run| format!("run-{:016x}.", run.source.id))
            .collect();
        let mut bytes = 0u64;
        for entry in std::fs::read_dir(&self.dir)? {
            let entry = entry?;
            let file = entry.file_name();
            if (file.to_str()).is_some_and(|f| names.iter().any(|n| f.starts_with(n))) {
                bytes += entry.metadata().map_or(0, |m| m.len());
            }
        }
        Ok(free / 2 >= bytes)
    }

    /// Begin merging all runs into as few as possible: one for up to about a
    /// million documents and 1 GiB of stored text. Searches then have fewer
    /// files to visit and use less memory, and the space of replaced and
    /// deleted documents is returned.
    ///
    /// Returns at once. The work runs on its own thread while reads and writes
    /// go on; `poll_maintenance` begins and publishes its steps, and
    /// `merge_all_running` tells when it is over. It rewrites the files, and
    /// needs free space for a second copy of what it merges until that is
    /// published: call it after a large load or from time to time, not after
    /// every commit. Dropping the database gives up the step under way;
    /// nothing is lost.
    pub fn start_merge_all(&mut self) -> Result<()> {
        self.healthy()?;
        self.ensure_sources()?;
        self.flush()?;
        self.merge_all = Some(Request {
            automatic: false,
            through: self.sequence,
            done: None,
            size: LARGEST,
        });
        self.advance_merge_all()?;
        Ok(())
    }
    /// `start_merge_all` and `maintain_idle`, to their end.
    pub fn merge_all(&mut self) -> Result<Stats> {
        self.start_merge_all()?;
        while self.merge_all.is_some() {
            self.wait_for_compaction()?;
            self.advance_merge_all()?;
        }
        self.maintain_idle()
    }
    /// Whether a merge begun by `start_merge_all` still has steps to do.
    pub fn merge_all_running(&self) -> bool {
        (self.merge_all.as_ref()).is_some_and(|request| !request.automatic)
    }

    /// A group is to begin once the merges and revisions under way end. New
    /// ones wait for it: under steady commits one is always under way, and
    /// the group never began. Not while so many runs have come together that
    /// a commit would wait for a merge.
    pub(super) fn merge_all_waits(&self) -> bool {
        self.merge_all.is_some()
            && self.jobs().all(|job| job.stop.is_none())
            && !self.too_many_runs()
    }
    /// Starts the next group when no other merge is running, or ends the
    /// request.
    pub(super) fn advance_merge_all(&mut self) -> Result<bool> {
        if self.merge_all.is_none()
            || self.jobs().next().is_some()
            || self.background_revision.pending()
        {
            return Ok(false);
        }
        let result = self.start_merge_all_group();
        if !matches!(result, Ok(true)) {
            self.merge_all = None;
        }
        // The end of the request is progress as well.
        result.map(|_| true)
    }
    fn start_merge_all_group(&mut self) -> Result<bool> {
        self.healthy()?;
        self.ensure_sources()?;
        let automatic = self.merge_all.as_ref().is_some_and(|r| r.automatic);
        let range = if automatic {
            self.large_merge_range()
        } else {
            self.merge_all_range()?
        };
        let Some(range) = range else {
            return Ok(false);
        };
        let ids: Vec<_> = (self.runs[range.clone()].iter())
            .map(|run| run.source.id)
            .collect();
        if automatic && !self.room_for(&self.runs[range.clone()])? {
            self.large_merges.given_up = Some(ids);
            return Ok(false);
        }
        let whole = Whole {
            newer: self.runs[range.end..].to_vec(),
            oldest: range.start == 0,
            stop: Arc::new(maintenance::Control::new(self.maintenance_activity.clone())),
        };
        let inputs = self.runs[range].to_vec();
        let job = self.spawn_merge_of(inputs, Lane::Whole, Some(whole))?;
        self.large_merges.step = automatic.then_some((job.output_id, ids));
        self.job = Some(job);
        Ok(true)
    }
    /// How many slots of run `n` something newer hides. The view of the readers
    /// knows it; finding it out takes half a second at a million documents.
    fn hidden_slots(&self, n: usize) -> Result<usize> {
        let known = self.snapshot_context.as_ref().and_then(|context| {
            context.published(|view| {
                (view.descriptors() == self.descriptors()).then(|| view.hidden_mask(n))
            })
        });
        let mask = known.unwrap_or_else(|| self.hidden_mask(n))?;
        Ok(mask.iter().map(|word| word.count_ones() as usize).sum())
    }
    /// The next neighbours that fit in one run by what is live in them, or a
    /// single run of which a fifth is not.
    fn merge_all_range(&self) -> Result<Option<std::ops::Range<usize>>> {
        let request = self.merge_all.as_ref().unwrap();
        let mut start = match request.done {
            None => 0,
            // Another merge took it: what follows is new.
            Some(id) => match self.runs.iter().position(|r| r.source.id == id) {
                Some(at) => at + 1,
                None => return Ok(None),
            },
        };
        let end = (self.runs.iter())
            .rposition(|r| r.source.sequence <= request.through)
            .map_or(0, |at| at + 1);
        let blocked = self.unmergeable();
        while start < end {
            let (mut keys, mut bytes, mut stale, mut at) = (0, 0, false, start);
            while at < end && !blocked.contains(&self.runs[at].source.id) {
                let source = &self.runs[at].source;
                let all = self.runs[at].index.len();
                let hidden = self.hidden_slots(at)?;
                let live = all.saturating_sub(hidden);
                let size = (u128::from(source.end) * live as u128 / all.max(1) as u128) as u64;
                if at > start
                    && (keys + live > request.size.keys || bytes + size > request.size.bytes)
                {
                    break;
                }
                stale = hidden > 0 && hidden * 5 >= all;
                keys += live;
                bytes += size;
                at += 1;
            }
            if at > start + 1 || (at == start + 1 && stale) {
                return Ok(Some(start..at));
            }
            start = at.max(start + 1);
        }
        Ok(None)
    }
    /// After the installation of a job of the request: `before` is the run in
    /// front of its inputs, `output` the one that replaced them.
    pub(super) fn merged_group(&mut self, result: &Result<bool>, before: Option<u64>, output: u64) {
        if let Some((_, ids)) = (self.large_merges.step).take_if(|(id, _)| *id == output) {
            // The host may have asked for a merge of everything since: that
            // request goes on whatever became of this step.
            if self.merge_all.as_ref().is_some_and(|r| r.automatic) {
                self.merge_all = None;
            }
            self.large_merges.given_up = (!matches!(result, Ok(true))).then_some(ids);
            return;
        }
        let Some(request) = &mut self.merge_all else {
            return;
        };
        match result {
            Ok(true) => {
                let published = self.runs.iter().any(|r| r.source.id == output);
                request.done = if published { Some(output) } else { before };
            }
            // Damaged inputs: the next group is chosen without them.
            Ok(false) => {}
            Err(_) => self.merge_all = None,
        }
    }
}

/// What a merge for `merge_all` leaves out, and how it is given up.
pub(super) struct Whole {
    /// The runs behind the inputs: what they replace is left out.
    pub(super) newer: Vec<Run>,
    /// No run is older than the inputs: their deletions hide nothing.
    pub(super) oldest: bool,
    pub(super) stop: Arc<maintenance::Control>,
}

/// The slots of its inputs a merge leaves out besides older versions.
#[derive(Default)]
pub(super) struct LeftOut {
    hidden: Vec<Vec<u64>>,
    deletions: bool,
}
impl LeftOut {
    pub(super) fn new(inputs: &[Run], whole: Option<&Whole>) -> Result<Self> {
        let Some(whole) = whole else {
            return Ok(Self::default());
        };
        let mut hidden = Vec::new();
        if !whole.newer.is_empty() {
            for run in inputs {
                let mut mask = vec![0u64; run.index.len().div_ceil(64)];
                for newer in &whole.newer {
                    maintenance::check()?;
                    run.index.hide_keys(&newer.index, &mut mask)?;
                }
                hidden.push(mask);
            }
        }
        Ok(Self {
            hidden,
            deletions: whole.oldest,
        })
    }
    /// The newest slot of each key of `inputs`, in key order.
    pub(super) fn keys<'a>(
        &'a self,
        inputs: &'a [Run],
    ) -> Result<impl Iterator<Item = Result<(usize, u32)>> + 'a> {
        Ok(MergeKeys::new(inputs)?.filter(|item| {
            let Ok((n, slot)) = *item else { return true };
            if inputs[n].index.deleted(slot) {
                return !self.deletions;
            }
            let hidden = self.hidden.get(n);
            hidden.is_none_or(|mask| mask[slot as usize / 64] & (1 << (slot % 64)) == 0)
        }))
    }
}

/// Brings the files of the output to the disk while they are written. Without
/// it Linux keeps hundreds of MB, and then writes them out inside the next
/// sync of the file system: a commit beside the merge waited for a second.
pub(super) struct Pace {
    stop: Option<std::sync::mpsc::Sender<()>>,
    thread: Option<std::thread::JoinHandle<()>>,
}
impl Pace {
    const EVERY: std::time::Duration = std::time::Duration::from_millis(50);
    const BYTES: u64 = 4 * 1024 * 1024;

    /// Best effort: the writers sync their files themselves at the end.
    pub(super) fn start(dir: &Path, id: u64) -> Self {
        let (stop, stopped) = std::sync::mpsc::channel::<()>();
        let (dir, name) = (dir.to_owned(), format!("run-{id:016x}."));
        let thread = cfg!(unix).then(|| {
            let work = move || {
                let mut synced = BTreeMap::new();
                while stopped.recv_timeout(Self::EVERY)
                    == Err(std::sync::mpsc::RecvTimeoutError::Timeout)
                {
                    for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
                        let file = entry.file_name();
                        let Ok(metadata) = entry.metadata() else {
                            continue;
                        };
                        let done = synced.get(&file).copied().unwrap_or(0);
                        if metadata.len() < done + Self::BYTES
                            || !file.to_str().is_some_and(|file| file.starts_with(&name))
                        {
                            continue;
                        }
                        if let Ok(open) = std::fs::File::open(entry.path()) {
                            let _ = open.sync_data();
                        }
                        synced.insert(file, metadata.len());
                    }
                }
            };
            (std::thread::Builder::new().name("fdb-pace".into())).spawn(work)
        });
        Self {
            stop: Some(stop),
            thread: thread.and_then(std::result::Result::ok),
        }
    }
}
impl Drop for Pace {
    fn drop(&mut self) {
        self.stop = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests;
