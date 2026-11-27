//!100k setup without ingest/open/query/RAM timing; only the requested mask pair.
use super::churn::{self, Corpus, Result, Row};
use siftwake::Database;
#[allow(unused_imports)]
use siftwake::diag::*;

pub fn run(mode: &str, path: &str) -> Result<()> {
    if std::env::var("FDB_SCALE_DOCUMENTS")? != "100000" {
        return Err("mask-only requires100k".into());
    }
    if mode == "mask-scale-prepare" {
        let mut c = Corpus::open()?;
        let mut db = Database::open(path)?;
        db.set_streamed_wal_layer(true)?;
        for first in (0..100000).step_by(500) {
            db.commit((first..first + 500).map(|id| {
                let row = Row {
                    body: id,
                    revision: 0,
                    version: 0,
                };
                c.document(id, &row)
                    .map(|document| siftwake::Mutation::Put {
                        document,
                        guard: siftwake::Guard::Any,
                    })
                    .map_err(|e| siftwake::Error::Invalid(e.to_string()))
            }))?;
            if (first + 500) % 10000 == 0 {
                churn::emit(
                    serde_json::json!({"phase":"mask_setup_progress","documents":first+500}),
                );
            }
        }
        db.maintain_idle()?;
        churn::emit(
            serde_json::json!({"phase":"mask_setup_complete","documents":100000,"not_an_ingest_benchmark":true}),
        );
        return Ok(());
    }
    if mode == "mask-scale-pair" {
        return Err("mask pair requires diagnostic bounded build".into());
    }
    Err("unknown mask-only mode".into())
}
