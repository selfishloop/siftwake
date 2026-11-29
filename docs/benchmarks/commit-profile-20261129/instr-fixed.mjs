// Temporary counters for the fixed (non-dictionary) commit costs: run index
// directory, records, sync and reopen; source write and checksum; run open.
// Background (merge) threads count under a ".bg" suffix. Applied to the
// working tree and removed by restoring the backed-up files.
import fs from 'node:fs';
function ed(f, pairs) {
  let s = fs.readFileSync(f, 'utf8'); const crlf = s.includes('\r\n'); s = s.replace(/\r\n/g, '\n');
  for (const [a, b] of pairs) { const n = s.split(a).length - 1; if (n !== 1) throw new Error(`${f}: ${n}x ${a.slice(0, 70)}`); s = s.replace(a, b); }
  if (crlf) s = s.replace(/\n/g, '\r\n'); fs.writeFileSync(f, s);
}
const C = (v, n) => `let ${v} = crate::stage_clock::start("${n}");`;
fs.writeFileSync('src/stage_clock.rs', `//! Temporary stage counters (experiment only).
use std::{cell::Cell, collections::BTreeMap, sync::Mutex, time::Instant};
static TOTALS: Mutex<BTreeMap<String, (u128, u64)>> = Mutex::new(BTreeMap::new());
thread_local! { static BG: Cell<bool> = const { Cell::new(false) }; }
pub fn mark_background() {
    BG.with(|b| b.set(true));
}
pub struct Guard(&'static str, Instant);
pub fn start(name: &'static str) -> Guard {
    Guard(name, Instant::now())
}
impl Drop for Guard {
    fn drop(&mut self) {
        let ns = self.1.elapsed().as_nanos();
        let key = if BG.with(Cell::get) { format!("{}.bg", self.0) } else { self.0.to_owned() };
        let mut t = TOTALS.lock().unwrap();
        let e = t.entry(key).or_insert((0, 0));
        e.0 += ns;
        e.1 += 1;
    }
}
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
ed('src/segment.rs', [
  ['        let remap = index.checkpoint_ids(records)?;', '        let _ft = crate::stage_clock::start("f.terms");\n        let remap = index.checkpoint_ids(records)?;'],
  ['        })?;\n        self.finish_directory(postings)\n    }\n\n    fn finish_directory', '        })?;\n        drop(_ft);\n        ' + C('_fd', 'f.directory') + '\n        self.finish_directory(postings)\n    }\n\n    fn finish_directory'],
  ['        let encoded: Result<()> = (|| {', '        let _dw = crate::stage_clock::start("d.write");\n        let encoded: Result<()> = (|| {'],
  ['        let checksum = { prefix_crc(writer.get_mut(), end)? };', '        drop(_dw);\n        let checksum = { ' + C('_dc', 'd.crc') + ' prefix_crc(writer.get_mut(), end)? };'],
  ['        if let Some(p) = pages.take().filter(|_| !pages_failed) {', '        let _dp = crate::stage_clock::start("d.pages_finish");\n        if let Some(p) = pages.take().filter(|_| !pages_failed) {'],
  ['            writer.get_ref().sync_all()?;', '            drop(_dp);\n            ' + C('_ds', 'd.sync') + '\n            writer.get_ref().sync_all()?;'],
  ['        let index = DiskIndex::open(&self.temporary, None)?;', '        let index = { ' + C('_do', 'd.reopen') + ' DiskIndex::open(&self.temporary, None)? };'],
]);
ed('src/engine.rs', [
  ['        self.commit_streamed(mutations.into_iter().map(IntoMutation::into_mutation))\n',
   '        ' + C('_c', 'c.total') + '\n        self.commit_streamed(mutations.into_iter().map(IntoMutation::into_mutation))\n'],
  ['        let checksum = format::prefix_crc(&mut file, source.end)?;', '        let checksum = { ' + C('_oc', 'o.source_crc') + ' format::prefix_crc(&mut file, source.end)? };'],
  ['        index.enable_paging(&target)?;', '        { ' + C('_op', 'o.paging') + ' index.enable_paging(&target)?; }'],
  ['        index.bind_text_source(source.path(dir, "fdb"), file)?;', '        { ' + C('_ob', 'o.bind') + ' index.bind_text_source(source.path(dir, "fdb"), file)?; }'],
  ['        attach_words(dir, &source, &mut index);', '        { ' + C('_oa', 'o.attach') + ' attach_words(dir, &source, &mut index); }'],
  ['    format::append_checkpoint_changes_with(&mut file, sequence, changes, written)?;', '    { ' + C('_sa', 's.append') + ' format::append_checkpoint_changes_with(&mut file, sequence, changes, written)?; }'],
  ['    source.checksum = format::prefix_crc(&mut file, source.end)?;', '    source.checksum = { ' + C('_sc', 's.crc') + ' format::prefix_crc(&mut file, source.end)? };'],
  ['    let index = prepare(&source, builder)?;\n    open_source_built(dir, source, index)\n}',
   '    let index = { ' + C('_rp', 'r.prepare') + ' prepare(&source, builder)? };\n    ' + C('_ro', 'r.open') + '\n    open_source_built(dir, source, index)\n}'],
  ['        let handle = std::thread::spawn(move || {\n            enter_background_lane();\n            #[cfg(test)]\n            test_jobs::wait(&dir);\n            let _writer = crate::access::WriterScope::enter();\n            let sequence = inputs.last().unwrap().source.sequence;',
   '        let handle = std::thread::spawn(move || {\n            enter_background_lane();\n            crate::stage_clock::mark_background();\n            #[cfg(test)]\n            test_jobs::wait(&dir);\n            let _writer = crate::access::WriterScope::enter();\n            let sequence = inputs.last().unwrap().source.sequence;'],
]);
ed('tools/native_tantivy/src/main.rs', [
  ['"commits_ms":commits,"bytes":size(path)?,"memory":memory()}),', '"commits_ms":commits,"bytes":size(path)?,"memory":memory(),\n        "stages":serde_json::from_str::<serde_json::Value>(&siftwake::stage_clock::dump())?}),'],
]);
