// Temporary counters for merge stages and derived builds, plus the
// FDB_EXP_NO_GRAMS switch (no text trigram terms in builder and checks).
// Applied to a clean tree; reverted with git checkout afterwards.
import fs from 'node:fs';
function ed(f, pairs) {
  let s = fs.readFileSync(f, 'utf8'); const crlf = s.includes('\r\n'); s = s.replace(/\r\n/g, '\n');
  for (const [a, b] of pairs) { const n = s.split(a).length - 1; if (n !== 1) throw new Error(`${f}: ${n}x ${a.slice(0, 70)}`); s = s.replace(a, b); }
  if (crlf) s = s.replace(/\n/g, '\r\n'); fs.writeFileSync(f, s);
}
const C = (v, n) => `let ${v} = crate::stage_clock::start("${n}");`;
fs.writeFileSync('src/stage_clock.rs', `//! Temporary stage counters (experiment only).
use std::{collections::BTreeMap, sync::Mutex, time::Instant};
static TOTALS: Mutex<BTreeMap<&'static str, (u128, u64)>> = Mutex::new(BTreeMap::new());
pub struct Guard(&'static str, Instant);
pub fn start(name: &'static str) -> Guard {
    Guard(name, Instant::now())
}
impl Drop for Guard {
    fn drop(&mut self) {
        let ns = self.1.elapsed().as_nanos();
        let mut t = TOTALS.lock().unwrap();
        let e = t.entry(self.0).or_insert((0, 0));
        e.0 += ns;
        e.1 += 1;
    }
}
/// {name: [ms, count]}
pub fn dump() -> String {
    let t = TOTALS.lock().unwrap();
    let parts: Vec<String> = t
        .iter()
        .map(|(k, (ns, n))| format!("\\"{k}\\":[{:.1},{n}]", *ns as f64 / 1e6))
        .collect();
    format!("{{{}}}", parts.join(","))
}
pub fn no_grams() -> bool {
    static V: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *V.get_or_init(|| std::env::var_os("FDB_EXP_NO_GRAMS").is_some())
}
`);
ed('src/lib.rs', [['mod engine;\n', 'mod engine;\n#[doc(hidden)]\npub mod stage_clock;\n']]);
ed('src/engine.rs', [
  ['            enter_background_lane();\n            #[cfg(test)]\n            test_jobs::wait(&dir);\n            let _writer = crate::access::WriterScope::enter();\n            let sequence = inputs.last().unwrap().source.sequence;\n            let maps = {\n                for run in &inputs {',
   '            enter_background_lane();\n            #[cfg(test)]\n            test_jobs::wait(&dir);\n            let _writer = crate::access::WriterScope::enter();\n            ' + C('_job', 'm.job') + '\n            let sequence = inputs.last().unwrap().source.sequence;\n            let maps = {\n                let _v = crate::stage_clock::start("m.verify_inputs");\n                for run in &inputs {'],
  ['                    run.index.verify_reuse()?;\n                }\n                let mut maps',
   '                    run.index.verify_reuse()?;\n                }\n                drop(_v);\n                ' + C('_m', 'm.maps') + '\n                let mut maps'],
  ['                    let stored = index.read_selected_document(slot)?;\n                    Ok(Change::Put { stored })',
   '                    let stored = { ' + C('_r', 'm.read_document') + ' index.read_selected_document(slot)? };\n                    Ok(Change::Put { stored })'],
  ['                    write_run_built(&dir, id, sequence, changes, |source| {\n                        let builder = reused_builder(&dir, source)?;',
   '                    let _w = crate::stage_clock::start("m.write_run_total");\n                    write_run_built(&dir, id, sequence, changes, |source| {\n                        let builder = { ' + C('_b', 'm.reread_source') + ' reused_builder(&dir, source)? };\n                        ' + C('_p', 'm.merge_postings_write_index')],
]);
ed('src/engine/derived.rs', [
  ['        crate::segment::words_build::build(&index, &words, binding, budget, |id, stored| {\n            if collect {',
   '        let _d = crate::stage_clock::start("d.words_and_order");\n        crate::segment::words_build::build(&index, &words, binding, budget, |id, stored| {\n            if collect {'],
]);
// No text trigrams: builder path, record path (terms) and body cache agree.
ed('src/index.rs', [
  ['fn builder_keys(title: &str, text: &str) -> Vec<u64> {\n', 'fn builder_keys(title: &str, text: &str) -> Vec<u64> {\n    if crate::stage_clock::no_grams() {\n        return Vec::new();\n    }\n'],
  ['        let value = BodyTerms {\n            grams: body_grams,', '        let body_grams = if crate::stage_clock::no_grams() { BTreeSet::new() } else { body_grams };\n        let value = BodyTerms {\n            grams: body_grams,'],
]);
ed('src/segment.rs', [
  ['    let title = grams(&fold(&d.title));\n    for gram in title.union(&body.grams) {', '    let title = if crate::stage_clock::no_grams() { BTreeSet::new() } else { grams(&fold(&d.title)) };\n    for gram in title.union(&body.grams) {'],
]);
ed('tools/native_tantivy/src/main.rs', [
  ['"commits_ms":commits,"bytes":size(path)?,"memory":memory()}),', '"commits_ms":commits,"bytes":size(path)?,"memory":memory(),\n        "stages":serde_json::from_str::<serde_json::Value>(&siftwake::stage_clock::dump())?}),'],
]);
