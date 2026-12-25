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
    any_occurrence(text, term, |at| {
        (!check_before || !word(text[..at].chars().next_back()))
            && (!check_after || !word(text[at + term.len()..].chars().next()))
    })
}

/// Whether `judge` accepts the start of any occurrence of `term`.
/// `match_indices` skips an occurrence that overlaps the one before it: of
/// "0.0" in "10.0.0" it gives only the first, which starts inside a word. A
/// term of letters and digits needs no second look: such an occurrence always
/// follows a letter or digit of the term itself.
pub(crate) fn any_occurrence(text: &str, term: &str, judge: impl Fn(usize) -> bool) -> bool {
    if text.match_indices(term).any(|(at, _)| judge(at)) {
        return true;
    }
    let Some(first) = term.chars().next() else {
        return false;
    };
    if term.len() == first.len_utf8() || term.chars().all(char::is_alphanumeric) {
        return false;
    }
    let mut from = 0;
    while let Some(at) = text[from..].find(term) {
        if judge(from + at) {
            return true;
        }
        from += at + first.len_utf8();
    }
    false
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

/// Query scratch normalizer; identical to fold, without per-character Unicode
/// lowering for ASCII and without replacing the output allocation each time.
pub(crate) fn fold_into(text: &str, output: &mut String) {
    output.clear();
    if text.is_ascii() {
        output.push_str(text);
        output.make_ascii_lowercase();
        return;
    }
    fold_mixed(text, output);
}

/// Folded forms of the characters of two UTF-8 bytes, by the low bits of
/// those: how many bytes, then up to two of them. 0 for a longer form.
type TwoBytes = [[u8; 3]; 2048];
fn two_bytes() -> &'static TwoBytes {
    static FORMS: std::sync::OnceLock<Box<TwoBytes>> = std::sync::OnceLock::new();
    FORMS.get_or_init(|| {
        let mut forms = Box::new([[0; 3]; 2048]);
        for (n, form) in (0..).zip(forms.iter_mut()).skip(0x80) {
            let mut one = [0; 4];
            let folded = fold(char::from_u32(n).map_or("", |c| c.encode_utf8(&mut one)));
            if let 1..=2 = folded.len() {
                form[0] = folded.len() as u8;
                form[1..=folded.len()].copy_from_slice(folded.as_bytes());
            }
        }
        forms
    })
}
/// Eight bytes with their ASCII letters in lower case.
#[inline(always)]
fn lower_eight(word: u64) -> u64 {
    const ONES: u64 = 0x0101_0101_0101_0101;
    let low = word & (0x7f * ONES);
    // The high bit of each byte: from 'A' on, and not after 'Z'.
    let from = low + (0x80 - u64::from(b'A')) * ONES;
    let after = low + (0x7f - u64::from(b'Z')) * ONES;
    let upper = from & !after & !word & (0x80 * ONES);
    word | upper >> 2
}

/// Text is ASCII between single other letters: ASCII goes eight bytes at a
/// time, the letters of two bytes through a table.
fn fold_mixed(text: &str, output: &mut String) {
    let bytes = text.as_bytes();
    let forms = two_bytes();
    let mut out = std::mem::take(output).into_bytes();
    out.clear();
    // From `to` on there is always room for the bytes from `at` on.
    out.resize(bytes.len(), 0);
    let (mut at, mut to) = (0, 0);
    while at < bytes.len() {
        if let Some(eight) = bytes[at..].first_chunk::<8>() {
            let word = u64::from_le_bytes(*eight);
            out[to..to + 8].copy_from_slice(&lower_eight(word).to_le_bytes());
            let other = word & 0x8080_8080_8080_8080;
            if other == 0 {
                at += 8;
                to += 8;
                continue;
            }
            let ascii = other.trailing_zeros() as usize / 8;
            at += ascii;
            to += ascii;
        } else if bytes[at].is_ascii() {
            out[to] = bytes[at].to_ascii_lowercase();
            at += 1;
            to += 1;
            continue;
        }
        match bytes[at..] {
            [first @ 0xc2..=0xdf, second, ..] => {
                let form = forms[usize::from(first & 31) << 6 | usize::from(second & 63)];
                if form[0] != 0 {
                    out[to..to + 2].copy_from_slice(&form[1..]);
                    at += 2;
                    to += usize::from(form[0]);
                    continue;
                }
            }
            // Punctuation: quotes, dashes, dots.
            [0xe2, 0x80, last, ..] => {
                out[to..to + 3].copy_from_slice(&[0xe2, 0x80, last]);
                at += 3;
                to += 3;
                continue;
            }
            _ => {}
        }
        let Some(c) = text[at..].chars().next() else {
            break;
        };
        at += c.len_utf8();
        // No letter of three bytes or more is one of those `fold` maps.
        for c in c.to_lowercase() {
            let mut buffer = [0; 4];
            let folded = c.encode_utf8(&mut buffer).as_bytes();
            let needed = to + folded.len() + (bytes.len() - at);
            if needed > out.len() {
                out.resize(needed, 0);
            }
            out[to..to + folded.len()].copy_from_slice(folded);
            to += folded.len();
        }
    }
    out.truncate(to);
    *output = if simdutf8::basic::from_utf8(&out).is_ok() {
        // SAFETY: the bytes were just checked.
        unsafe { String::from_utf8_unchecked(out) }
    } else {
        fold(text)
    };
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
    fn letters_at_every_place_of_a_word_fold_the_same() {
        let mut scratch = String::new();
        for odd in [
            "Ş", "ı", "İ", "Ⱥ", "ẞ", "“", "–", "日", "🦀", "é", "Σ", "\u{80}",
        ] {
            for before in 0..20 {
                for after in 0..20 {
                    let text = format!(
                        "{}{odd}{}",
                        "[@AZz".repeat(4).split_at(before).0,
                        "Z`{a".repeat(5).split_at(after).0
                    );
                    super::fold_into(&text, &mut scratch);
                    assert_eq!(scratch, super::fold(&text));
                    let twice = text.repeat(3);
                    super::fold_into(&twice, &mut scratch);
                    assert_eq!(scratch, super::fold(&twice));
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

pub(crate) fn fold_body(text: &str) -> String {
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
        self.add_view(stored.document.view())
    }

    /// Index one document from its borrowed parts.
    pub(crate) fn add_view(&mut self, doc: crate::DocView<'_>) -> crate::Result<()> {
        if self.key_ids.contains_key(doc.key) {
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
        for (name, value) in doc.fields {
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
        for target in doc.links {
            add(&mut self.links, target.clone(), posting_key);
        }
        // Text terms live in the run's word dictionary, not in this index.
        if let Some(words) = &mut self.words {
            words.add(doc.title, doc.text, posting_key)?;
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

#[cfg(test)]
mod word_piece_tests {
    use super::{WORD_PIECE, fold, word_pieces};

    fn words(folded: &str) -> Vec<String> {
        folded
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .map(str::to_owned)
            .collect()
    }

    /// Each piece set rebuilds the text, keeps every piece within
    /// `WORD_PIECE` when a boundary byte is near, and yields the text's
    /// folded words in order.
    #[test]
    fn pieces_keep_text_and_folded_words_and_stay_bounded() {
        let vocab = [
            "İstanbul'un",
            "ŞİRKET",
            "ışık",
            "IŞIK",
            "東京",
            "c++",
            "3.5",
            "en-büyük",
            "Ankara'nın",
            "ẞK",
            "Σς",
            "\u{0130}\u{0307}",
            "z",
        ];
        let mut texts = vec![
            String::new(),
            "kısa".into(),
            // No ASCII boundary at all: one piece.
            "ş".repeat(WORD_PIECE),
            // A boundary only after the limit.
            format!("{} son", "ğ".repeat(WORD_PIECE)),
        ];
        // Boundaries right at, before and after the limit.
        for shift in [0, 1, 2, 3] {
            let head = "a".repeat(WORD_PIECE - 2 + shift);
            texts.push(format!("{head} İkinci parça ışık"));
        }
        let mut state = 3u64;
        for len in [WORD_PIECE / 2, WORD_PIECE * 3 + 17, WORD_PIECE * 9] {
            let mut text = String::new();
            while text.len() < len {
                state = state
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                text.push_str(vocab[(state >> 33) as usize % vocab.len()]);
                text.push(if state & 1 == 0 { ' ' } else { '\n' });
            }
            texts.push(text);
        }
        for text in &texts {
            let pieces: Vec<&str> = word_pieces(text).collect();
            assert_eq!(pieces.concat(), *text);
            assert!(pieces.iter().all(|p| !p.is_empty()));
            for piece in &pieces {
                let near = piece.as_bytes()[..piece.len().min(WORD_PIECE)]
                    .iter()
                    .any(|b| b.is_ascii() && !b.is_ascii_alphanumeric());
                assert!(piece.len() <= WORD_PIECE || !near, "{} bytes", piece.len());
            }
            let pieced: Vec<String> = pieces.iter().flat_map(|p| words(&fold(p))).collect();
            assert_eq!(pieced, words(&fold(text)));
        }
        assert_eq!(word_pieces(&"ş".repeat(WORD_PIECE)).count(), 1);
        assert!(word_pieces(&texts[texts.len() - 1]).count() > 9);
    }
}

/// Bytes of document text the commit thread may hand to the word thread
/// before it waits. Text goes over in pieces (`word_pieces`), so a large
/// document waits too.
const WORDS_IN_FLIGHT: usize = 8 * 1024 * 1024;

/// Text the word path copies and folds at a time.
pub(crate) const WORD_PIECE: usize = 64 * 1024;

/// Pieces of `text` whose folded words, in order, are the folded words of
/// `text`. Folding maps each character on its own, and an ASCII character
/// that is not a letter or digit folds to itself and ends a word, so a cut
/// after one never splits a word. A piece ends at the last such byte within
/// `WORD_PIECE` bytes; without one it runs to the next (or to the end).
fn word_pieces(text: &str) -> impl Iterator<Item = &str> {
    let boundary = |b: &u8| b.is_ascii() && !b.is_ascii_alphanumeric();
    let mut rest = text;
    std::iter::from_fn(move || {
        if rest.is_empty() {
            return None;
        }
        let bytes = rest.as_bytes();
        let cut = if bytes.len() <= WORD_PIECE {
            bytes.len()
        } else {
            match bytes[..WORD_PIECE].iter().rposition(boundary) {
                Some(at) => at + 1,
                None => bytes[WORD_PIECE..]
                    .iter()
                    .position(boundary)
                    .map_or(bytes.len(), |at| WORD_PIECE + at + 1),
            }
        };
        // `cut` follows an ASCII byte or is the end: a character boundary.
        let (piece, tail) = rest.split_at(cut);
        rest = tail;
        Some(piece)
    })
}

#[cfg(test)]
thread_local! {
    /// Largest title + text handed to a word thread by this thread.
    pub(crate) static LARGEST_WORD_JOB: std::cell::Cell<usize> =
        const { std::cell::Cell::new(0) };
}

/// Text bytes handed to the word threads and not yet indexed.
#[derive(Default)]
struct InFlight {
    /// Of each worker.
    bytes: std::sync::Mutex<[usize; WORD_WORKERS]>,
    done: std::sync::Condvar,
}

/// Most word threads of one commit.
const WORD_WORKERS: usize = 2;

/// Text waiting for the first word thread that starts the second: a commit
/// whose words keep up, or a small one, has one thread and one table.
const SECOND_WORKER: usize = if cfg!(test) { 1024 } else { 1024 * 1024 };

/// The word dictionary of a run being built: in this thread, or on word
/// threads fed by the commit thread so that folding and the word table run
/// while the next documents are read and encoded.
pub(crate) enum Words {
    Inline(crate::segment::words_build::WordPairs),
    Thread(WordThreads),
}

/// Slot, title and a piece of the text.
type WordJob = (u32, String, String);

/// A document with this title makes the word thread fail (tests only).
#[cfg(test)]
pub(crate) const WORD_THREAD_FAILURE: &str = "__siftwake_word_thread_failure__";

struct WordWorker {
    sender: std::sync::mpsc::Sender<WordJob>,
    handle: std::thread::JoinHandle<crate::Result<crate::segment::words_build::WordPairs>>,
}

/// The word threads of one commit; each document goes to one of them, and
/// `finish` joins their tables. Dropped without `finish` (an abandoned
/// commit), it closes the channels and waits, so the workers' scratch files
/// are gone when the commit returns.
pub(crate) struct WordThreads {
    dir: std::path::PathBuf,
    workers: Vec<WordWorker>,
    /// The worker of the document being handed over.
    current: usize,
    flight: Arc<InFlight>,
}

impl WordThreads {
    fn start(&mut self) -> crate::Result<()> {
        let (sender, receiver) = std::sync::mpsc::channel::<WordJob>();
        let flight = self.flight.clone();
        let at = self.workers.len();
        let mut pairs = crate::segment::words_build::WordPairs::new(&self.dir);
        let handle = std::thread::Builder::new()
            .name("siftwake-words".into())
            .spawn(move || {
                let mut result = Ok(());
                for (slot, title, text) in receiver {
                    if result.is_ok() {
                        result = pairs.add_part(&fold(&title), &fold_body(&text), slot);
                    }
                    #[cfg(test)]
                    if title == WORD_THREAD_FAILURE {
                        result = Err(crate::Error::Invalid("test word thread failure".into()));
                    }
                    // Release the bytes even after an error, so the commit
                    // thread never waits on a stopped worker.
                    flight.bytes.lock().unwrap()[at] -= title.len() + text.len();
                    flight.done.notify_all();
                }
                result.map(|()| pairs)
            })?;
        self.workers.push(WordWorker { sender, handle });
        Ok(())
    }

    /// Choose the worker of the next document: the one with less to do.
    fn next_document(&mut self) -> crate::Result<()> {
        let waiting = *self.flight.bytes.lock().unwrap();
        if self.workers.len() < WORD_WORKERS && waiting[0] >= SECOND_WORKER {
            self.start()?;
        }
        self.current = (0..self.workers.len())
            .min_by_key(|&at| waiting[at])
            .unwrap_or(0);
        Ok(())
    }

    /// Hand one piece to the document's worker, waiting while
    /// `WORDS_IN_FLIGHT` bytes are queued. A stopped worker reports its
    /// error at `finish`.
    fn send(&self, slot: u32, title: &str, text: &str) {
        let len = title.len() + text.len();
        {
            let mut bytes = self.flight.bytes.lock().unwrap();
            loop {
                let queued: usize = bytes.iter().sum();
                if queued == 0 || queued + len <= WORDS_IN_FLIGHT {
                    break;
                }
                bytes = self.flight.done.wait(bytes).unwrap();
            }
            bytes[self.current] += len;
        }
        #[cfg(test)]
        LARGEST_WORD_JOB.with(|n| n.set(n.get().max(len)));
        let job = (slot, title.to_owned(), text.to_owned());
        if self.workers[self.current].sender.send(job).is_err() {
            self.flight.bytes.lock().unwrap()[self.current] -= len;
        }
    }

    /// The table of every document. All workers are joined, also after an
    /// error of one.
    fn join(&mut self) -> crate::Result<crate::segment::words_build::WordPairs> {
        let (senders, handles): (Vec<_>, Vec<_>) = (self.workers.drain(..))
            .map(|w| (w.sender, w.handle))
            .unzip();
        drop(senders);
        let tables: Vec<_> = handles
            .into_iter()
            .map(|h| {
                h.join()
                    .map_err(|_| crate::Error::Invalid("word thread panicked".into()))?
            })
            .collect();
        let mut tables = tables.into_iter();
        let mut all = tables
            .next()
            .ok_or_else(|| crate::Error::Invalid("word thread joined twice".into()))??;
        for table in tables {
            all.join(table?)?;
        }
        Ok(all)
    }
}

impl Drop for WordThreads {
    fn drop(&mut self) {
        let _ = self.join();
    }
}

impl Words {
    pub(crate) fn inline(dir: &std::path::Path) -> Self {
        Self::Inline(crate::segment::words_build::WordPairs::new(dir))
    }

    /// Word threads; `finish` joins them.
    pub(crate) fn thread(dir: &std::path::Path) -> crate::Result<Self> {
        let mut threads = WordThreads {
            dir: dir.to_path_buf(),
            workers: Vec::new(),
            current: 0,
            flight: Arc::default(),
        };
        threads.start()?;
        Ok(Self::Thread(threads))
    }

    /// Add one document's words. The text is copied and folded a piece at a
    /// time, never whole: a large document costs no full copy of its text.
    fn add(&mut self, title: &str, text: &str, slot: u32) -> crate::Result<()> {
        if let Self::Thread(t) = self {
            t.next_document()?;
        }
        let mut pieces = word_pieces(text).peekable();
        let mut title = title;
        loop {
            // An empty text still carries the title.
            let piece = pieces.next().unwrap_or("");
            let last = pieces.peek().is_none();
            match self {
                Self::Inline(pairs) => pairs.add_part(&fold(title), &fold_body(piece), slot)?,
                Self::Thread(t) => t.send(slot, title, piece),
            }
            if last {
                return Ok(());
            }
            title = "";
        }
    }

    /// The finished word table: joins the word threads.
    pub(crate) fn finish(self) -> crate::Result<crate::segment::words_build::WordPairs> {
        match self {
            Self::Inline(pairs) => Ok(pairs),
            Self::Thread(mut t) => t.join(),
        }
    }
}
