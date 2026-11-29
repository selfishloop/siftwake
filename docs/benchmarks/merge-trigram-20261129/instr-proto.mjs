// Third experiment: instr.mjs plus FDB_EXP_PROTO_WORDS, a prototype commit
// dictionary. Commit: words of the folded title and text collected from
// memory, sorted, one file <run>.wproto (word + packed slot list), synced.
// Merge: input files merged by word with the merge slot maps, no
// re-tokenizing; input files removed afterwards. No gram lists.
import fs from 'node:fs';
import { execFileSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
execFileSync('node', [fileURLToPath(new URL('./instr.mjs', import.meta.url))], { stdio: 'inherit' });
function ed(f, pairs) {
  let s = fs.readFileSync(f, 'utf8'); const crlf = s.includes('\r\n'); s = s.replace(/\r\n/g, '\n');
  for (const [a, b] of pairs) { const n = s.split(a).length - 1; if (n !== 1) throw new Error(`${f}: ${n}x ${a.slice(0, 70)}`); s = s.replace(a, b); }
  if (crlf) s = s.replace(/\n/g, '\r\n'); fs.writeFileSync(f, s);
}
const read = (name) => fs.readFileSync(fileURLToPath(new URL(name, import.meta.url)), 'utf8');
fs.appendFileSync('src/stage_clock.rs', `pub fn proto_words() -> bool {
    static V: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *V.get_or_init(|| std::env::var_os("FDB_EXP_PROTO_WORDS").is_some())
}
`);
ed('src/index.rs', [
  ['    pending_grams: BTreeMap<String, builder_grams::Pending>,\n}', '    pending_grams: BTreeMap<String, builder_grams::Pending>,\n    /// Prototype commit dictionary: folded word -> builder slots.\n    pub proto_words: std::collections::HashMap<String, Posting>,\n}'],
  ['        let packed = builder_keys(&title, &doc.text);\n', read('proto-collect.rs.txt')],
]);
ed('src/segment.rs', [
  ['        let remap = index.checkpoint_ids(records)?;\n        let mut postings = posting_output(&self.temporary)?;', read('proto-finish.rs.txt')],
]);
fs.appendFileSync('src/segment.rs', read('proto-io.rs.txt'));
ed('src/engine.rs', [
  ['            let result = {\n                {\n                    let _w = crate::stage_clock::start("m.write_run_total");',
   '            let proto_maps = maps.clone();\n            let proto_inputs: Vec<std::path::PathBuf> = inputs.iter().map(|r| r.source.path(&dir, "wproto")).collect();\n            let result = {\n                {\n                    let _w = crate::stage_clock::start("m.write_run_total");'],
  ['            result.map(JobOutput::Replace)\n        });\n        self.job = Some(Job {\n            inputs: descriptors,', read('proto-merge-call.rs.txt')],
]);
ed('src/engine.rs', [
  ['    pub fn commit<I>(&mut self, mutations: I) -> Result<u64>\n',
   `    /// Prototype check of every live run's .wproto against its documents.
    #[doc(hidden)]
    pub fn proto_check_all(&self) -> Result<(u64, u64, u64)> {
        let (mut runs, mut words, mut postings) = (0, 0, 0);
        for run in &self.runs {
            if run.source.kind != Kind::Run {
                continue;
            }
            let (w, p) = crate::segment::proto_check(&run.index, &run.source.path(&self.dir, "wproto"))?;
            runs += 1;
            words += w;
            postings += p;
        }
        Ok((runs, words, postings))
    }
    pub fn commit<I>(&mut self, mutations: I) -> Result<u64>
`],
]);
ed('tools/native_tantivy/src/main.rs', [
  ['    emit(json!({"mode":"verify_all","arm":arm.name(),"documents":N,"oracle":true}));',
   '    if std::env::var_os("FDB_EXP_PROTO_WORDS").is_some() {\n        let db = Database::open(path)?;\n        let (runs, words, postings) = db.proto_check_all()?;\n        emit(json!({"mode":"proto_check","runs":runs,"words":words,"postings":postings}));\n    }\n    emit(json!({"mode":"verify_all","arm":arm.name(),"documents":N,"oracle":true}));'],
]);
