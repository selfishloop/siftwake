// Temporary per-stage counters for the commit path (engine after step 2).
// Applied to the working tree and removed by restoring the backed-up files.
// Counters sum the wall time of the calling thread; nested stages overlap.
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
`);
ed('src/lib.rs', [['mod engine;\n', 'mod engine;\n#[doc(hidden)]\npub mod stage_clock;\n']]);
ed('src/engine.rs', [
  ['        self.commit_streamed(mutations.into_iter().map(IntoMutation::into_mutation))\n',
   '        ' + C('_c', 'c.total') + '\n        self.commit_streamed(mutations.into_iter().map(IntoMutation::into_mutation))\n'],
  ['    let source = write_source(dir, id, sequence, changes, |offset, change, payload| {',
   '    let _rs = crate::stage_clock::start("r.source");\n    let source = write_source(dir, id, sequence, changes, |offset, change, payload| {'],
  ['    let builder = Builder::from_written(',
   '    drop(_rs);\n    ' + C('_rf', 'r.from_written') + '\n    let builder = Builder::from_written('],
  ['    let index = prepare(&source, builder)?;\n    open_source_built(dir, source, index)\n}',
   '    drop(_rf);\n    let index = { ' + C('_rp', 'r.prepare') + ' prepare(&source, builder)? };\n    ' + C('_ro', 'r.open') + '\n    open_source_built(dir, source, index)\n}'],
  ['    let ids = index.checkpoint_ids(records)?;\n    let mut groups = words.into_groups(ids.map())?;',
   '    let _wg = crate::stage_clock::start("w.ids_sort");\n    let ids = index.checkpoint_ids(records)?;\n    let mut groups = words.into_groups(ids.map())?;\n    drop(_wg);\n    ' + C('_ww', 'w.write')],
]);
ed('src/engine/streamed.rs', [
  ['        let bytes = { crate::binary_batch::entry(&change)? };', '        let bytes = { ' + C('_e', 'c.encode') + ' crate::binary_batch::entry(&change)? };'],
  ['        self.file.as_mut().unwrap().write_all(&bytes)?;', '        { ' + C('_s', 'c.stage_write') + ' self.file.as_mut().unwrap().write_all(&bytes)?; }'],
  ['            let old = { self.version(key)? };', '            let old = { ' + C('_v', 'c.version') + ' self.version(key)? };'],
  ['                    index.add_builder(&stored)?;\n                    if crate::payload', '                    { ' + C('_a', 'c.add_builder') + ' index.add_builder(&stored)?; }\n                    if crate::payload'],
  ['            self.index.add_builder(stored)?;', '            { ' + C('_a', 'c.add_builder') + ' self.index.add_builder(stored)?; }'],
  ['                stage.append(&mut self.log)?;\n            }\n            let id = self.allocate()?;', '                ' + C('_w', 'c.wal_append') + '\n                stage.append(&mut self.log)?;\n            }\n            let id = self.allocate()?;'],
  ['                    let built = builder.finish_delta(&stage.index, &records)?;', '                    let built = { ' + C('_f', 'r.finish_delta') + ' builder.finish_delta(&stage.index, &records)? };'],
  ['            drop(run_phase);\n            let id = self.allocate()?;', '            drop(run_phase);\n            ' + C('_p', 'c.after_run') + '\n            let id = self.allocate()?;'],
]);
ed('src/index.rs', [
  ['            words.add(&fold(&doc.title), &fold_body(&doc.text), posting_key)?;',
   '            let (t, b) = { ' + C('_f', 'a.fold') + ' (fold(&doc.title), fold_body(&doc.text)) };\n            ' + C('_w', 'a.words') + '\n            words.add(&t, &b, posting_key)?;'],
]);
ed('src/segment/words_build.rs', [
  [`        let mut tokens: Vec<&str> = super::words::words_of(title)
            .chain(super::words::words_of(text))
            .collect();
        tokens.sort_unstable();
        tokens.dedup();
        for token in tokens {`, `        let split = crate::stage_clock::start("w.split");
        let mut tokens: Vec<&str> = super::words::words_of(title)
            .chain(super::words::words_of(text))
            .collect();
        drop(split);
        let sort = crate::stage_clock::start("w.sort_dedup");
        tokens.sort_unstable();
        tokens.dedup();
        drop(sort);
        let _push = crate::stage_clock::start("w.push");
        for token in tokens {`],
]);
ed('tools/native_tantivy/src/main.rs', [
  ['"commits_ms":commits,"bytes":size(path)?,"memory":memory()}),', '"commits_ms":commits,"bytes":size(path)?,"memory":memory(),\n        "stages":serde_json::from_str::<serde_json::Value>(&siftwake::stage_clock::dump())?}),'],
]);
