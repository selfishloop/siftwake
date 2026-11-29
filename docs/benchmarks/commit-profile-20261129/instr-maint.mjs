// Run after instr-fixed.mjs: counters for maintain_idle steps and merge jobs.
import fs from 'node:fs';
function ed(f, pairs) {
  let s = fs.readFileSync(f, 'utf8'); const crlf = s.includes('\r\n'); s = s.replace(/\r\n/g, '\n');
  for (const [a, b] of pairs) { const n = s.split(a).length - 1; if (n !== 1) throw new Error(`${f}: ${n}x ${a.slice(0, 70)}`); s = s.replace(a, b); }
  if (crlf) s = s.replace(/\n/g, '\r\n'); fs.writeFileSync(f, s);
}
const C = (v, n) => `let ${v} = crate::stage_clock::start("${n}");`;
ed('src/engine.rs', [
  [`    pub fn maintain_idle(&mut self) -> Result<Stats> {
        self.flush()?;
        self.wait_for_compaction()?;
        while self.start_compaction()? {
            self.wait_for_compaction()?;
        }
        self.collect_finished_derived()?;`, `    pub fn maintain_idle(&mut self) -> Result<Stats> {
        { ${C('_a', 'm.flush')} self.flush()?; }
        { ${C('_b', 'm.wait_running')} self.wait_for_compaction()?; }
        {
            ${C('_c', 'm.final_merges')}
            while self.start_compaction()? {
                self.wait_for_compaction()?;
            }
        }
        self.collect_finished_derived()?;`],
  [`        {
            self.check_integrity_sealing(true)?;
        }
        crate::reclaim::collect_open_temporaries(&self.dir)?;`, `        {
            ${C('_d', 'm.integrity_seal')}
            self.check_integrity_sealing(true)?;
        }
        ${C('_e', 'm.collect')}
        crate::reclaim::collect_open_temporaries(&self.dir)?;`],
  ['                for run in &inputs {', '                let _v = crate::stage_clock::start("j.verify_inputs");\n                for run in &inputs {'],
  ['                    run.index.verify_reuse()?;\n                }', '                    run.index.verify_reuse()?;\n                }\n                drop(_v);'],
  ['                    let stored = index.read_selected_document(slot)?;', `                    let stored = { ${C('_r', 'j.read_document')} index.read_selected_document(slot)? };`],
  ['                        let builder = reused_builder(&dir, source)?;', `                        let builder = { ${C('_rb', 'j.reread_source')} reused_builder(&dir, source)? };`],
  ['                        let built = builder.finish_reused(&paired)?;', `                        let built = { ${C('_fr', 'j.postings_index')} builder.finish_reused(&paired)? };`],
  ['                            write_merged_words(&dir, source, &built, &inputs, &maps)?;', `                            { ${C('_mw', 'j.words')} write_merged_words(&dir, source, &built, &inputs, &maps)?; }`],
]);
