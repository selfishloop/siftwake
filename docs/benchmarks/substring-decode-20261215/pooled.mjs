// node pooled.mjs <dir> [<x> <y>]: pools every sample of runs <x>* and <y>*
// (default b and a) per query, then prints per group the sum of per-query
// medians for each side and the geometric mean of the per-query median
// ratios x/y. Run labels are <arm><n>, as written by run.ps1.
import fs from 'node:fs';
import path from 'node:path';
const [dir, x = 'b', y = 'a'] = process.argv.slice(2);
const med = (xs) => { const s = [...xs].sort((p, q) => p - q); return s[s.length >> 1]; };
const pool = (prefix) => {
  const m = {};
  for (const lab of fs.readdirSync(dir)) {
    if (!new RegExp(`^${prefix}\\d+$`).test(lab)) continue;
    const f = path.join(dir, lab, 'capi-matrix.jsonl');
    for (const l of fs.readFileSync(f, 'utf8').split('\n').filter(Boolean)) {
      const r = JSON.parse(l);
      if (!Array.isArray(r.calls)) continue;
      const g = `${r.matching}/${r.order}`;
      for (const c of r.calls) ((m[g] ??= {})[c.query] ??= []).push(c.ms);
    }
  }
  return m;
};
const X = pool(x), Y = pool(y);
for (const g of Object.keys(Y)) {
  let sx = 0, sy = 0, logs = 0, n = 0;
  for (const q of Object.keys(Y[g])) {
    if (!X[g]?.[q]) continue;
    const a = med(X[g][q]), b = med(Y[g][q]);
    sx += a; sy += b; logs += Math.log(a / b); n++;
  }
  const samples = Object.values(X[g]).reduce((s, v) => s + v.length, 0) / n;
  console.log(`${g.padEnd(20)} n=${n} samples/query ${x}=${samples} sum ${x} ${sx.toFixed(2)} ms, ${y} ${sy.toFixed(2)} ms, ratio ${(sx / sy).toFixed(3)}, geomean ${Math.exp(logs / n).toFixed(3)}`);
}
