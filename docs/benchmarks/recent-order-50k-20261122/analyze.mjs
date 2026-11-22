// Summarizes samples.jsonl: per-case p95 per arm (median of the 4 arms of
// each label), round wall/CPU, order build time and size, digest equality.
import { readFileSync } from "node:fs";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const rows = readFileSync(join(here, "samples.jsonl"), "utf8").trim().split(/\r?\n/).map(l => JSON.parse(l));
const ingest = JSON.parse(readFileSync(join(here, "ingest.jsonl"), "utf8").trim());
const p = (v, q) => { const s = v.slice().sort((a, b) => a - b); return s[Math.ceil(q * s.length) - 1]; };
const med = v => { const s = v.slice().sort((a, b) => a - b); const n = s.length; return (s[(n - 1) >> 1] + s[n >> 1]) / 2; };
const f = (x, d = 2) => Number(x).toFixed(d);

console.log(`ingest ${f(ingest.ms / 1000)} s, segments ${ingest.segments}, words ${ingest.words_bytes} B, order ${ingest.order_bytes} B`);
const setups = rows.filter(r => r.mode === "setup");
for (const s of setups) console.log(`block ${s.block} ${s.label}: open ${f(s.open_ms)} ms build ${f(s.build_ms)} ms order ${s.order_bytes} B words ${s.word_bytes} B`);
const digest = s => JSON.stringify(s.digests.map(d => [d.text, d.hits, d.crc]));
console.log(`digests equal in all ${setups.length} arms: ${setups.every(s => digest(s) === digest(setups[0]))}`);

const labels = ["none", "order"];
const cases = setups[0].digests.map(d => d.text);
const perCase = {};
for (const label of labels) {
  perCase[label] = cases.map((_, id) => {
    const blocks = [...new Set(rows.filter(r => r.mode === "round" && r.label === label).map(r => r.block))];
    return med(blocks.map(b => p(rows.filter(r => r.mode === "round" && r.label === label && r.block === b)
      .flatMap(r => r.calls.filter(c => c.case === id).map(c => c.ms)), 0.95)));
  });
  const rounds = rows.filter(r => r.mode === "round" && r.label === label);
  console.log(`${label}: round wall p50 ${f(p(rounds.map(r => r.wall_ms), .5))} ms p95 ${f(p(rounds.map(r => r.wall_ms), .95))} ms, cpu p50 ${f(p(rounds.map(r => r.cpu_ms), .5))} ms`);
  const done = rows.filter(r => r.mode === "done" && r.label === label);
  console.log(`${label}: peak private ${done.map(d => f(d.memory.os_lifetime_peak_private_commit_bytes / 1048576)).join(" / ")} MiB`);
}
let faster = 0, sumN = 0, sumO = 0;
console.log("\ncase | hits | none p95 | order p95 | ratio");
cases.forEach((text, id) => {
  const n = perCase.none[id], o = perCase.order[id];
  sumN += n; sumO += o; if (o < n) faster++;
  console.log(`${id} ${text} | ${setups[0].digests[id].hits} | ${f(n)} | ${f(o)} | ${f(n / o, 1)}x`);
});
console.log(`\norder faster in ${faster}/${cases.length}; p95 sums none ${f(sumN)} ms, order ${f(sumO)} ms`);
