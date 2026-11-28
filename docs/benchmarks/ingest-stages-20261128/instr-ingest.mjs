import fs from 'node:fs';
function ed(f, pairs) {
  let s = fs.readFileSync(f, 'utf8'); const crlf = s.includes('\r\n'); s = s.replace(/\r\n/g, '\n');
  for (const [a, b] of pairs) { const n = s.split(a).length - 1; if (n !== 1) throw new Error(`${f}: ${n}x ${a.slice(0, 60)}`); s = s.replace(a, b); }
  if (crlf) s = s.replace(/\n/g, '\r\n'); fs.writeFileSync(f, s);
}
const C = (n) => `let _clk = crate::stage_clock::start("${n}");`;
ed('src/lib.rs', [['mod engine;\n', 'mod engine;\n#[doc(hidden)]\npub mod stage_clock;\n']]);
ed('src/engine/streamed.rs', [
  ['            let old = { self.version(key)? };', '            let old = { let _clk = crate::stage_clock::start("c.version"); self.version(key)? };'],
  ['            stage.push(match mutation {', '            let _clk = crate::stage_clock::start("c.push");\n            stage.push(match mutation {'],
  ['        stage.finish(sequence)?;\n        drop(stage_profile);', '        { ' + C('c.stage_finish') + ' stage.finish(sequence)?; }\n        drop(stage_profile);'],
  ['            self.preempt_revision_work()?;\n            self.drain_for_large_commit()?;', '            ' + C('c.drain') + '\n            self.preempt_revision_work()?;\n            self.drain_for_large_commit()?;'],
  ['            self.flush()?;\n        }\n        {\n            let _phase = super::profile::phase(\n                self.write_profile.is_some(),\n                "stream.post_flush_drain",', '            ' + C('c.flush1') + '\n            self.flush()?;\n        }\n        {\n            let _phase = super::profile::phase(\n                self.write_profile.is_some(),\n                "stream.post_flush_drain",'],
  ['            crate::write_budget::WorkingScope::streamed()?\n', '            ' + C('c.intake_wait') + '\n            crate::write_budget::WorkingScope::streamed()?\n'],
  ['        stage.index.seal_builder();', '        { ' + C('c.seal_builder') + ' stage.index.seal_builder(); }'],
  ['            self.flush()?;\n            self.drain_for_large_commit()?;\n        }\n        let result', '            ' + C('c.flush2') + '\n            self.flush()?;\n            self.drain_for_large_commit()?;\n        }\n        let result'],
  ['                stage.append(&mut self.log)?;\n            }\n            let id = self.allocate()?;', '                ' + C('c.wal_append') + '\n                stage.append(&mut self.log)?;\n            }\n            let id = self.allocate()?;'],
  ['            let run = write_run_built(', '            let _clk_run = crate::stage_clock::start("c.run_write");\n            let run = write_run_built('],
  ['                reused_builder(&self.dir, source)?.finish_delta(&stage.index, &records)', '                let b = { ' + C('r.reused_builder') + ' reused_builder(&self.dir, source)? };\n                ' + C('r.finish_delta') + '\n                b.finish_delta(&stage.index, &records)'],
  ['            drop(run_phase);', '            drop(run_phase);\n            drop(_clk_run);\n            let _clk_pub = crate::stage_clock::start("c.manifest_publish");'],
  ['                self.refresh_snapshots()?;\n            }\n            let _phase = super::profile::phase(\n                self.write_profile.is_some(),\n                "stream.reclaim",', '                ' + C('c.snapshots') + '\n                self.refresh_snapshots()?;\n            }\n            let _clk = crate::stage_clock::start("c.reclaim");\n            let _phase = super::profile::phase(\n                self.write_profile.is_some(),\n                "stream.reclaim",'],
  ['            self.start_compaction_mode(true)?;\n        }\n        result', '            ' + C('c.compaction_start') + '\n            self.start_compaction_mode(true)?;\n        }\n        result'],
]);
ed('src/engine/streamed.rs', [
  ['                    index.add_builder(&stored)?;\n                    if crate::payload', '                    { ' + C('c.add_builder') + ' index.add_builder(&stored)?; }\n                    if crate::payload'],
  ['            self.index.add_builder(stored)?;', '            { ' + C('c.add_builder') + ' self.index.add_builder(stored)?; }'],
  ['        let bytes = { crate::binary_batch::entry(&change)? };', '        let bytes = { ' + C('c.encode') + ' crate::binary_batch::entry(&change)? };'],
  ['        self.file.as_mut().unwrap().write_all(&bytes)?;', '        { ' + C('c.stage_write') + ' self.file.as_mut().unwrap().write_all(&bytes)?; }'],
  ['            wal.sync_all()?;', '            ' + C('c.wal_fsync') + ' wal.sync_all()?;'],
]);
ed('src/engine.rs', [
  ['    let _workspace = maintenance_workspace()?;\n    let mut source = Source {', '    let _workspace = { ' + C('r.workspace_wait') + ' maintenance_workspace()? };\n    let _clk_src = crate::stage_clock::start("r.source_write");\n    let mut source = Source {'],
  ['    drop(file);\n    drop(_workspace);', '    drop(file);\n    drop(_clk_src);\n    drop(_workspace);'],
  ['    let _builder_working = crate::write_budget::WorkingScope::builder()?;\n    let _builder_workspace = builder_workspace()?;', '    let _clk_bw = crate::stage_clock::start("r.builder_wait");\n    let _builder_working = crate::write_budget::WorkingScope::builder()?;\n    let _builder_workspace = builder_workspace()?;\n    drop(_clk_bw);\n    let _clk_prep = crate::stage_clock::start("r.prepare_index");'],
  ['        let handle = std::thread::spawn(move || {\n            enter_background_lane();', '        let handle = std::thread::spawn(move || {\n            enter_background_lane();\n            crate::stage_clock::mark_background();\n            let _clk = crate::stage_clock::start("merge_total");'],
  ['    pub fn maintain_idle(&mut self) -> Result<Stats> {\n        self.flush()?;\n        self.wait_for_compaction()?;\n        while self.start_compaction()? {\n            self.wait_for_compaction()?;\n        }',
   '    pub fn maintain_idle(&mut self) -> Result<Stats> {\n        { ' + C('m.flush') + ' self.flush()?; }\n        { ' + C('m.wait_running_merge') + ' self.wait_for_compaction()?; }\n        { ' + C('m.final_merges') + '\n        while self.start_compaction()? {\n            self.wait_for_compaction()?;\n        } }\n        let _clk_rest = crate::stage_clock::start("m.publish_seal_collect");'],
]);
