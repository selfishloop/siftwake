//! External posting sort: bounded batches, checked spills, streaming merge.
//! A spill is a list of front-coded terms, each with its id count and its ids
//! as varints: the first id, then the gaps.
use crate::segment::{Term, decode_term, encode_term};
use crate::spool::{Front, Reader, Spool, put_varint};
use crate::{Error, Result};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap};
use std::io::Write;
use std::path::PathBuf;
mod bounded;

/// Written files whose handles stay open for reading back. A large index
/// spills more files than a process may have open (1,024 by default on Linux);
/// the others are opened again when they are merged, 32 at a time.
const KEPT_FILES: usize = 64;
/// Spilled bytes one sort keeps in memory before it writes files.
const MEMORY: usize = 256 * 1024;
/// Longest encoded term.
const TERM: usize = 8 * 1024 * 1024;
/// Bytes read from a spill file at a time.
const BUFFER: usize = 8 * 1024;
const IDS: usize = 1024;

pub(crate) struct Spills {
    stem: PathBuf,
    buffered: BTreeMap<Term, Vec<u32>>,
    spools: Vec<Spool>,
    /// Spill files named so far.
    named: usize,
    /// Spill bytes that may still stay in memory.
    memory: usize,
    estimated: usize,
    budget: usize,
    term: Vec<u8>,
}
impl Spills {
    pub fn new(stem: PathBuf, budget: usize) -> Self {
        Self {
            stem,
            buffered: BTreeMap::new(),
            spools: vec![],
            named: 0,
            memory: MEMORY,
            estimated: 0,
            budget,
            term: Vec::new(),
        }
    }
    pub fn add(&mut self, term: Term, id: u32) -> Result<()> {
        use std::collections::btree_map::Entry;
        match self.buffered.entry(term) {
            Entry::Occupied(mut entry) => entry.get_mut().push(id),
            Entry::Vacant(entry) => {
                encode_term(entry.key(), &mut self.term)?;
                self.estimated += self.term.len() + 128;
                entry.insert(vec![id]);
            }
        }
        self.estimated += 8;
        if self.estimated >= self.budget {
            self.flush()?;
        }
        Ok(())
    }
    fn spool(&mut self, kind: &str, limit: usize) -> Spool {
        let mut name = self.stem.file_name().unwrap().to_os_string();
        name.push(format!(".{kind}-{}", self.named));
        self.named += 1;
        Spool::with_limit(self.stem.with_file_name(name), limit)
    }
    fn flush(&mut self) -> Result<()> {
        if self.buffered.is_empty() {
            return Ok(());
        }
        let mut out = Output::new(self.spool("spill", self.memory));
        for (term, ids) in std::mem::take(&mut self.buffered) {
            encode_term(&term, &mut self.term)?;
            let count = u32::try_from(ids.len())
                .map_err(|_| Error::Invalid("spill count overflow".into()))?;
            out.start(&self.term, count)?;
            for chunk in ids.chunks(IDS) {
                out.ids(chunk)?;
            }
        }
        let spool = out.finish(self.files() < KEPT_FILES)?;
        self.memory -= spool.in_memory();
        self.spools.push(spool);
        self.estimated = 0;
        Ok(())
    }
    /// Spills with an open file at most.
    fn files(&self) -> usize {
        self.spools.iter().filter(|s| s.in_memory() == 0).count()
    }
    #[cfg(test)]
    pub fn merge(
        &mut self,
        writer: &mut impl Write,
        offset: &mut u64,
    ) -> Result<Vec<(Term, u64, u32)>> {
        let mut result = Vec::new();
        self.merge_with(writer, offset, false, |term, start, count, _| {
            result.push((term, start, count));
            Ok(())
        })?;
        Ok(result)
    }
    /// Merge spilled lists into `writer`; `emit` gets each term's start,
    /// id count and encoded byte length. `packed` writes SEG06 postings.
    pub fn merge_with(
        &mut self,
        writer: &mut impl Write,
        offset: &mut u64,
        packed: bool,
        mut emit: impl FnMut(Term, u64, u32, u32) -> Result<()>,
    ) -> Result<()> {
        self.flush()?;
        bounded::collapse(self)?;
        let mut merge = Merge::new(&mut self.spools)?;
        while let Some((term, count)) = merge.next()? {
            let start = *offset;
            let mut encoder = crate::segment::packed_postings::Encoder::default();
            merge.ids(|ids| {
                for id in ids {
                    if packed {
                        encoder.push(*id, writer)?;
                    } else {
                        writer.write_all(&id.to_le_bytes())?;
                    }
                }
                Ok(())
            })?;
            let len = if packed {
                let (written, len) = encoder.finish(writer)?;
                if written != count {
                    return Err(Error::Corrupt("spill packed posting count".into()));
                }
                len
            } else {
                count * 4
            };
            *offset += u64::from(len);
            emit(term, start, count, len)?;
        }
        Ok(())
    }
}

/// Writes one spill.
struct Output {
    spool: Spool,
    front: Front,
    previous: Option<u32>,
    bytes: Vec<u8>,
}
impl Output {
    fn new(spool: Spool) -> Self {
        Self {
            spool,
            front: Front::default(),
            previous: None,
            bytes: Vec::new(),
        }
    }
    fn start(&mut self, term: &[u8], count: u32) -> Result<()> {
        if term.len() > TERM {
            return Err(Error::Invalid("spill term too long".into()));
        }
        self.bytes.clear();
        self.front.encode(term, &mut self.bytes);
        put_varint(&mut self.bytes, count.into());
        self.previous = None;
        self.spool.write_all(&self.bytes)
    }
    /// The next ids of the term, ascending.
    fn ids(&mut self, ids: &[u32]) -> Result<()> {
        self.bytes.clear();
        for &id in ids {
            let gap = match self.previous {
                None => id,
                Some(old) if old < id => id - old,
                Some(_) => return Err(unordered()),
            };
            put_varint(&mut self.bytes, gap.into());
            self.previous = Some(id);
        }
        self.spool.write_all(&self.bytes)
    }
    fn finish(mut self, keep: bool) -> Result<Spool> {
        if !keep {
            self.spool.close()?;
        }
        Ok(self.spool)
    }
}
fn unordered() -> Error {
    Error::Corrupt("unordered spill IDs".into())
}

/// Terms of several spills in order, the ids of one term in spill order.
struct Merge {
    readers: Vec<Cursor>,
    heap: BinaryHeap<Reverse<(Term, usize)>>,
    /// Spills that hold the current term, in order.
    same: Vec<usize>,
}
impl Merge {
    fn new(spools: &mut [Spool]) -> Result<Self> {
        let mut merge = Self {
            readers: Vec::with_capacity(spools.len()),
            heap: BinaryHeap::new(),
            same: Vec::new(),
        };
        for (n, spool) in spools.iter_mut().enumerate() {
            merge.readers.push(Cursor {
                input: spool.reader(BUFFER)?,
                bytes: Vec::new(),
                term: None,
                remaining: 0,
            });
            merge.advance(n)?;
        }
        Ok(merge)
    }
    fn advance(&mut self, n: usize) -> Result<()> {
        if let Some(term) = self.readers[n].advance()? {
            self.heap.push(Reverse((term, n)));
        }
        Ok(())
    }
    /// The next term and its id count; `ids` must follow.
    fn next(&mut self) -> Result<Option<(Term, u32)>> {
        self.same.clear();
        let Some(Reverse((term, n))) = self.heap.pop() else {
            return Ok(None);
        };
        self.same.push(n);
        while (self.heap.peek()).is_some_and(|Reverse((next, _))| next == &term) {
            self.same.push(self.heap.pop().unwrap().0.1);
        }
        self.same.sort_unstable();
        let mut count = 0u32;
        for &n in &self.same {
            count = count
                .checked_add(self.readers[n].remaining)
                .filter(|n| *n <= u32::MAX / 4)
                .ok_or_else(|| Error::Invalid("posting count overflow".into()))?;
        }
        Ok(Some((term, count)))
    }
    fn ids(&mut self, mut each: impl FnMut(&[u32]) -> Result<()>) -> Result<()> {
        let mut ids = [0; IDS];
        let mut last = None;
        for n in std::mem::take(&mut self.same) {
            let reader = &mut self.readers[n];
            // The first id of a spill is whole, the others are gaps.
            let mut previous = None;
            while reader.remaining != 0 {
                let part = &mut ids[..reader.remaining.min(IDS as u32) as usize];
                for id in part.iter_mut() {
                    let value = reader.input.varint32()?;
                    *id = match previous {
                        None => value,
                        Some(old) if value != 0 => {
                            u32::checked_add(old, value).ok_or_else(unordered)?
                        }
                        Some(_) => return Err(unordered()),
                    };
                    if last.is_some_and(|last| last >= *id) {
                        return Err(unordered());
                    }
                    previous = Some(*id);
                    last = previous;
                }
                reader.remaining -= part.len() as u32;
                each(part)?;
            }
            self.advance(n)?;
        }
        Ok(())
    }
}

struct Cursor {
    input: Reader,
    bytes: Vec<u8>,
    term: Option<Term>,
    /// Ids of the current term not read yet.
    remaining: u32,
}
impl Cursor {
    fn advance(&mut self) -> Result<Option<Term>> {
        if self.input.is_empty() {
            return Ok(None);
        }
        Front::decode(&mut self.input, &mut self.bytes, TERM)?;
        self.remaining = self.input.varint32()?;
        let term = decode_term(&self.bytes)?;
        if self.remaining == 0 || self.term.as_ref().is_some_and(|old| old >= &term) {
            return Err(Error::Corrupt("unordered spill terms".into()));
        }
        self.term = Some(term.clone());
        Ok(Some(term))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Spills on every added id; `memory` bytes of them stay in memory.
    fn spills(memory: usize) -> Spills {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let mut spills = Spills::new(
            std::env::temp_dir().join(format!(
                "fdb-spill-test-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            )),
            1,
        );
        spills.memory = memory;
        spills
    }
    /// Files this sort has on disk.
    fn on_disk(s: &Spills) -> usize {
        let name = format!("{}.", s.stem.file_name().unwrap().to_string_lossy());
        std::fs::read_dir(s.stem.parent().unwrap())
            .unwrap()
            .filter(|e| {
                let e = e.as_ref().unwrap().file_name();
                e.to_string_lossy().starts_with(&name)
            })
            .count()
    }
    fn ids(bytes: &[u8]) -> Vec<u32> {
        let chunks = bytes.as_chunks::<4>().0.iter();
        chunks.map(|b| u32::from_le_bytes(*b)).collect()
    }
    #[test]
    fn spilled_groups_merge_in_term_and_id_order_and_are_removed() {
        // All files, some of each, all in memory.
        for (memory, files) in [(0, 40..41), (200, 1..40), (MEMORY, 0..1)] {
            let mut s = spills(memory);
            for id in 0..20 {
                s.add(Term::Scope("b".into()), id).unwrap();
                s.add(Term::Scope("a".into()), id).unwrap();
            }
            assert_eq!(s.spools.len(), 40);
            assert!(files.contains(&on_disk(&s)), "{}", on_disk(&s));
            let mut bytes = vec![];
            let mut offset = 0;
            let terms = s.merge(&mut bytes, &mut offset).unwrap();
            assert_eq!(
                terms,
                vec![
                    (Term::Scope("a".into()), 0, 20),
                    (Term::Scope("b".into()), 80, 20)
                ]
            );
            assert_eq!(offset, 160);
            assert_eq!(ids(&bytes), (0..20).chain(0..20).collect::<Vec<_>>());
            let stem = s.stem.clone();
            drop(s);
            assert_eq!(on_disk(&Spills::new(stem, 1)), 0);
        }
    }
    #[test]
    fn every_cut_and_changed_byte_of_a_spill_fails_closed() {
        let build = |memory| {
            let mut s = spills(memory);
            s.budget = 1 << 20;
            for id in 0..3 {
                s.add(Term::Scope("a".into()), id * 300).unwrap();
                s.add(Term::Gram("a".into(), "bcd".into()), id).unwrap();
            }
            s.flush().unwrap();
            s
        };
        let len = build(MEMORY).spools[0].memory().unwrap().len();
        for at in 0..len {
            for cut in [false, true] {
                let change = |bytes: &mut Vec<u8>| {
                    if cut {
                        bytes.truncate(at);
                    } else {
                        bytes[at] ^= 1;
                    }
                };
                let mut memory = build(MEMORY);
                change(memory.spools[0].memory().unwrap());
                let mut file = build(0);
                let path = file.spools[0].file_path();
                let mut bytes = std::fs::read(&path).unwrap();
                change(&mut bytes);
                std::fs::write(&path, bytes).unwrap();
                for s in [&mut memory, &mut file] {
                    assert!(
                        matches!(s.merge(&mut vec![], &mut 0), Err(Error::Corrupt(_))),
                        "at {at} cut {cut}"
                    );
                }
                drop(file);
                assert!(!path.exists());
            }
        }
    }

    #[test]
    fn chunk_boundaries_preserve_bytes_and_reject_duplicate_ids() {
        for duplicate in [false, true] {
            let mut s = spills(0);
            s.budget = 1024 * 1024;
            for id in 0..2051 {
                s.add(Term::Scope("blocks".into()), id).unwrap();
            }
            if duplicate {
                // In the next spill, so only the merge can see it.
                s.flush().unwrap();
                s.add(Term::Scope("blocks".into()), 2050).unwrap();
            }
            let mut bytes = vec![];
            let mut offset = 0;
            let result = s.merge(&mut bytes, &mut offset);
            if duplicate {
                assert!(matches!(result, Err(Error::Corrupt(_))));
            } else {
                assert_eq!(
                    result.unwrap(),
                    vec![(Term::Scope("blocks".into()), 0, 2051)]
                );
                assert_eq!(ids(&bytes), (0..2051).collect::<Vec<_>>());
                assert_eq!(offset, 2051 * 4);
            }
        }
        let mut s = spills(0);
        s.budget = 1024;
        s.add(Term::Scope("same".into()), 7).unwrap();
        s.add(Term::Scope("same".into()), 7).unwrap();
        assert!(matches!(s.flush(), Err(Error::Corrupt(_))));
    }

    #[test]
    fn multiple_stages_preserve_all_ids_and_release_every_owned_file() {
        for memory in [0, 1000, MEMORY] {
            let mut s = spills(memory);
            for id in 0..1057 {
                s.add(Term::Scope("same".into()), id).unwrap();
            }
            let mut bytes = vec![];
            let mut offset = 0;
            assert_eq!(
                s.merge(&mut bytes, &mut offset).unwrap(),
                vec![(Term::Scope("same".into()), 0, 1057)]
            );
            assert_eq!(ids(&bytes), (0..1057).collect::<Vec<_>>());
            // The inputs of a finished stage are gone already.
            assert!(s.spools.len() <= 32 && on_disk(&s) == s.spools.len());
            assert!(s.named > 1057 + 32);
            let stem = s.stem.clone();
            drop(s);
            assert_eq!(on_disk(&Spills::new(stem, 1)), 0);
        }
    }

    #[test]
    fn a_damaged_stage_fails_closed_and_is_removed() {
        for change in 0..3 {
            let mut s = spills(0);
            for id in 0..40 {
                s.add(Term::Scope("same".into()), id).unwrap();
            }
            bounded::collapse(&mut s).unwrap();
            let path = s.spools[0].file_path();
            let mut bytes = std::fs::read(&path).unwrap();
            match change {
                0 => bytes.clear(),
                1 => bytes.truncate(bytes.len() - 1),
                _ => *bytes.last_mut().unwrap() ^= 1,
            }
            std::fs::write(&path, bytes).unwrap();
            assert!(matches!(
                s.merge(&mut vec![], &mut 0),
                Err(Error::Corrupt(_))
            ));
            drop(s);
            assert!(!path.exists());
        }
    }
}
