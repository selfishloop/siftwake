// node stages.mjs <dir> [case ids...]: per query, the median wall time of the
// first page and the median per-stage time inside search_first_mode (µs),
// from a scratch build with stage timers; Tantivy's median from the same block.
import fs from 'node:fs';
import path from 'node:path';
const dir = process.argv[2];
const only = process.argv.slice(3).map(Number);
const rd = (f) => fs.readFileSync(path.join(dir, f), 'utf8').split('\n').filter(Boolean).map((l) => JSON.parse(l)).filter((r) => r.mode === 'matrix');
const med = (v) => { const s = [...v].sort((a, b) => a - b); return s.length ? s[Math.floor(s.length / 2)] : 0; };
const files = fs.readdirSync(dir).filter((f) => /^\d+-stage-matrix\.jsonl$/.test(f));
const by = {}, tan = {};
for (const f of files) {
  for (const r of rd(f)) for (const c of r.calls) if (c.capped) (by[c.case] ??= { text: c.text, hits: c.hits, calls: [] }).calls.push(c);
  for (const r of rd(f.replace('stage', 'tantivy'))) for (const c of r.calls) if (c.capped) (tan[c.case] ??= []).push(c.ms);
}
const seen = new Set();
for (const v of Object.values(by)) for (const c of v.calls) for (const k of Object.keys(c.stages)) seen.add(k);
const names = [...seen];
console.log(['case', 'text', 'hits', 'wall', 'tantivy', 'reads', ...names].join('\t'));
for (const [id, v] of Object.entries(by)) {
  if (only.length && !only.includes(+id)) continue;
  const st = names.map((n) => (med(v.calls.map((c) => (c.stages[n]?.[0] ?? 0))) / 1000).toFixed(1));
  console.log([id, v.text, v.hits, (med(v.calls.map((c) => c.ms)) * 1000).toFixed(0), (med(tan[id]) * 1000).toFixed(0), med(v.calls.map((c) => c.stages.os_read?.[1] ?? 0)), ...st].join('\t'));
}
