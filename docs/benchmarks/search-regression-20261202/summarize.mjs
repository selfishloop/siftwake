// node summarize.mjs <report dir>: per build, the first-page and exact median
// sums of the 41-query matrix, the per-block ratio to the Tantivy matrix run
// right after it, and the cases with the largest first-page difference
// between the first two builds.
import fs from 'node:fs';
import path from 'node:path';
const dir = process.argv[2];
const plan = JSON.parse(fs.readFileSync(path.join(dir, 'plan.json'), 'utf8'));
const q = (v, p) => { const s = [...v].sort((a, b) => a - b); return s[Math.min(s.length - 1, Math.floor(p * s.length))]; };
const read = (f) => fs.readFileSync(path.join(dir, f), 'utf8').split('\n').filter(Boolean).map((l) => JSON.parse(l)).filter((r) => r.mode === 'matrix');
const cases = (rows) => {
  const by = {};
  for (const r of rows) for (const c of r.calls) (by[`${c.capped ? 'first' : 'exact'}|${c.case}|${c.text}`] ??= []).push(c.ms);
  return by;
};
const sum = (by, kind) => Object.entries(by).filter(([k]) => k.startsWith(kind)).reduce((a, [, v]) => a + q(v, 0.5), 0);
const out = {};
const labels = plan.binaries.map((b) => b.label);
plan.order.forEach((label, b) => {
  const fdb = cases(read(`${b}-${label}-matrix.jsonl`));
  const tan = cases(read(`${b}-tantivy-matrix.jsonl`));
  const o = (out[label] ??= { blocks: [], all: [] });
  o.all.push(...read(`${b}-${label}-matrix.jsonl`));
  o.blocks.push({ block: b, first: +sum(fdb, 'first').toFixed(2), exact: +sum(fdb, 'exact').toFixed(2), tantivy_first: +sum(tan, 'first').toFixed(2), ratio: +(sum(fdb, 'first') / sum(tan, 'first')).toFixed(3) });
});
for (const l of labels) {
  const by = cases(out[l].all);
  out[l].first_median_sum = +sum(by, 'first').toFixed(2);
  out[l].exact_median_sum = +sum(by, 'exact').toFixed(2);
  out[l].ratio_median = q(out[l].blocks.map((x) => x.ratio), 0.5);
  out[l].byCase = by;
}
for (const l of labels) {
  console.log(l, 'first', out[l].first_median_sum, 'exact', out[l].exact_median_sum, 'ratio p50', out[l].ratio_median);
  for (const x of out[l].blocks) console.log('  ', JSON.stringify(x));
}
if (labels.length >= 2) {
  const [a, b] = [labels[0], labels[labels.length - 1]];
  const diffs = Object.keys(out[a].byCase).filter((k) => k.startsWith('first')).map((k) => [k, q(out[a].byCase[k], 0.5), q(out[b].byCase[k], 0.5)]);
  diffs.sort((x, y) => (y[2] - y[1]) - (x[2] - x[1]));
  console.log(`largest first-page change ${a} -> ${b}:`);
  for (const [k, x, y] of diffs.slice(0, 12)) console.log('  ', k, x.toFixed(3), '->', y.toFixed(3), (y - x >= 0 ? '+' : '') + (y - x).toFixed(3));
  console.log('  total', diffs.reduce((s, d) => s + d[2] - d[1], 0).toFixed(2));
}
const keep = Object.fromEntries(labels.map((l) => [l, { ...out[l], all: undefined, byCase: Object.fromEntries(Object.entries(out[l].byCase).map(([k, v]) => [k, +q(v, 0.5).toFixed(3)])) }]));
fs.writeFileSync(path.join(dir, 'summary.json'), JSON.stringify(keep, null, 1));
