// Second experiment: instr.mjs plus FDB_EXP_WORDS_IN_COMMIT. Each commit
// builds its run's word dictionary and order cache before returning; each
// merge job builds them for its output before installing it. Counters split
// the dictionary build from the run reopen that follows it.
import fs from 'node:fs';
import { execFileSync } from 'node:child_process';
execFileSync('node', [new URL('./instr.mjs', import.meta.url).pathname.replace(/^\/([A-Za-z]:)/, '$1')], { stdio: 'inherit' });
function ed(f, pairs) {
  let s = fs.readFileSync(f, 'utf8'); const crlf = s.includes('\r\n'); s = s.replace(/\r\n/g, '\n');
  for (const [a, b] of pairs) { const n = s.split(a).length - 1; if (n !== 1) throw new Error(`${f}: ${n}x ${a.slice(0, 70)}`); s = s.replace(a, b); }
  if (crlf) s = s.replace(/\n/g, '\r\n'); fs.writeFileSync(f, s);
}
let sc = fs.readFileSync('src/stage_clock.rs', 'utf8');
sc += `pub fn words_in_commit() -> bool {
    static V: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *V.get_or_init(|| std::env::var_os("FDB_EXP_WORDS_IN_COMMIT").is_some())
}
`;
fs.writeFileSync('src/stage_clock.rs', sc);
ed('src/engine/derived.rs', [
  ['struct Wanted {', 'pub(super) struct Wanted {'],
  ['fn build(\n    dir: PathBuf,', 'pub(super) fn build(\n    dir: PathBuf,'],
  ['    fn wanted(&self) -> Wanted {', '    pub(super) fn wanted(&self) -> Wanted {'],
  ['    open_source_sealed(&dir, source)\n}', '    let _o = crate::stage_clock::start("x.reopen_after_words");\n    open_source_sealed(&dir, source)\n}'],
]);
ed('src/engine.rs', [
  ['        self.commit_streamed(mutations.into_iter().map(IntoMutation::into_mutation))\n',
   '        let sequence = self.commit_streamed(mutations.into_iter().map(IntoMutation::into_mutation))?;\n        if crate::stage_clock::words_in_commit() {\n            let _c = crate::stage_clock::start("x.commit_words_total");\n            self.drain_derived()?;\n        }\n        Ok(sequence)\n'],
  ['        let id = self.allocate()?;\n        let handle = std::thread::spawn(move || {\n            enter_background_lane();',
   '        let id = self.allocate()?;\n        let exp_wanted = self.wanted();\n        let handle = std::thread::spawn(move || {\n            enter_background_lane();'],
  ['            result.map(JobOutput::Replace)\n        });\n        self.job = Some(Job {\n            inputs: descriptors,',
   '            let result = result.and_then(|run| {\n                if crate::stage_clock::words_in_commit() {\n                    let _w = crate::stage_clock::start("x.merge_words_total");\n                    derived::build(dir.clone(), run.source.clone(), run.index.clone(), crate::segment::words_build::SORT_BUDGET, exp_wanted)\n                } else {\n                    Ok(run)\n                }\n            });\n            result.map(JobOutput::Replace)\n        });\n        self.job = Some(Job {\n            inputs: descriptors,'],
]);
