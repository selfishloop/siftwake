//! Reference search: a plain scan written from docs/API.md, sharing no code
//! with the engine.
use siftwake::{Count, Database, Document, Hits, Key, Match, Page, Query, Sort, SortOrder};
use std::collections::BTreeMap;

pub fn fold(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        let c = match c {
            'I' | 'İ' | 'ı' => 'i',
            'Ş' | 'ş' => 's',
            'Ğ' | 'ğ' => 'g',
            'Ç' | 'ç' => 'c',
            'Ö' | 'ö' => 'o',
            'Ü' | 'ü' => 'u',
            c => c,
        };
        out.extend(c.to_lowercase());
    }
    out
}

fn found(text: &str, term: &str, how: Match) -> bool {
    let letter = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
    // A term that starts or ends with another character than a letter or digit
    // needs no word boundary there.
    let head = letter(term.chars().next());
    let tail = letter(term.chars().next_back());
    let mut from = 0;
    while let Some(at) = text[from..].find(term) {
        let at = from + at;
        let start = !head || !letter(text[..at].chars().next_back());
        let end = !tail || !letter(text[at + term.len()..].chars().next());
        if match how {
            Match::Substring => true,
            Match::Prefix => start,
            Match::Word => start && end,
        } {
            return true;
        }
        from = at + text[at..].chars().next().unwrap().len_utf8();
    }
    false
}

pub struct Row {
    pub title: String,
    pub text: String,
    pub document: Document,
    pub version: u64,
}
#[derive(Default)]
pub struct Model(pub BTreeMap<Key, Row>);
impl Model {
    pub fn put(&mut self, document: Document, version: u64) {
        let row = Row {
            title: fold(&document.title),
            text: fold(&document.text),
            version,
            document,
        };
        self.0.insert(row.document.key.clone(), row);
    }

    /// Every match in the requested order.
    pub fn matches(&self, q: &Query) -> Vec<&Row> {
        let terms: Vec<_> = q.text.split_whitespace().map(fold).collect();
        let keep = |row: &Row| {
            let d = &row.document;
            d.key.scope == q.scope
                && q.collection.as_ref().is_none_or(|c| *c == d.key.collection)
                && q.exact.iter().all(|(k, v)| d.fields.get(k) == Some(v))
                && q.ranges.iter().all(|r| {
                    (d.fields.get(&r.field).and_then(|v| v.as_i64()))
                        .is_some_and(|v| r.min <= v && v <= r.max)
                })
                && terms
                    .iter()
                    .all(|t| found(&row.title, t, q.matching) || found(&row.text, t, q.matching))
        };
        let rows: Vec<&Row> = self.0.values().collect();
        let part = rows.len().div_ceil(4).max(1);
        let mut out: Vec<&Row> = std::thread::scope(|s| {
            let jobs: Vec<_> = (rows.chunks(part))
                .map(|c| s.spawn(move || c.iter().copied().filter(|r| keep(r)).collect::<Vec<_>>()))
                .collect();
            jobs.into_iter().flat_map(|j| j.join().unwrap()).collect()
        });
        if let Sort::Field { name, order } = &q.sort {
            // Stable: ties stay in key order; documents without a value last.
            out.sort_by_key(|r| {
                let v = r.document.fields.get(name).and_then(|v| v.as_i64());
                match (v, order) {
                    (None, _) => (1, 0),
                    (Some(v), SortOrder::Asc) => (0, v),
                    (Some(v), SortOrder::Desc) => (0, -v),
                }
            });
        }
        out
    }

    /// `None` when the page is right.
    pub fn compare(&self, q: &Query, page: &Page) -> Option<String> {
        let all = self.matches(q);
        let want: Vec<_> = all.iter().skip(q.offset).take(q.limit).collect();
        if page.hits.len() != want.len() {
            return Some(format!(
                "{} hits, expected {} of {}",
                page.hits.len(),
                want.len(),
                all.len()
            ));
        }
        for (i, (hit, row)) in page.hits.iter().zip(&want).enumerate() {
            if hit.key != row.document.key || hit.version != row.version {
                return Some(format!(
                    "hit {i} is {}@{}, expected {}@{}",
                    hit.key.id, hit.version, row.document.key.id, row.version
                ));
            }
            if q.hits == Hits::Full && hit.document.as_ref() != Some(&row.document) {
                return Some(format!("hit {i} ({}) has other content", hit.key.id));
            }
        }
        let total = page.total.count();
        let right = if page.total.is_exact() {
            total == all.len()
        } else {
            q.count == Count::Fast && total <= all.len() && total >= want.len()
        };
        (!right).then(|| format!("total {:?}, expected {}", page.total, all.len()))
    }

    pub fn check(&self, db: &Database, q: &Query) -> Result<usize, String> {
        let page = db.search(q).map_err(|e| format!("{e} for {q:?}"))?;
        match self.compare(q, &page) {
            None => Ok(page.hits.len()),
            Some(e) => Err(format!("{e} for {q:?}")),
        }
    }
}
