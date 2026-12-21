//! Tantivy with the documents stored, an upsert by ID and a commit per batch.
//! One indexing thread, as the other engines have one writer. Its first pages
//! are the best BM25 scores, not the first in ID order as in the other two.
use crate::{Result, perf::Engine, perf::How};
use serde_json::Value;
use std::{ops::Bound, path::Path};
use tantivy::{
    Index, IndexReader, IndexWriter, Order, ReloadPolicy, TantivyDocument, Term,
    collector::{Count, TopDocs},
    query::{BooleanQuery, FuzzyTermQuery, Occur, Query, RangeQuery, TermQuery},
    schema::{FAST, Field, INDEXED, IndexRecordOption, STORED, STRING, Schema, TEXT},
};

const WRITER_BYTES: usize = 64 << 20;

pub struct Tantivy {
    index: Index,
    writer: Option<IndexWriter>,
    reader: IndexReader,
    id: Field,
    title: Field,
    body: Field,
    collection: Field,
    fields: Field,
    mtime: Field,
    size: Field,
}
impl Tantivy {
    pub fn open(dir: &Path) -> Result<Self> {
        std::fs::create_dir_all(dir)?;
        let mut s = Schema::builder();
        let id = s.add_u64_field("id", INDEXED | FAST | STORED);
        let title = s.add_text_field("title", TEXT | STORED);
        let body = s.add_text_field("body", TEXT | STORED);
        let collection = s.add_text_field("collection", STRING | STORED);
        let fields = s.add_text_field("fields", STORED);
        let mtime = s.add_i64_field("mtime", FAST);
        let size = s.add_i64_field("size", FAST);
        let index =
            Index::open_or_create(tantivy::directory::MmapDirectory::open(dir)?, s.build())?;
        let reader = index
            .reader_builder()
            .reload_policy(ReloadPolicy::Manual)
            .try_into()?;
        Ok(Self {
            index,
            writer: None,
            reader,
            id,
            title,
            body,
            collection,
            fields,
            mtime,
            size,
        })
    }
    fn writer(&mut self) -> Result<&mut IndexWriter> {
        if self.writer.is_none() {
            self.writer = Some(self.index.writer_with_num_threads(1, WRITER_BYTES)?);
        }
        Ok(self.writer.as_mut().unwrap())
    }
    fn either(&self, make: impl Fn(Term) -> Box<dyn Query>, term: &str) -> BooleanQuery {
        let of = |f| (Occur::Should, make(Term::from_field_text(f, term)));
        BooleanQuery::new(vec![of(self.title), of(self.body)])
    }
}
impl Drop for Tantivy {
    fn drop(&mut self) {
        if let Some(writer) = self.writer.take() {
            let _ = writer.wait_merging_threads();
        }
    }
}
impl Engine for Tantivy {
    fn commit(&mut self, docs: &[siftwake::Document]) -> Result<()> {
        let (id, title, body, collection, fields, mtime, size) = (
            self.id,
            self.title,
            self.body,
            self.collection,
            self.fields,
            self.mtime,
            self.size,
        );
        let writer = self.writer()?;
        for d in docs {
            let key: u64 = d.key.id.parse()?;
            writer.delete_term(Term::from_field_u64(id, key));
            let mut out = TantivyDocument::new();
            out.add_u64(id, key);
            out.add_text(title, &d.title);
            out.add_text(body, &d.text);
            out.add_text(collection, &d.key.collection);
            out.add_text(fields, serde_json::to_string(&d.fields)?);
            if let Some(v) = d.fields.get("mtime").and_then(Value::as_i64) {
                out.add_i64(mtime, v);
            }
            if let Some(v) = d.fields.get("size").and_then(Value::as_i64) {
                out.add_i64(size, v);
            }
            writer.add_document(out)?;
        }
        writer.commit()?;
        Ok(())
    }
    /// One segment, like the optimize of FTS5.
    fn finish(&mut self) -> Result<()> {
        self.writer()?;
        self.writer.take().unwrap().wait_merging_threads()?;
        let ids = self.index.searchable_segment_ids()?;
        let writer = self.writer()?;
        if ids.len() > 1 {
            writer.merge(&ids).wait()?;
        }
        writer.garbage_collect_files().wait()?;
        self.writer.take().unwrap().wait_merging_threads()?;
        self.reader.reload()?;
        Ok(())
    }
    fn query(&self, term: &str, how: How) -> Result<(usize, Option<usize>)> {
        let searcher = self.reader.searcher();
        let word =
            |t| -> Box<dyn Query> { Box::new(TermQuery::new(t, IndexRecordOption::WithFreqs)) };
        let query = match how {
            How::Substring => return Err("no substring index".into()),
            How::Prefix => self.either(
                |t| Box::new(FuzzyTermQuery::new_prefix(t, 0, true)),
                &term[..term.len() - 2],
            ),
            How::Filter => BooleanQuery::new(vec![
                (
                    Occur::Must,
                    Box::new(self.either(word, term)) as Box<dyn Query>,
                ),
                (
                    Occur::Must,
                    Box::new(RangeQuery::new(
                        Bound::Included(Term::from_field_i64(self.size, 1 << 29)),
                        Bound::Unbounded,
                    )),
                ),
            ]),
            _ => self.either(word, term),
        };
        let top = TopDocs::with_limit(how.limit());
        // The keys of the page, as the other engines return them.
        let keys = |found: Vec<tantivy::DocAddress>| -> Result<usize> {
            for a in &found {
                let ids = searcher
                    .segment_reader(a.segment_ord)
                    .fast_fields()
                    .u64("id")?;
                std::hint::black_box(ids.first(a.doc_id));
            }
            Ok(found.len())
        };
        Ok(match how {
            How::Count => {
                let (found, total) = searcher.search(&query, &(top.order_by_score(), Count))?;
                (keys(found.into_iter().map(|r| r.1).collect())?, Some(total))
            }
            How::Newest => {
                let found = searcher.search(
                    &query,
                    &top.order_by_fast_field::<i64>("mtime", Order::Desc),
                )?;
                (keys(found.into_iter().map(|r| r.1).collect())?, None)
            }
            _ => {
                let found = searcher.search(&query, &top.order_by_score())?;
                (keys(found.into_iter().map(|r| r.1).collect())?, None)
            }
        })
    }
}
