//! Sparse fences over SEG03/04 JSON or SEG05 binary directory pages.
use super::fences::{Fences, Page};
use super::*;
use crate::access::TrackedMutex as Mutex;
use std::collections::VecDeque;
use std::hash::{Hash, Hasher};
use std::sync::OnceLock;

pub(super) const PAGE_BYTES: usize = 16 * 1024;
pub(super) const PAGE_TERMS: usize = 128;
const CACHE_BYTES: usize = 1024 * 1024;
// Hot descriptors share the existing allowance; no document/text cache is added.
const LOOKUP_BYTES: usize = 64 * 1024;
const PAGE_CACHE_BYTES: usize = CACHE_BYTES - LOOKUP_BYTES;
fn page_cache_bytes() -> usize {
    PAGE_CACHE_BYTES
}
static OWNER: AtomicU64 = AtomicU64::new(1);
pub(super) struct Bloom {
    words: Vec<u64>,
}
impl Default for Bloom {
    fn default() -> Self {
        Self {
            words: vec![0; 8192],
        }
    }
}
impl Bloom {
    fn bits(term: &Term) -> [usize; 3] {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        term.hash(&mut h);
        let h = h.finish();
        [
            h as usize & 524287,
            h.rotate_left(21) as usize & 524287,
            h.rotate_left(42) as usize & 524287,
        ]
    }
    pub fn add(&mut self, term: &Term) {
        for bit in Self::bits(term) {
            self.words[bit / 64] |= 1u64 << (bit % 64);
        }
    }
    fn contains(&self, term: &Term) -> bool {
        Self::bits(term)
            .iter()
            .all(|&bit| self.words[bit / 64] & (1u64 << (bit % 64)) != 0)
    }
}

pub(super) fn push_fence(
    pages: &mut Fences,
    term: &Term,
    start: u64,
    end: u64,
    count: u32,
) -> Result<()> {
    let starts = pages.len().checked_sub(1).is_none_or(|n| {
        let p = pages.page(n);
        p.count >= PAGE_TERMS || end - p.offset > PAGE_BYTES as u64
    });
    push_entry(pages, starts, term, (start, end), count)
}
/// An entry from `start` to `end`, on a page of its own or on the last one.
pub(super) fn push_entry(
    pages: &mut Fences,
    starts: bool,
    term: &Term,
    (start, end): (u64, u64),
    count: u32,
) -> Result<()> {
    let length =
        |from| usize::try_from(end - from).map_err(|_| Error::Corrupt("term page length".into()));
    match pages.len().checked_sub(1).map(|n| pages.page(n)) {
        Some(p) if !starts => {
            let len = length(p.offset)?;
            pages.grow(term, |p| {
                p.len = len;
                p.count += 1;
                p.max_count = p.max_count.max(count);
            })
        }
        _ => {
            let page = Page {
                offset: start,
                len: length(start)?,
                count: 1,
                max_count: count,
                checksum: 0,
            };
            pages.push(term, term, page)
        }
    }
}
/// Term pages of a SEG07 directory as a builder writes it: the same
/// fences, collections and bloom a directory parse derives, with each page's
/// CRC taken from the bytes written instead of read back from the file.
#[derive(Default)]
pub(super) struct Written {
    fences: Fences,
    states: Vec<u32>,
    collections: Vec<(String, String)>,
    bloom: Bloom,
    entries: u64,
}
impl Written {
    /// One directory entry written at `start`.
    pub fn push(
        &mut self,
        starts: bool,
        term: &Term,
        start: u64,
        bytes: &[u8],
        count: u32,
    ) -> Result<()> {
        let place = (start, start + bytes.len() as u64);
        push_entry(&mut self.fences, starts, term, place, count)?;
        if starts {
            self.states.push(!0);
        }
        let state = self.states.last_mut().unwrap();
        *state = crate::format::crc_extend(*state, bytes);
        self.entries += u64::from(count);
        if let Term::Collection(scope, collection) = term {
            self.collections.push((scope.clone(), collection.clone()));
        }
        self.bloom.add(term);
        Ok(())
    }
    /// Pages over `file` and the number of posting entries.
    pub fn finish(mut self, file: &RunFile) -> Result<(Pages, u64)> {
        for (page, state) in self.states.iter().enumerate() {
            self.fences.set_checksum(page, !state);
        }
        let pages = Pages::from_seal(file, self.fences, self.collections, self.bloom)?;
        Ok((pages, self.entries))
    }
}
struct Entry {
    owner: u64,
    page: usize,
    values: Vec<(Term, Posting)>,
    bytes: usize,
}
#[derive(Default)]
struct Cache {
    entries: VecDeque<Entry>,
    bytes: usize,
    lookups: BTreeMap<u64, BTreeMap<Term, Lookup>>,
    lookup_bytes: usize,
    clock: u64,
}
struct Lookup {
    posting: Option<Posting>,
    stamp: u64,
    bytes: usize,
}
impl Cache {
    fn lookup(&mut self, owner: u64, term: &Term) -> Option<Option<Posting>> {
        let entry = self.lookups.get_mut(&owner)?.get_mut(term)?;
        self.clock = self.clock.saturating_add(1);
        entry.stamp = self.clock;
        Some(entry.posting)
    }
    fn forget(&mut self, owner: u64) {
        if let Some(entries) = self.lookups.remove(&owner) {
            self.lookup_bytes -= 128 + entries.values().map(|e| e.bytes).sum::<usize>();
        }
    }
    fn remember(&mut self, owner: u64, term: &Term, posting: Option<Posting>) {
        // Account owned strings, descriptor and conservative BTree node overhead.
        let bytes = 96 + std::mem::size_of::<(Term, Lookup)>() + strings(term);
        if bytes + 128 > LOOKUP_BYTES {
            return;
        }
        if self.lookup(owner, term).is_some() {
            return;
        }
        while self.lookup_bytes
            + bytes
            + if self.lookups.contains_key(&owner) {
                0
            } else {
                128
            }
            > LOOKUP_BYTES
        {
            let oldest = self
                .lookups
                .iter()
                .flat_map(|(owner, entries)| {
                    entries.iter().map(move |(term, e)| (*owner, term, e.stamp))
                })
                .min_by_key(|(_, _, stamp)| *stamp)
                .map(|(owner, term, _)| (owner, term.clone()))
                .expect("nonempty lookup accounting");
            let entries = self.lookups.get_mut(&oldest.0).unwrap();
            self.lookup_bytes -= entries.remove(&oldest.1).unwrap().bytes;
            if entries.is_empty() {
                self.lookups.remove(&oldest.0);
                self.lookup_bytes -= 128;
            }
        }
        if !self.lookups.contains_key(&owner) {
            self.lookup_bytes += 128;
        }
        self.clock = self.clock.saturating_add(1);
        self.lookups.entry(owner).or_default().insert(
            term.clone(),
            Lookup {
                posting,
                stamp: self.clock,
                bytes,
            },
        );
        self.lookup_bytes += bytes;
    }
}
fn cache() -> &'static Mutex<Cache> {
    static CACHE: OnceLock<Mutex<Cache>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(Cache::default()))
}
fn query_cache_lock() -> Result<crate::access::TrackedGuard<'static, Cache>> {
    cache()
        .lock()
        .map_err(|_| Error::Corrupt("term cache poisoned".into()))
}
fn strings(term: &Term) -> usize {
    match term {
        Term::Scope(s) => s.capacity(),
        Term::Collection(s, c) | Term::Gram(s, c) => s.capacity() + c.capacity(),
        Term::Exact(s, c, f, v) => s.capacity() + c.capacity() + f.capacity() + v.capacity(),
        Term::Numeric(s, c, f, _) => s.capacity() + c.capacity() + f.capacity(),
        Term::Link(k) => k.scope.capacity() + k.collection.capacity() + k.id.capacity(),
    }
}
pub(super) struct Pages {
    /// None: a JSON directory.
    layout: Option<super::compact::Layout>,
    file: RunFile,
    fences: Fences,
    pub collections: Vec<(String, String)>,
    pub count: usize,
    owner: u64,
    bloom: Bloom,
}
impl Drop for Pages {
    fn drop(&mut self) {
        if let Ok(mut cache) = cache().lock() {
            cache.entries.retain(|e| e.owner != self.owner);
            cache.bytes = cache.entries.iter().map(|e| e.bytes).sum();
            cache.forget(self.owner);
        }
    }
}
impl Pages {
    pub fn new(
        file: &RunFile,
        mut fences: Fences,
        collections: Vec<(String, String)>,
        bloom: Bloom,
    ) -> Result<Self> {
        let mut buffer = [0; PAGE_BYTES];
        for n in 0..fences.len() {
            let page = fences.page(n);
            let mut consumed = 0;
            let mut state = !0;
            while consumed < page.len {
                let n = (page.len - consumed).min(buffer.len());
                read_at(file, page.offset + consumed as u64, &mut buffer[..n])?;
                state = crate::format::crc_extend(state, &buffer[..n]);
                consumed += n;
            }
            fences.set_checksum(n, !state);
        }
        Self::from_seal(file, fences, collections, bloom)
    }
    pub fn root_bytes(&self) -> usize {
        self.fences.capacity_bytes()
            + self.bloom.words.capacity() * 8
            + self.collections.capacity() * std::mem::size_of::<(String, String)>()
            + self
                .collections
                .iter()
                .map(|(s, c)| s.capacity() + c.capacity())
                .sum::<usize>()
    }
    fn decode(&self, page: usize) -> Result<Vec<(Term, Posting)>> {
        let p = self.fences.page(page);
        let (first, last) = self.fences.terms(page);
        let differs = |v: Option<&(Term, Posting)>, bytes: &[u8]| {
            v.is_none_or(|v| super::compact::compare(bytes, &v.0).is_ne())
        };
        let mut raw = vec![0; p.len + 2];
        raw[0] = b'[';
        read_at(&self.file, p.offset, &mut raw[1..p.len + 1])?;
        if crc(&raw[1..p.len + 1]) != p.checksum {
            return Err(Error::Corrupt("term directory page checksum".into()));
        }
        raw[p.len + 1] = b']';
        let values: Vec<(Term, Posting)> = if let Some(layout) = self.layout {
            super::compact::decode_page(&raw[1..p.len + 1], p.count, layout)?
        } else {
            serde_json::from_slice(&raw).map_err(|e| Error::Corrupt(e.to_string()))?
        };
        if values.len() != p.count
            || differs(values.first(), first)
            || differs(values.last(), last)
            || values.windows(2).any(|v| v[0].0 >= v[1].0)
        {
            return Err(Error::Corrupt("term directory page identity/order".into()));
        }
        Ok(values)
    }
    fn with_page<T>(&self, page: usize, f: impl FnOnce(&[(Term, Posting)]) -> T) -> Result<T> {
        let mut cache = query_cache_lock()?;
        // The common working pool earmarks cache/scratch allowance at creation.
        // Never wait for workspace admission while holding this cache mutex.
        if let Some(pos) = cache
            .entries
            .iter()
            .position(|e| e.owner == self.owner && e.page == page)
        {
            let entry = cache.entries.remove(pos).unwrap();
            let result = f(&entry.values);
            cache.entries.push_front(entry);
            return Ok(result);
        }
        // A page's decoded Term enum/String overhead is larger than its JSON.
        // Release old pages before decoding. Oversized legacy scalars are uncached.
        let place = self.fences.page(page);
        let estimate = place.len.saturating_mul(2)
            + place.count.next_power_of_two() * std::mem::size_of::<(Term, Posting)>();
        while cache.bytes.saturating_add(estimate) > page_cache_bytes() && !cache.entries.is_empty()
        {
            cache.bytes -= cache.entries.pop_back().unwrap().bytes;
        }
        let values = self.decode(page)?;
        let bytes = values.capacity() * std::mem::size_of::<(Term, Posting)>()
            + values.iter().map(|(t, _)| strings(t)).sum::<usize>();
        let result = f(&values);
        if bytes <= page_cache_bytes() {
            while cache.bytes + bytes > page_cache_bytes() {
                cache.bytes -= cache.entries.pop_back().unwrap().bytes;
            }
            cache.bytes += bytes;
            cache.entries.push_front(Entry {
                owner: self.owner,
                page,
                values,
                bytes,
            });
        }
        Ok(result)
    }
    #[cfg(test)]
    pub fn may_contain(&self, term: &Term) -> bool {
        if !self.bloom.contains(term) {
            return false;
        }
        self.fences.holding(term).is_some()
    }
    pub fn get(&self, term: &Term) -> Result<Option<Posting>> {
        if !self.bloom.contains(term) {
            return Ok(None);
        }
        if let Some(posting) = query_cache_lock()?.lookup(self.owner, term) {
            return Ok(posting);
        }
        let Some(page) = self.fences.holding(term) else {
            return Ok(None);
        };
        let posting = self.with_page(page, |values| {
            values
                .binary_search_by(|v| v.0.cmp(term))
                .ok()
                .map(|i| values[i].1)
        })?;
        query_cache_lock()?.remember(self.owner, term, posting);
        Ok(posting)
    }
    /// Pages that can hold a term from `min` to `max`.
    fn range_pages(&self, min: &Term, max: &Term) -> std::ops::Range<usize> {
        let end = self.fences.up_to(max);
        let start = self.fences.up_to(min);
        start.saturating_sub(1).min(end)..end
    }
    /// Terms from `min` to `max`, at most, without reading a page.
    pub fn range_at_most(&self, min: &Term, max: &Term) -> usize {
        let pages = self.range_pages(min, max);
        pages.map(|n| self.fences.page(n).count).sum()
    }
    pub fn range(&self, min: &Term, max: &Term) -> Result<Vec<Posting>> {
        let mut result = Vec::new();
        self.range_batches(min, max, usize::MAX, |batch| {
            result.extend_from_slice(batch);
            Ok(())
        })?;
        Ok(result)
    }
    /// The postings from `min` to `max` in batches of about `size`.
    pub fn range_batches(
        &self,
        min: &Term,
        max: &Term,
        size: usize,
        mut each: impl FnMut(&[Posting]) -> Result<()>,
    ) -> Result<()> {
        let mut result = Vec::new();
        for page in self.range_pages(min, max) {
            self.with_page(page, |values| {
                result.extend(
                    values
                        .iter()
                        .filter(|(t, _)| t >= min && t <= max)
                        .map(|(_, p)| *p),
                );
            })?;
            if result.len() >= size {
                each(&result)?;
                result.clear();
            }
        }
        each(&result)
    }
    pub fn cursor(&self) -> Cursor<'_> {
        Cursor {
            pages: self,
            page: 0,
            values: Vec::new().into_iter(),
        }
    }
}
pub(super) struct Cursor<'a> {
    pages: &'a Pages,
    page: usize,
    values: std::vec::IntoIter<(Term, Posting)>,
}
impl Cursor<'_> {
    pub fn next(&mut self) -> Result<Option<(Term, Posting)>> {
        if let Some(value) = self.values.next() {
            return Ok(Some(value));
        }
        if self.page == self.pages.fences.len() {
            return Ok(None);
        }
        self.values = Vec::new().into_iter();
        self.values = self.pages.decode(self.page)?.into_iter();
        self.page += 1;
        Ok(self.values.next())
    }
}

impl Bloom {
    pub(super) fn words(&self) -> &[u64] {
        &self.words
    }
    pub(super) fn from_words(words: Vec<u64>) -> Self {
        Self { words }
    }
}
impl Pages {
    pub(super) fn seal_parts(&self) -> (&Fences, &[(String, String)], &Bloom) {
        (&self.fences, &self.collections, &self.bloom)
    }
    /// Pages whose per-page checksums come from a seal; each page is still
    /// checked against its checksum when it is read.
    pub(super) fn from_seal(
        file: &RunFile,
        mut fences: Fences,
        collections: Vec<(String, String)>,
        bloom: Bloom,
    ) -> Result<Self> {
        fences.shrink_to_fit();
        let count = fences.pages().map(|p| p.count).sum();
        let mut magic = [0; 8];
        read_at(file, 0, &mut magic)?;
        Ok(Self {
            layout: super::compact::layout(&magic),
            file: file.clone(),
            fences,
            collections,
            count,
            owner: OWNER.fetch_add(1, Ordering::Relaxed),
            bloom,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn run_file(file: &File) -> RunFile {
        RunFile::kept(file.try_clone().unwrap())
    }
    #[test]
    fn hot_descriptors_are_bounded_and_bound_to_each_index_owner() {
        let mut cache = Cache::default();
        let term = Term::Gram("şirket".into(), "東京🦀".into());
        let a = Posting::raw(4, 2);
        let b = Posting::raw(8, 1);
        cache.remember(1, &term, Some(a));
        cache.remember(2, &term, Some(b));
        assert_eq!(cache.lookup(1, &term), Some(Some(a)));
        assert_eq!(cache.lookup(2, &term), Some(Some(b)));
        cache.forget(1);
        assert_eq!(cache.lookup(1, &term), None);
        assert_eq!(cache.lookup(2, &term), Some(Some(b)));
        for i in 0..2000 {
            let term = Term::Gram("şirket".into(), format!("東京🦀{i:08}"));
            cache.remember(3, &term, Some(a));
            assert!(cache.lookup_bytes <= LOOKUP_BYTES);
        }
        assert!(cache.lookups[&3].len() < 2000);
        cache.forget(2);
        cache.forget(3);
        assert_eq!(cache.lookup_bytes, 0);
        assert!(cache.lookups.is_empty());
    }
    #[test]
    fn sparse_lookup_ranges_cursor_cache_and_uncached_corruption() {
        let path = std::env::temp_dir().join(format!(
            "fdb-term-pages-{}-{}.tmp",
            std::process::id(),
            OWNER.fetch_add(1, Ordering::Relaxed)
        ));
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&path)
            .unwrap();
        let values: Vec<_> = (0..600)
            .map(|i| {
                (
                    Term::Exact(
                        "şirket".into(),
                        "東京".into(),
                        "quote\"back\\".into(),
                        format!("🦀{i:08}"),
                    ),
                    Posting::raw(i * 4, 1),
                )
            })
            .collect();
        let mut bytes = vec![b'['];
        let mut fences = Fences::default();
        for (i, (term, posting)) in values.iter().enumerate() {
            if i != 0 {
                bytes.push(b',');
            }
            let start = bytes.len();
            serde_json::to_writer(&mut bytes, &(term, posting)).unwrap();
            push_fence(
                &mut fences,
                term,
                start as u64,
                bytes.len() as u64,
                posting.count,
            )
            .unwrap();
        }
        bytes.push(b']');
        file.write_all(&bytes).unwrap();
        let mut bloom = Bloom::default();
        for (t, _) in &values {
            bloom.add(t);
        }
        let pages = Pages::new(&run_file(&file), fences, Vec::new(), bloom).unwrap();
        assert!(pages.root_bytes() < 96 * 1024);
        for (term, posting) in &values {
            assert!(pages.may_contain(term));
            assert_eq!(pages.get(term).unwrap(), Some(*posting));
        }
        let missing = Term::Gram("şirket".into(), "eve".into());
        assert!(!pages.may_contain(&missing));
        assert_eq!(
            pages.range(&values[126].0, &values[257].0).unwrap(),
            values[126..=257]
                .iter()
                .map(|(_, p)| *p)
                .collect::<Vec<_>>()
        );
        let mut cursor = pages.cursor();
        let mut actual = Vec::new();
        while let Some(v) = cursor.next().unwrap() {
            actual.push(v);
        }
        assert_eq!(actual, values);
        {
            let cache = cache().lock().unwrap();
            assert!(cache.bytes <= PAGE_CACHE_BYTES);
            assert!(cache.lookup_bytes <= LOOKUP_BYTES);
            assert!(cache.bytes + cache.lookup_bytes <= CACHE_BYTES);
        }
        drop(cursor);
        drop(pages);
        for cut in [0, bytes.len() / 2, bytes.len() - 2] {
            file.set_len(cut as u64).unwrap();
            let mut fences = Fences::default();
            let end = bytes.len() as u64;
            push_fence(&mut fences, &values[599].0, end - 10, end - 1, 1).unwrap();
            assert!(Pages::new(&run_file(&file), fences, Vec::new(), Bloom::default()).is_err());
        }
        file.set_len(0).unwrap();
        file.seek(SeekFrom::Start(0)).unwrap();
        file.write_all(&bytes).unwrap();
        let mut fences = Fences::default();
        let mut offset = 1usize;
        for (term, p) in &values {
            let encoded = serde_json::to_vec(&(term, p)).unwrap();
            push_fence(
                &mut fences,
                term,
                offset as u64,
                (offset + encoded.len()) as u64,
                1,
            )
            .unwrap();
            offset += encoded.len() + 1;
        }
        let mut bloom = Bloom::default();
        for (t, _) in &values {
            bloom.add(t);
        }
        let pages = Pages::new(&run_file(&file), fences, Vec::new(), bloom).unwrap();
        file.seek(SeekFrom::Start(4)).unwrap();
        file.write_all(b"!").unwrap();
        assert!(matches!(pages.get(&values[0].0), Err(Error::Corrupt(_))));
        drop(pages);
        drop(file);
        std::fs::remove_file(path).unwrap();
    }
}
