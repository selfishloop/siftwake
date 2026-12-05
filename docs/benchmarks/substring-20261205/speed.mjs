// node speed.mjs <report-dir>: substring speed per arm and block (fdb, tantivy).
// Matrix: sum over queries of the per-query median (first page and exact
// count); large: same for the matrix with large documents. Seed, open,
// commit and large commit timings from the step JSON.
import fs from 'node:fs';
const dir = process.argv[2];
const arms = ['fdb', 'tantivy'];
const med = (a) => { const s = [...a].sort((x, y) => x - y); return s[Math.floor(s.length / 2)]; };
const p95 = (a) => { const s = [...a].sort((x, y) => x - y); return s[Math.min(s.length - 1, Math.ceil(s.length * 0.95) - 1)]; };
const lines = (f) => fs.existsSync(`${dir}/${f}`)
  ? fs.readFileSync(`${dir}/${f}`, 'utf8').split('\n').filter((l) => l.trim()).map((l) => JSON.parse(l))
  : [];
function matrix(file) {
  const m = new Map();
  for (const j of lines(file)) for (const c of j.calls || []) {
    const k = `${c.case}|${c.capped ? 'first' : 'exact'}`;
    if (!m.has(k)) m.set(k, []);
    m.get(k).push(c.ms);
  }
  return m;
}
const out = [];
const perQuery = {};
for (const block of [0, 1]) {
  for (const step of ['matrix', 'matrix-large']) {
    const ms = Object.fromEntries(arms.map((a) => [a, matrix(`${block}-${a}-${step}.jsonl`)]));
    for (const kind of ['first', 'exact']) {
      const row = [];
      let wins = 0, n = 0;
      for (const a of arms) {
        let sum = 0, sum95 = 0;
        for (const [k, v] of ms[a]) if (k.endsWith(kind)) { sum += med(v); sum95 += p95(v); }
        row.push(`${a} ${sum.toFixed(1)} (p95 ${sum95.toFixed(1)})`);
      }
      for (const [k, v] of ms.fdb) {
        if (!k.endsWith(kind) || !ms.tantivy.has(k)) continue;
        n++; if (med(v) < med(ms.tantivy.get(k))) wins++;
        if (step === 'matrix') (perQuery[`${kind}|${k}`] ||= []).push([med(v), med(ms.tantivy.get(k))]);
      }
      out.push(`block ${block} ${step} ${kind}: ${row.join(' | ')} | fdb faster ${wins}/${n}`);
    }
  }
  for (const a of arms) {
    const seed = lines(`${block}-${a}-seed.jsonl`)[0] || {};
    const keys = Object.keys(seed).filter((k) => /_ms$/.test(k) && typeof seed[k] === 'number');
    out.push(`block ${block} ${a} seed: ${keys.map((k) => `${k} ${seed[k].toFixed(1)}`).join(', ')}${seed.bytes ? `, bytes ${seed.bytes}` : ''}`);
    if (Array.isArray(seed.commits_ms)) out.push(`block ${block} ${a} commit p50 ${med(seed.commits_ms).toFixed(1)} p95 ${p95(seed.commits_ms).toFixed(1)}`);
    for (let i = 0; i < 3; i++) {
      const l = lines(`${block}-${a}-large${i}.jsonl`)[0];
      if (l) out.push(`block ${block} ${a} large${i}: ${Object.keys(l).filter((k) => /_ms$/.test(k) && typeof l[k] === 'number').map((k) => `${k} ${l[k].toFixed(1)}`).join(', ')}`);
    }
    const lm = lines(`${block}-${a}-large-maintain.jsonl`)[0];
    if (lm) out.push(`block ${block} ${a} large-maintain: ${Object.keys(lm).filter((k) => /_ms$/.test(k) && typeof lm[k] === 'number').map((k) => `${k} ${lm[k].toFixed(1)}`).join(', ')}`);
  }
}
console.log(out.join('\n'));
