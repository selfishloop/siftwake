// Summarizes samples.jsonl: per mode the p95 sum over the 41 cases (each
// case: median of the four arms' p95), round wall times, digest equality
// between old and new, and the 5% acceptance check.
import { readFileSync } from "node:fs";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const rows = readFileSync(join(here, "samples.jsonl"), "utf8").trim().split(/\r?\n/).map(l => JSON.parse(l));
const ingest = JSON.parse(readFileSync(join(here, "ingest.jsonl"), "utf8").trim());
const p = (v, q) => { const s = v.slice().sort((a, b) => a - b); return s[Math.ceil(q * s.length) - 1]; };
const med = v => { const s = v.slice().sort((a, b) => a - b); const n = s.length; return (s[(n - 1) >> 1] + s[n >> 1]) / 2; };
const f = (x, d = 2) => Number(x).toFixed(d);
const MODES = ["key_fast", "key_exact", "mtime_desc", "size_asc"];

console.log(`ingest ${f(ingest.ms / 1000)} s, segments ${ingest.segments}, idx ${ingest.idx_bytes} B`);
const setups = rows.filter(r => r.mode === "setup");
for (const s of setups) console.log(`block ${s.block} ${s.label}: open ${f(s.open_ms)} ms, order ${s.order_bytes} B, field ${s.field_bytes} B`);
const digest = s => JSON.stringify(s.digests.map(d => [d.text, d.mode, d.exact, d.total, d.hits, d.crc]));
console.log(`digests equal in all ${setups.length} arms (old and new): ${setups.every(s => digest(s) === digest(setups[0]))}`);

const cases = [...new Set(setups[0].digests.map(d => d.text))];
const sums = {};
for (const label of ["old", "new"]) {
  const rounds = rows.filter(r => r.mode === "round" && r.label === label);
  const blocks = [...new Set(rounds.map(r => r.block))];
  sums[label] = {};
  for (const mode of MODES) {
    const perCase = cases.map((_, id) => med(blocks.map(b => p(rounds.filter(r => r.block === b)
      .flatMap(r => r.calls.filter(c => c.case === id && c.mode === mode).map(c => c.ms)), 0.95))));
    sums[label][mode] = { sum: perCase.reduce((a, b) => a + b, 0), perCase };
  }
  console.log(`${label}: round (${cases.length * MODES.length} calls) wall p50 ${f(p(rounds.map(r => r.wall_ms), .5))} ms p95 ${f(p(rounds.map(r => r.wall_ms), .95))} ms, cpu p50 ${f(p(rounds.map(r => r.cpu_ms), .5))} ms`);
  const done = rows.filter(r => r.mode === "done" && r.label === label);
  console.log(`${label}: peak private ${done.map(d => f(d.memory.os_lifetime_peak_private_commit_bytes / 1048576)).join(" / ")} MiB`);
}
console.log("\nmode | old p95 sum | new p95 sum | new/old | within 5%");
for (const mode of MODES) {
  const o = sums.old[mode].sum, n = sums.new[mode].sum;
  console.log(`${mode} | ${f(o)} | ${f(n)} | ${f(n / o, 3)} | ${Math.abs(n / o - 1) <= 0.05}`);
}
console.log("\nlargest per-case differences (p95 ms, > 1 ms and > 20%):");
for (const mode of MODES) cases.forEach((text, id) => {
  const o = sums.old[mode].perCase[id], n = sums.new[mode].perCase[id];
  if (Math.abs(n - o) > 1 && Math.abs(n / o - 1) > 0.2) console.log(`${mode} ${JSON.stringify(text)} ${f(o)} -> ${f(n)}`);
});
