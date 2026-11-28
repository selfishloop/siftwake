//! SQLite FTS5 arm for the word and prefix comparisons.
//!
//! Settings follow the earlier SQLite baselines: WAL, `synchronous=FULL`
//! (every commit is durable, like Siftwake's), 2 MiB page cache, no mmap,
//! file temp store. Documents live in an ordinary table; a contentless FTS5
//! table indexes the words of the folded title and text.
//!
//! A word is a run of letters and digits in the folded text
//! (`char::is_alphanumeric`), split in Rust exactly as the oracle splits it.
//! The words are joined by spaces, and the tokenizer treats every category
//! except separators as a token character, so FTS5 sees the same words.
//! Prefix queries use FTS5 `"term"*` without a prefix index (a term-range
//! scan, like the Tantivy arm).
use crate::churn::{self, Result};
use crate::{Matching, Page};
use rusqlite::{Connection, params};
use siftwake::{Document, Key};
use std::collections::BTreeMap;
use std::path::Path;

pub const FILE: &str = "sqlite.db";

pub fn connect(path: &Path) -> Result<Connection> {
    let db = Connection::open(path.join(FILE))?;
    db.execute_batch(
        "PRAGMA journal_mode=WAL; PRAGMA synchronous=FULL; PRAGMA cache_size=-2048;
         PRAGMA mmap_size=0; PRAGMA temp_store=FILE;",
    )?;
    Ok(db)
}

pub fn create(path: &Path) -> Result<Connection> {
    let db = connect(path)?;
    db.execute_batch(
        "CREATE TABLE docs(id INTEGER PRIMARY KEY, title TEXT NOT NULL, text TEXT NOT NULL,
             attributes BLOB NOT NULL);
         CREATE VIRTUAL TABLE search USING fts5(words, content='', detail=none, columnsize=0,
             tokenize=\"unicode61 remove_diacritics 0 categories 'L* N* M* P* S* C*'\");",
    )?;
    Ok(db)
}

/// Space-joined words of the folded title and text.
fn words(title: &str, text: &str) -> String {
    let mut out = String::with_capacity(title.len() + text.len() + 1);
    for folded in [churn::fold(title), churn::fold(text)] {
        for word in crate::words(&folded) {
            if !out.is_empty() {
                out.push(' ');
            }
            out.push_str(word);
        }
    }
    out
}

/// Insert inside the caller's transaction.
pub fn insert(db: &Connection, id: usize, doc: &Document) -> Result<()> {
    assert!(doc.key == churn::key(id), "key and id differ");
    let attributes = serde_json::to_vec(&(&doc.fields, &doc.links))?;
    db.prepare_cached("INSERT INTO docs(id, title, text, attributes) VALUES (?1, ?2, ?3, ?4)")?
        .execute(params![id as i64, doc.title, doc.text, attributes])?;
    db.prepare_cached("INSERT INTO search(rowid, words) VALUES (?1, ?2)")?
        .execute(params![id as i64, words(&doc.title, &doc.text)])?;
    Ok(())
}

/// Replace inside the caller's transaction. A contentless FTS5 table removes
/// a row with the `delete` command and the row's original words.
pub fn replace(db: &Connection, id: usize, doc: &Document) -> Result<()> {
    let (title, text): (String, String) = db
        .prepare_cached("SELECT title, text FROM docs WHERE id = ?1")?
        .query_row([id as i64], |r| Ok((r.get(0)?, r.get(1)?)))?;
    db.prepare_cached("INSERT INTO search(search, rowid, words) VALUES ('delete', ?1, ?2)")?
        .execute(params![id as i64, words(&title, &text)])?;
    let attributes = serde_json::to_vec(&(&doc.fields, &doc.links))?;
    let changed = db
        .prepare_cached("UPDATE docs SET title = ?2, text = ?3, attributes = ?4 WHERE id = ?1")?
        .execute(params![id as i64, doc.title, doc.text, attributes])?;
    assert_eq!(changed, 1);
    db.prepare_cached("INSERT INTO search(rowid, words) VALUES (?1, ?2)")?
        .execute(params![id as i64, words(&doc.title, &doc.text)])?;
    Ok(())
}

/// FTS5 merge to one b-tree and a truncating checkpoint.
pub fn maintain(db: &Connection) -> Result<()> {
    db.execute("INSERT INTO search(search) VALUES ('optimize')", [])?;
    db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| {
        r.get::<_, i64>(0)
    })?;
    Ok(())
}

fn fts_query(text: &str) -> Result<String> {
    let prefix = crate::matching() == Matching::Prefix;
    let mut parts = Vec::new();
    for term in text.split_whitespace().map(churn::fold) {
        if term.is_empty() || !term.chars().all(char::is_alphanumeric) {
            return Err(format!("query term {term:?} is not one word").into());
        }
        parts.push(if prefix {
            format!("\"{term}\"*")
        } else {
            format!("\"{term}\"")
        });
    }
    if parts.is_empty() {
        return Err("empty query".into());
    }
    Ok(parts.join(" AND "))
}

fn document(id: i64, title: String, text: String, attributes: &[u8]) -> Result<Document> {
    let (fields, links): (BTreeMap<String, serde_json::Value>, Vec<Key>) =
        serde_json::from_slice(attributes)?;
    Ok(Document {
        key: churn::key(id as usize),
        title,
        text,
        fields,
        links,
    })
}

pub fn search_with(
    db: &Connection,
    text: &str,
    offset: usize,
    limit: usize,
    capped: bool,
    full: bool,
) -> Result<Page> {
    assert!(crate::matching() != Matching::Substring);
    let query = fts_query(text)?;
    let mut hits = Vec::new();
    if full {
        let mut stmt = db.prepare_cached(
            "SELECT d.id, d.title, d.text, d.attributes FROM search JOIN docs d ON d.id = search.rowid
             WHERE search MATCH ?1 ORDER BY search.rowid LIMIT ?2 OFFSET ?3",
        )?;
        let mut rows = stmt.query(params![query, limit as i64, offset as i64])?;
        while let Some(row) = rows.next()? {
            let attributes: Vec<u8> = row.get(3)?;
            hits.push(document(
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                &attributes,
            )?);
        }
    } else {
        let mut stmt = db.prepare_cached(
            "SELECT rowid FROM search WHERE search MATCH ?1 ORDER BY rowid LIMIT ?2 OFFSET ?3",
        )?;
        let mut rows = stmt.query(params![query, limit as i64, offset as i64])?;
        while let Some(row) = rows.next()? {
            hits.push(Document {
                key: churn::key(row.get::<_, i64>(0)? as usize),
                title: String::new(),
                text: String::new(),
                fields: BTreeMap::new(),
                links: vec![],
            });
        }
    }
    let total = if capped {
        assert_eq!(offset, 0, "capped pages start at 0");
        hits.len()
    } else {
        db.prepare_cached("SELECT count(*) FROM search WHERE search MATCH ?1")?
            .query_row([&query], |r| r.get::<_, i64>(0))? as usize
    };
    Ok(Page { total, hits })
}

pub fn count(db: &Connection) -> Result<usize> {
    Ok(db.query_row("SELECT count(*) FROM docs", [], |r| r.get::<_, i64>(0))? as usize)
}

/// Full table read against the corpus, then SQLite's own checks.
pub fn verify_all(
    db: &Connection,
    mut expected: impl FnMut(usize) -> Result<Document>,
) -> Result<()> {
    let mut stmt = db.prepare("SELECT id, title, text, attributes FROM docs ORDER BY id")?;
    let mut rows = stmt.query([])?;
    let mut next = 0;
    while let Some(row) = rows.next()? {
        let id: i64 = row.get(0)?;
        assert_eq!(id as usize, next, "missing or extra SQLite row");
        let attributes: Vec<u8> = row.get(3)?;
        let doc = document(id, row.get(1)?, row.get(2)?, &attributes)?;
        assert!(doc == expected(next)?, "unexpected SQLite payload {next}");
        next += 1;
    }
    assert_eq!(next, crate::N);
    let check: String = db.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
    assert_eq!(check, "ok");
    db.execute("INSERT INTO search(search) VALUES ('integrity-check')", [])?;
    Ok(())
}

/// The plan SQLite chooses for a full page; logged once per matrix run.
pub fn plan(db: &Connection) -> Result<Vec<String>> {
    let mut stmt = db.prepare(
        "EXPLAIN QUERY PLAN SELECT d.id, d.title, d.text, d.attributes FROM search
         JOIN docs d ON d.id = search.rowid WHERE search MATCH ?1 ORDER BY search.rowid LIMIT 50",
    )?;
    let rows = stmt.query_map(["\"olduğu\""], |r| r.get::<_, String>(3))?;
    Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
}
