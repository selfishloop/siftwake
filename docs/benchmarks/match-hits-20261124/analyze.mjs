// Summarizes samples.jsonl and ingest.jsonl by label (arm/matching+hits):
// first-page p95 sum over the 41 cases (median of the arms' per-case p95),
// the slowest case, read peak private commit, and page equality between
// old and new substring+full and between full and keys of the same matching.
import { readFileSync } from "node:fs";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const read = name => readFileSync(join(here, name), "utf8").trim().split(/\r?\n/).map(l => JSON.parse(l));
const rows = read("samples.jsonl");
const ingest = read("ingest.jsonl");
const p = (v, q) => { const s = v.slice().sort((a, b) => a - b); return s[Math.ceil(q * s.length) - 1]; };
const med = v => { const s = v.slice().sort((a, b) => a - b); const n = s.length; return (s[(n - 1) >> 1] + s[n >> 1]) / 2; };
const f = (x, d = 1) => Number(x).toFixed(d);
const mib = b => b / 1048576;

const ingestOf = label => ingest.filter(r => r.mode === "ingest" && r.label === label);
for (const label of ["old", "new"]) {
  const r = ingestOf(label);
  console.log(`${label} ingest: total ${f(med(r.map(x => x.total_ms)), 0)} ms, 100 commits ${f(med(r.map(x => x.commit_ms)), 0)} ms, peak private ${f(med(r.map(x => mib(x.memory.os_lifetime_peak_private_commit_bytes))), 2)} MiB`);
}
const setups = rows.filter(r => r.mode === "setup");
const labels = [...new Set(setups.map(s => s.label))];
const cases = setups[0].digests.length;
const summary = {};
for (const label of labels) {
  const rounds = rows.filter(r => r.mode === "round" && r.label === label);
  const blocks = [...new Set(rounds.map(r => r.block))];
  const perCase = [...Array(cases).keys()].map(id => med(blocks.map(b => p(rounds.filter(r => r.block === b)
    .flatMap(r => r.calls.filter(c => c.case === id).map(c => c.ms)), 0.95))));
  const done = rows.filter(r => r.mode === "done" && r.label === label);
  summary[label] = {
    sum: perCase.reduce((a, b) => a + b, 0),
    max: Math.max(...perCase),
    peak: med(done.map(d => mib(d.memory.os_lifetime_peak_private_commit_bytes))),
    arms: blocks.length,
  };
}
console.log("\nlabel | arms | first-page p95 sum (ms) | slowest case p95 (ms) | read peak private (MiB)");
for (const label of labels) {
  const s = summary[label];
  console.log(`${label} | ${s.arms} | ${f(s.sum, 1)} | ${f(s.max, 1)} | ${f(s.peak, 2)}`);
}
const o = summary["old/substring+full"], n = summary["new/substring+full"];
console.log(`\nregression new/old substring+full p95 sum: ${f(n.sum / o.sum, 3)} (within 5%: ${Math.abs(n.sum / o.sum - 1) <= 0.05})`);
const digest = label => JSON.stringify(setups.find(s => s.label === label).digests.map(d => [d.text, d.total, d.crc]));
const sameAll = label => setups.filter(s => s.label === label).every(s => JSON.stringify(s.digests.map(d => [d.text, d.total, d.crc])) === digest(label));
console.log(`pages: old = new substring+full: ${digest("old/substring+full") === digest("new/substring+full")}`);
for (const [a, b] of [["new/prefix+full", "new/prefix+keys"], ["large/substring+full", "large/substring+keys"], ["large/prefix+full", "large/prefix+keys"]]) {
  if (setups.some(s => s.label === a) && setups.some(s => s.label === b)) console.log(`pages: ${a} = ${b}: ${digest(a) === digest(b)}`);
}
console.log(`pages stable across arms of each label: ${labels.every(sameAll)}`);
