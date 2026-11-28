// node ab.mjs base-a.jsonl new-a.jsonl base-b.jsonl new-b.jsonl
// Median ms per variant per file; per arm the mean of its two medians.
import fs from 'node:fs';
const med = (xs) => { const s = [...xs].sort((a, b) => a - b); return s[s.length >> 1]; };
function load(f) {
  const m = new Map();
  for (const l of fs.readFileSync(f, 'utf8').split('\n')) {
    if (!l.trim()) continue;
    const r = JSON.parse(l);
    if (r.mode !== 'probe') continue;
    m.set(`${r.text}|${r.capped ? 'first' : 'exact'}|${r.full ? 'full' : 'keys'}|${r.limit}`, { med: med(r.ms), total: r.total, hits: r.hits });
  }
  return m;
}
const [ba, na, bb, nb] = process.argv.slice(2).map(load);
const rows = [];
let sumBase = 0, sumNew = 0;
for (const [k, v] of ba) {
  const base = (v.med + bb.get(k).med) / 2;
  const neu = (na.get(k).med + nb.get(k).med) / 2;
  for (const o of [na, bb, nb]) {
    const w = o.get(k);
    if (w.total !== v.total || w.hits !== v.hits) throw new Error(`result mismatch ${k}`);
  }
  rows.push({ k, base, neu });
  if (k.endsWith('|full|50')) { sumBase += base; sumNew += neu; }
}
for (const r of rows) {
  const [text, count, hits, limit] = r.k.split('|');
  console.log(`${text.padEnd(22)} ${count} ${hits} L${limit.padEnd(3)} ${r.base.toFixed(2).padStart(6)} -> ${r.neu.toFixed(2).padStart(6)} ms  ${((r.neu / r.base - 1) * 100).toFixed(0).padStart(4)}%`);
}
console.log(`sum of full/50 medians: ${sumBase.toFixed(2)} -> ${sumNew.toFixed(2)} ms`);
