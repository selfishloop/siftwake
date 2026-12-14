// node ratio.mjs <arm> <new> <old> [...pairs]: per-query median ratio new/old,
// geometric mean and median over queries, grouped by matrix group.
import fs from 'node:fs';
const read = (f) => fs.readFileSync(f, 'utf8').split('\n').filter(Boolean).map((l) => JSON.parse(l));
const med = (xs) => { const s = [...xs].sort((a, b) => a - b); return s[s.length >> 1]; };
const [arm, ...labels] = process.argv.slice(2);
const per = (lab) => {
  const m = {};
  for (const r of read(`${lab}/${arm}-matrix.jsonl`)) {
    if (!Array.isArray(r.calls)) continue;
    const g = arm === 'engine' ? '' : `${r.matching ?? ''}/${r.order ?? ''}`;
    for (const c of r.calls) {
      const grp = arm === 'engine' ? (c.capped ? 'first-page' : 'exact-count') : (r.group ?? g);
      const k = `${grp}|${c.case ?? ''}|${c.query ?? ''}|${c.text ?? ''}|${c.offset ?? ''}|${c.limit ?? ''}`;
      (m[k] = m[k] || []).push(c.ms);
    }
  }
  const o = {}; for (const k in m) o[k] = med(m[k]); return o;
};
for (let i = 0; i < labels.length; i += 2) {
  const A = per(labels[i]), B = per(labels[i + 1]);
  const g = {};
  for (const k in A) if (B[k] > 0 && A[k] > 0) (g[k.split('|')[0]] = g[k.split('|')[0]] || []).push(A[k] / B[k]);
  for (const [k, v] of Object.entries(g)) {
    const gm = Math.exp(v.reduce((s, x) => s + Math.log(x), 0) / v.length);
    console.log(`${arm} ${labels[i]}/${labels[i + 1]} ${k}: n=${v.length} geomean ${gm.toFixed(3)} median ${med(v).toFixed(3)}`);
  }
}
