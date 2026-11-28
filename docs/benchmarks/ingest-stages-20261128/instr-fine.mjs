import fs from 'node:fs';
function ed(f, pairs) {
  let s = fs.readFileSync(f, 'utf8'); const crlf = s.includes('\r\n'); s = s.replace(/\r\n/g, '\n');
  for (const [a, b] of pairs) { const n = s.split(a).length - 1; if (n !== 1) throw new Error(`${f}: ${n}x ${a.slice(0, 70)}`); s = s.replace(a, b); }
  if (crlf) s = s.replace(/\n/g, '\r\n'); fs.writeFileSync(f, s);
}
const C = (n) => `let _clk = crate::stage_clock::start("${n}");`;
ed('src/engine.rs', [
  ['    format::append_checkpoint_changes(&mut file, sequence, changes)?;', '    { ' + C('s.append') + ' format::append_checkpoint_changes(&mut file, sequence, changes)?; }'],
  ['    source.checksum = format::prefix_crc(&mut file, source.end)?;', '    source.checksum = { ' + C('s.crc') + ' format::prefix_crc(&mut file, source.end)? };'],
]);
ed('src/segment.rs', [
  ['        let remap = index.checkpoint_ids(records)?;', '        let _clk_terms = crate::stage_clock::start("f.terms");\n        let remap = index.checkpoint_ids(records)?;'],
  ['        })?;\n        self.finish_directory(postings)\n    }\n\n    fn finish_directory', '        })?;\n        drop(_clk_terms);\n        ' + C('f.directory') + '\n        self.finish_directory(postings)\n    }\n\n    fn finish_directory'],
  ['        let encoded: Result<()> = (|| {\n            if self.source_references {', '        let _clk_dw = crate::stage_clock::start("d.write");\n        let encoded: Result<()> = (|| {\n            if self.source_references {'],
  ['        let checksum = { prefix_crc(writer.get_mut(), end)? };', '        drop(_clk_dw);\n        let checksum = { ' + C('d.crc') + ' prefix_crc(writer.get_mut(), end)? };'],
  ['        if let Some(p) = pages.take().filter(|_| !pages_failed) {\n            // Same binding', '        let _clk_pg = crate::stage_clock::start("d.pages_finish");\n        if let Some(p) = pages.take().filter(|_| !pages_failed) {\n            // Same binding'],
  ['            writer.get_ref().sync_all()?;\n        }\n        self.writer.take();', '            drop(_clk_pg);\n            ' + C('d.sync') + '\n            writer.get_ref().sync_all()?;\n        }\n        self.writer.take();'],
  ['        let index = DiskIndex::open(&self.temporary, None)?;', '        let index = { ' + C('d.open') + ' DiskIndex::open(&self.temporary, None)? };'],
]);
ed('src/index.rs', [
  ['    let body = fold_body(text);\n    let body = packed_grams::keys(&body);', '    let body = { ' + C('a.fold') + ' fold_body(text) };\n    let body = { ' + C('a.keys') + ' packed_grams::keys(&body) };'],
  ['        for gram in packed {', '        ' + C('a.pending') + '\n        for gram in packed {'],
]);
