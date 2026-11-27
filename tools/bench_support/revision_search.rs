//! Read-only probes on the current fixed slot; never prepares a corpus or DB.
use super::{Engine, churn};
use churn::Result;

pub fn run(engine: &Engine, state: &str, mode: &str) -> Result<()> {
    let mut corpus = churn::Corpus::open()?;
    let model = churn::Model::load(state)?;
    if mode != "search-matrix" {
        return Err(format!("unknown search mode {mode}").into());
    }
    churn::emit(churn::matrix(
        engine,
        &mut corpus,
        &model,
        30,
        "revision-search",
    )?);
    Ok(())
}
