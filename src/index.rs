use crate::model::{Key, StoredDocument};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

mod checkpoint_ids;

/// Whether folded `term` occurs in folded `text` under `mode`: anywhere
/// (`Substring`), starting a word (`Prefix`) or as a whole word (`Word`). A
/// word is a run of letters and digits; anything else is a boundary. A term
/// that starts or ends with a non-word character needs no boundary there.
pub(crate) fn term_in(text: &str, term: &str, mode: crate::Match) -> bool {
    if mode == crate::Match::Substring || term.is_empty() {
        return text.contains(term);
    }
    let word = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
    let check_before = word(term.chars().next());
    let check_after = mode == crate::Match::Word && word(term.chars().next_back());
    text.match_indices(term).any(|(at, _)| {
        (!check_before || !word(text[..at].chars().next_back()))
            && (!check_after || !word(text[at + term.len()..].chars().next()))
    })
}

pub(crate) fn fold(text: &str) -> String {
    text.chars()
        .flat_map(|c| {
            match c {
                'I' | 'İ' | 'ı' => 'i',
                'Ç' | 'ç' => 'c',
                'Ğ' | 'ğ' => 'g',
                'Ö' | 'ö' => 'o',
                'Ş' | 'ş' => 's',
                'Ü' | 'ü' => 'u',
                _ => c,
            }
            .to_lowercase()
        })
        .collect()
}

// Find the first non-ASCII byte eight bytes at a time without unaligned or
// unchecked loads. The returned prefix always ends at a UTF-8 boundary.
fn ascii_prefix_word(bytes: &[u8]) -> usize {
    let (words, tail) = bytes.as_chunks::<8>();
    for (n, word) in words.iter().enumerate() {
        let high = u64::from_le_bytes(*word) & 0x8080_8080_8080_8080;
        if high != 0 {
            return n * 8 + high.trailing_zeros() as usize / 8;
        }
    }
    words.len() * 8
        + tail
            .iter()
            .position(|byte| !byte.is_ascii())
            .unwrap_or(tail.len())
}

fn ascii_prefix(bytes: &[u8]) -> usize {
    {
        // Check four words together so a long ASCII run needs one branch per
        // 32 bytes. Once a block is mixed, locate its first high byte exactly.
        // All loads are safe, copied arrays; no alignment/CPU ISA assumption.
        let (blocks, tail) = bytes.as_chunks::<32>();
        for (n, block) in blocks.iter().enumerate() {
            let words = block.as_chunks::<8>().0;
            let combined = u64::from_le_bytes(words[0])
                | u64::from_le_bytes(words[1])
                | u64::from_le_bytes(words[2])
                | u64::from_le_bytes(words[3]);
            if combined & 0x8080_8080_8080_8080 != 0 {
                return n * 32 + ascii_prefix_word(block);
            }
        }
        blocks.len() * 32 + ascii_prefix_word(tail)
    }
}

/// Query scratch normalizer; identical to fold, without per-character Unicode
/// lowering for ASCII and without replacing the output allocation each time.
pub(crate) fn fold_into(text: &str, output: &mut String) {
    output.clear();
    if text.is_ascii() {
        output.push_str(text);
        output.make_ascii_lowercase();
        return;
    }
    output.reserve(text.len());
    fold_changed_runs(text, output);
}

// Unchanged Unicode punctuation stays in the same copied span as its ASCII
// neighbours. Split output only where Unicode folding actually changes bytes.
fn fold_changed_runs(text: &str, output: &mut String) {
    let mut copied = 0;
    let mut offset = 0;
    while offset < text.len() {
        let remaining = &text[offset..];
        offset += ascii_prefix(remaining.as_bytes());
        if offset == text.len() {
            break;
        }
        let original = text[offset..].chars().next().unwrap();
        let mapped = match original {
            'İ' | 'ı' => 'i',
            'Ç' | 'ç' => 'c',
            'Ğ' | 'ğ' => 'g',
            'Ö' | 'ö' => 'o',
            'Ş' | 'ş' => 's',
            'Ü' | 'ü' => 'u',
            _ => original,
        };
        let mut lower = mapped.to_lowercase();
        let first = lower.next().unwrap();
        let second = lower.next();
        if first != original || second.is_some() {
            let start = output.len();
            output.push_str(&text[copied..offset]);
            output[start..].make_ascii_lowercase();
            output.push(first);
            output.extend(second);
            output.extend(lower);
            copied = offset + original.len_utf8();
        }
        offset += original.len_utf8();
    }
    let start = output.len();
    output.push_str(&text[copied..]);
    output[start..].make_ascii_lowercase();
}

#[cfg(test)]
mod scratch_fold_tests {
    #[test]
    fn unchanged_unicode_runs_keep_ascii_lowering_and_changed_scalar_boundaries() {
        let mut scratch = String::new();
        for punctuation in ["“”,—…", "🦀東京", "éjà", "\u{0307}\u{0345}", "", "€£§"]
        {
            for changed in ["İŞIK", "ȺΣẞK", "ÇĞÖÜı", "\u{1f88}", "A", ""] {
                for prefix in [0, 1, 7, 8, 31, 32, 33, 1023] {
                    let text = format!(
                        "{}{punctuation}ABC{punctuation}{changed}XYZ{punctuation}{changed}",
                        "A".repeat(prefix)
                    );
                    super::fold_into(&text, &mut scratch);
                    assert_eq!(scratch, super::fold(&text));
                }
            }
        }
    }
    #[test]
    fn wide_ascii_prefix_handles_each_lane_and_unaligned_tails() {
        for len in [31, 32, 33, 63, 64, 65, 95, 96, 97, 127, 128, 129] {
            for position in 0..=len {
                for high in [128, 195, 255] {
                    let mut bytes = vec![b'a'; len + 32];
                    if position < len {
                        bytes[32 + position] = high;
                    }
                    for alignment in 0..32 {
                        let slice = &bytes[alignment..32 + len];
                        assert_eq!(
                            super::ascii_prefix(slice),
                            slice
                                .iter()
                                .position(|b| !b.is_ascii())
                                .unwrap_or(slice.len())
                        );
                    }
                }
            }
        }
    }
    #[test]
    fn ascii_prefix_matches_byte_scan_at_every_alignment_and_boundary() {
        for len in 0..80 {
            for position in 0..=len {
                for high in 128..=255u8 {
                    let mut bytes = vec![b'a'; len + 8];
                    if position < len {
                        bytes[8 + position] = high;
                    }
                    for alignment in 0..8 {
                        let slice = &bytes[alignment..8 + len];
                        assert_eq!(
                            super::ascii_prefix(slice),
                            slice
                                .iter()
                                .position(|byte| !byte.is_ascii())
                                .unwrap_or(slice.len())
                        );
                    }
                }
            }
        }
    }
    #[test]
    fn query_scratch_fold_matches_every_unicode_scalar_and_reuse() {
        let all: String = (0..=0x10ffff).filter_map(char::from_u32).collect();
        let mut scratch = String::new();
        super::fold_into(&all, &mut scratch);
        assert_eq!(scratch, super::fold(&all));
        for text in ["ASCII I XYZ", "", "İŞ ÇĞÖÜ ı Σς K ẞ 🦀", "tiny"] {
            super::fold_into(text, &mut scratch);
            assert_eq!(scratch, super::fold(text));
        }
    }
}

pub(crate) fn grams(text: &str) -> BTreeSet<String> {
    let mut chars = text.chars();
    let (Some(mut a), Some(mut b)) = (chars.next(), chars.next()) else {
        return BTreeSet::new();
    };
    let mut windows = BTreeSet::new();
    for c in chars {
        // Queries split on Unicode whitespace, so these grams are never used.
        if !a.is_whitespace() && !b.is_whitespace() && !c.is_whitespace() {
            windows.insert([a, b, c]);
        }
        a = b;
        b = c;
    }
    windows
        .into_iter()
        .map(|w| w.into_iter().collect())
        .collect()
}

pub(crate) type PostingKey = u32;
mod posting;
pub(crate) use posting::Posting;
type FieldKey = (String, String, String, String);
type NumericKey = (String, String, String);

fn folded_capacity(len: usize) -> usize {
    if len == 0 {
        0
    } else {
        len.max(8).next_power_of_two()
    }
}

// Keep the scalar String's allocation class while replacing its CPU loop.
#[inline(never)]
fn fold_for_intake(text: &str) -> String {
    let mut output = String::with_capacity(folded_capacity(text.len()));
    fold_into(text, &mut output);
    let target = folded_capacity(output.len());
    if output.capacity() > target {
        output.shrink_to(target);
    }
    output
}

fn fold_body(text: &str) -> String {
    #[cfg(test)]
    {
        intake_fold_tests::normalize(text)
    }
    #[cfg(not(test))]
    {
        fold_for_intake(text)
    }
}

/// The index of one run being written: built once by `add_builder`, read
/// once in order by `visit_terms` when the run is written. Posting ids are
/// insertion slots; `checkpoint_ids` maps them to the run's record ids.
#[derive(Default)]
pub(crate) struct Index {
    pub scopes: BTreeMap<String, Posting>,
    pub collections: BTreeMap<(String, String), Posting>,
    pub exact: BTreeMap<FieldKey, Posting>,
    pub numeric: BTreeMap<NumericKey, BTreeMap<i64, Posting>>,
    pub links: BTreeMap<Key, Posting>,
    key_ids: BTreeMap<Arc<Key>, u32>,
    slots: Vec<Arc<Key>>,
    /// Distinct words per document, for the run's word dictionary.
    /// `None` when the run gets no dictionary (derived indexes off).
    pub(crate) words: Option<Words>,
}

fn add<K: Ord>(map: &mut BTreeMap<K, Posting>, index_key: K, key: PostingKey) {
    map.entry(index_key).or_default().insert(key);
}

impl Index {
    // Export the built dictionary without scanning document text.
    pub(crate) fn visit_terms(
        &self,
        mut emit: impl FnMut(crate::segment::Term, &Posting) -> crate::Result<()>,
    ) -> crate::Result<()> {
        use crate::segment::Term;
        for (scope, posting) in &self.scopes {
            emit(Term::Scope(scope.clone()), posting)?;
        }
        for ((scope, collection), posting) in &self.collections {
            emit(Term::Collection(scope.clone(), collection.clone()), posting)?;
        }
        for ((scope, collection, field, value), posting) in &self.exact {
            emit(
                Term::Exact(
                    scope.clone(),
                    collection.clone(),
                    field.clone(),
                    value.clone(),
                ),
                posting,
            )?;
        }
        for ((scope, collection, field), values) in &self.numeric {
            for (value, posting) in values {
                emit(
                    Term::Numeric(scope.clone(), collection.clone(), field.clone(), *value),
                    posting,
                )?;
            }
        }
        for (key, posting) in &self.links {
            emit(Term::Link(key.clone()), posting)?;
        }
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn disk_ids(
        &self,
        posting: &Posting,
        records: &BTreeMap<Key, u32>,
    ) -> crate::Result<Vec<u32>> {
        let mut ids = Vec::with_capacity(posting.len());
        for id in posting.iter() {
            let key = self
                .slots
                .get(id as usize)
                .ok_or_else(|| crate::Error::Corrupt("invalid delta posting slot".into()))?;
            ids.push(*records.get(key.as_ref()).ok_or_else(|| {
                crate::Error::Corrupt("delta posting absent from checkpoint".into())
            })?);
        }
        ids.sort_unstable();
        Ok(ids)
    }

    pub fn check_capacity(&self, additions: usize) -> crate::Result<()> {
        let required = self.slots.len().checked_add(additions);
        if required.is_none_or(|count| count as u128 > u32::MAX as u128 + 1) {
            return Err(crate::Error::Invalid(
                "delta posting ID capacity exceeded".into(),
            ));
        }
        Ok(())
    }

    pub(crate) fn add_builder(&mut self, stored: &StoredDocument) -> crate::Result<()> {
        let doc = &stored.document;
        if self.key_ids.contains_key(&doc.key) {
            return Err(crate::Error::Corrupt("duplicate delta index key".into()));
        }
        self.check_capacity(1)?;
        let posting_key = u32::try_from(self.slots.len())
            .map_err(|_| crate::Error::Invalid("delta posting ID capacity exceeded".into()))?;
        let key = Arc::new(doc.key.clone());
        self.key_ids.insert(key.clone(), posting_key);
        add(&mut self.scopes, key.scope.clone(), posting_key);
        add(
            &mut self.collections,
            (key.scope.clone(), key.collection.clone()),
            posting_key,
        );
        for (name, value) in &doc.fields {
            if value.is_array() || value.is_object() {
                continue;
            }
            add(
                &mut self.exact,
                (
                    key.scope.clone(),
                    key.collection.clone(),
                    name.clone(),
                    value.to_string(),
                ),
                posting_key,
            );
            if let Some(n) = value.as_i64() {
                let nk = (key.scope.clone(), key.collection.clone(), name.clone());
                add(self.numeric.entry(nk).or_default(), n, posting_key);
            }
        }
        for target in &doc.links {
            add(&mut self.links, target.clone(), posting_key);
        }
        // Text terms live in the run's word dictionary, not in this index.
        if let Some(words) = &mut self.words {
            words.add(&doc.title, &doc.text, posting_key)?;
        }
        self.slots.push(key);
        Ok(())
    }
    pub(crate) fn builder_memory_bytes(&self) -> usize {
        let post = |p: &Posting| p.heap_bytes();
        let key = |k: &Key| k.scope.capacity() + k.collection.capacity() + k.id.capacity();
        self.scopes
            .iter()
            .map(|(s, p)| 96 + s.capacity() + post(p))
            .sum::<usize>()
            + self
                .collections
                .iter()
                .map(|((s, c), p)| 120 + s.capacity() + c.capacity() + post(p))
                .sum::<usize>()
            + self
                .exact
                .iter()
                .map(|((s, c, f, v), p)| {
                    176 + s.capacity() + c.capacity() + f.capacity() + v.capacity() + post(p)
                })
                .sum::<usize>()
            + self
                .numeric
                .iter()
                .map(|((s, c, f), values)| {
                    144 + s.capacity()
                        + c.capacity()
                        + f.capacity()
                        + values.values().map(|p| 64 + post(p)).sum::<usize>()
                })
                .sum::<usize>()
            + self
                .links
                .iter()
                .map(|(k, p)| 144 + key(k) + post(p))
                .sum::<usize>()
            + self.key_ids.keys().map(|k| 144 + key(k)).sum::<usize>()
            + self.slots.capacity() * std::mem::size_of::<Option<(Arc<Key>, String)>>()
    }
}

#[cfg(test)]
mod builder_tests {
    use super::*;
    use crate::model::Document;
    #[test]
    fn capacity_and_duplicate_checks_leave_index_unchanged() {
        let mut index = Index::default();
        let stored = StoredDocument {
            version: 1,
            document: Document {
                key: Key::new("shared", "records", "0"),
                title: "0".into(),
                text: "test".into(),
                fields: [("day".into(), serde_json::json!(0))].into(),
                links: vec![Key::new("shared", "target", "a")],
            },
        };
        index.add_builder(&stored).unwrap();
        assert!(index.check_capacity(usize::MAX).is_err());
        assert!(index.add_builder(&stored).is_err());
        assert_eq!(index.slots.len(), 1);
        assert_eq!(index.scopes["shared"].len(), 1);
    }
}

#[cfg(test)]
#[path = "index/intake_fold_tests.rs"]
mod intake_fold_tests;

/// Bytes of document text the commit thread may hand to the word thread
/// before it waits; a larger document passes alone.
const WORDS_IN_FLIGHT: usize = 8 * 1024 * 1024;

/// Text bytes handed to the word thread and not yet indexed.
#[derive(Default)]
struct InFlight {
    bytes: std::sync::Mutex<usize>,
    done: std::sync::Condvar,
}

/// The word dictionary of a run being built: in this thread, or on a word
/// thread fed by the commit thread so that folding and the word table run
/// while the next documents are read and encoded.
pub(crate) enum Words {
    Inline(crate::segment::words_build::WordPairs),
    Thread(WordThread),
}

type WordJob = (u32, String, String);

/// A document with this title makes the word thread fail (tests only).
#[cfg(test)]
pub(crate) const WORD_THREAD_FAILURE: &str = "__siftwake_word_thread_failure__";

/// The word thread of one commit. Dropped without `finish` (an abandoned
/// commit), it closes the channel and waits, so the worker's scratch files
/// are gone when the commit returns.
pub(crate) struct WordThread {
    sender: Option<std::sync::mpsc::Sender<WordJob>>,
    handle: Option<std::thread::JoinHandle<crate::Result<crate::segment::words_build::WordPairs>>>,
    flight: Arc<InFlight>,
}

impl WordThread {
    fn join(&mut self) -> crate::Result<crate::segment::words_build::WordPairs> {
        drop(self.sender.take());
        self.handle
            .take()
            .ok_or_else(|| crate::Error::Invalid("word thread joined twice".into()))?
            .join()
            .map_err(|_| crate::Error::Invalid("word thread panicked".into()))?
    }
}

impl Drop for WordThread {
    fn drop(&mut self) {
        drop(self.sender.take());
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

impl Words {
    pub(crate) fn inline(dir: &std::path::Path) -> Self {
        Self::Inline(crate::segment::words_build::WordPairs::new(dir))
    }

    /// A word thread; `finish` joins it.
    pub(crate) fn thread(dir: &std::path::Path) -> crate::Result<Self> {
        let (sender, receiver) = std::sync::mpsc::channel::<WordJob>();
        let flight = Arc::new(InFlight::default());
        let worker_flight = flight.clone();
        let mut pairs = crate::segment::words_build::WordPairs::new(dir);
        let handle = std::thread::Builder::new()
            .name("siftwake-words".into())
            .spawn(move || {
                let mut result = Ok(());
                for (slot, title, text) in receiver {
                    if result.is_ok() {
                        result = pairs.add(&fold(&title), &fold_body(&text), slot);
                    }
                    #[cfg(test)]
                    if title == WORD_THREAD_FAILURE {
                        result = Err(crate::Error::Invalid("test word thread failure".into()));
                    }
                    // Release the bytes even after an error, so the commit
                    // thread never waits on a stopped worker.
                    let mut bytes = worker_flight.bytes.lock().unwrap();
                    *bytes -= title.len() + text.len();
                    worker_flight.done.notify_all();
                }
                result.map(|()| pairs)
            })?;
        Ok(Self::Thread(WordThread {
            sender: Some(sender),
            handle: Some(handle),
            flight,
        }))
    }

    fn add(&mut self, title: &str, text: &str, slot: u32) -> crate::Result<()> {
        match self {
            Self::Inline(pairs) => pairs.add(&fold(title), &fold_body(text), slot),
            Self::Thread(t) => {
                let len = title.len() + text.len();
                {
                    let mut bytes = t.flight.bytes.lock().unwrap();
                    while *bytes != 0 && *bytes + len > WORDS_IN_FLIGHT {
                        bytes = t.flight.done.wait(bytes).unwrap();
                    }
                    *bytes += len;
                }
                // A stopped worker reports its error at `finish`.
                if let Some(s) = &t.sender
                    && s.send((slot, title.to_owned(), text.to_owned())).is_err()
                {
                    *t.flight.bytes.lock().unwrap() -= len;
                }
                Ok(())
            }
        }
    }

    /// The finished word table: joins the word thread.
    pub(crate) fn finish(self) -> crate::Result<crate::segment::words_build::WordPairs> {
        match self {
            Self::Inline(pairs) => Ok(pairs),
            Self::Thread(mut t) => t.join(),
        }
    }
}
