// Summarizes ingest.jsonl and samples.jsonl: per label medians of the arms
// for ingest, commit, maintenance, open times and peak private commit; the
// p95 sum of the 41 first-page cases; page equality of old and new arms; the
// new+large arms (50k plus 2, 8 and 32 MiB documents) beside them.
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
const LABELS = ["old", "new", "new+large"];

const metrics = {};
const add = (name, label, v) => ((metrics[name] ??= {})[label] ??= []).push(v);
for (const r of ingest.filter(r => r.mode === "ingest")) {
  add("ingest total (ms)", r.label, r.total_ms);
  add("100 commits (ms)", r.label, r.commit_ms);
  add("commit p95 (ms)", r.label, r.commit_p95_ms);
  add("maintain + caches (ms)", r.label, r.maintain_ms);
  add("ingest peak private (MiB)", r.label, mib(r.memory.os_lifetime_peak_private_commit_bytes));
  add("idx bytes", r.label, r.idx_bytes);
}
const setups = rows.filter(r => r.mode === "setup");
for (const s of setups) {
  add("sealed open (ms)", s.label, s.sealed_open_ms);
  add("strict open (ms)", s.label, s.strict_open_ms);
}
for (const d of rows.filter(r => r.mode === "done")) add("read peak private (MiB)", d.label, mib(d.memory.os_lifetime_peak_private_commit_bytes));
const cases = setups[0].digests.length;
for (const label of LABELS) {
  const rounds = rows.filter(r => r.mode === "round" && r.label === label);
  if (!rounds.length) continue;
  const blocks = [...new Set(rounds.map(r => r.block))];
  const perCase = [...Array(cases).keys()].map(id => med(blocks.map(b => p(rounds.filter(r => r.block === b)
    .flatMap(r => r.calls.filter(c => c.case === id).map(c => c.ms)), 0.95))));
  add("first-page p95 sum (ms)", label, perCase.reduce((a, b) => a + b, 0));
  add("first-page p95 max case (ms)", label, Math.max(...perCase));
}
const digest = s => JSON.stringify(s.digests);
const plain = setups.filter(s => s.label !== "new+large");
console.log(`pages equal in all ${plain.length} old/new arms: ${plain.every(s => digest(s) === digest(plain[0]))}`);
for (const r of ingest.filter(r => r.mode === "addlarge")) {
  console.log(`addlarge: commits ${r.commit_ms.map(x => f(x, 0)).join(" / ")} ms (2, 8, 32 MiB), maintain ${f(r.maintain_ms, 0)} ms, segments ${r.segments}, peak private ${f(mib(r.memory.os_lifetime_peak_private_commit_bytes))} MiB`);
}
console.log("\nmetric | old (median) | new (median) | new/old | within 5% | new+large (median)");
for (const [name, byLabel] of Object.entries(metrics)) {
  const o = med(byLabel.old), n = med(byLabel.new);
  const l = byLabel["new+large"] ? f(med(byLabel["new+large"]), 2) : "-";
  console.log(`${name} | ${f(o, 2)} | ${f(n, 2)} | ${f(n / o, 3)} | ${Math.abs(n / o - 1) <= 0.05} | ${l}`);
}
