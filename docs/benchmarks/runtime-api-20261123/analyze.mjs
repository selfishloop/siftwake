// Summarizes ingest.jsonl and samples.jsonl: per label medians of the four
// arms for ingest, commit, maintenance, open times and peak private commit;
// the p95 sum of the 41 first-page cases; digest equality; 5% acceptance.
import { readFileSync } from "node:fs";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const read = name => readFileSync(join(here, name), "utf8").trim().split(/\r?\n/).map(l => JSON.parse(l));
const ingest = read("ingest.jsonl");
const rows = read("samples.jsonl");
const p = (v, q) => { const s = v.slice().sort((a, b) => a - b); return s[Math.ceil(q * s.length) - 1]; };
const med = v => { const s = v.slice().sort((a, b) => a - b); const n = s.length; return (s[(n - 1) >> 1] + s[n >> 1]) / 2; };
const f = (x, d = 1) => Number(x).toFixed(d);
const mib = b => b / 1048576;

const metrics = {};
const add = (name, label, v) => ((metrics[name] ??= {})[label] ??= []).push(v);
for (const r of ingest) {
  add("ingest total (ms)", r.label, r.total_ms);
  add("100 commits (ms)", r.label, r.commit_ms);
  add("commit p95 (ms)", r.label, r.commit_p95_ms);
  add("maintain + caches (ms)", r.label, r.maintain_ms);
  add("ingest peak private (MiB)", r.label, mib(r.memory.os_lifetime_peak_private_commit_bytes));
  add("idx bytes", r.label, r.idx_bytes);
  add("segments", r.label, r.segments);
}
const setups = rows.filter(r => r.mode === "setup");
for (const s of setups) {
  add("sealed open (ms)", s.label, s.sealed_open_ms);
  add("strict open (ms)", s.label, s.strict_open_ms);
}
for (const d of rows.filter(r => r.mode === "done")) add("read peak private (MiB)", d.label, mib(d.memory.os_lifetime_peak_private_commit_bytes));
const cases = setups[0].digests.length;
for (const label of ["old", "new"]) {
  const rounds = rows.filter(r => r.mode === "round" && r.label === label);
  const blocks = [...new Set(rounds.map(r => r.block))];
  const perCase = [...Array(cases).keys()].map(id => med(blocks.map(b => p(rounds.filter(r => r.block === b)
    .flatMap(r => r.calls.filter(c => c.case === id).map(c => c.ms)), 0.95))));
  add("first-page p95 sum (ms)", label, perCase.reduce((a, b) => a + b, 0));
}
const digest = s => JSON.stringify(s.digests);
console.log(`pages equal in all ${setups.length} arms (old and new): ${setups.every(s => digest(s) === digest(setups[0]))}`);
console.log("\nmetric | old (median) | new (median) | new/old | arms old / new");
for (const [name, byLabel] of Object.entries(metrics)) {
  const o = med(byLabel.old), n = med(byLabel.new);
  console.log(`${name} | ${f(o, 2)} | ${f(n, 2)} | ${f(n / o, 3)} | ${byLabel.old.map(x => f(x, 1)).join(" ")} / ${byLabel.new.map(x => f(x, 1)).join(" ")}`);
}
