// Summarizes samples.jsonl: per case and direction p95 (median of the four
// arms of each label), rounds, cache build and size, digest equality.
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
for (const s of setups) console.log(`block ${s.block} ${s.label}: open ${f(s.open_ms)} ms, first query + build ${f(s.build_ms)} ms, field cache ${s.field_bytes} B`);
const digest = s => JSON.stringify(s.digests.map(d => [d.text, d.order, d.hits, d.crc]));
console.log(`digests equal in all ${setups.length} arms: ${setups.every(s => digest(s) === digest(setups[0]))}`);

const labels = ["none", "cache"];
const cases = [...new Set(setups[0].digests.map(d => d.text))];
const perCase = {};
for (const label of labels) {
  const rounds = rows.filter(r => r.mode === "round" && r.label === label);
  const blocks = [...new Set(rounds.map(r => r.block))];
  perCase[label] = {};
  for (const order of ["Desc", "Asc"]) {
    perCase[label][order] = cases.map((_, id) => med(blocks.map(b => p(rounds.filter(r => r.block === b)
      .flatMap(r => r.calls.filter(c => c.case === id && c.order === order).map(c => c.ms)), 0.95))));
  }
  console.log(`${label}: round (82 calls) wall p50 ${f(p(rounds.map(r => r.wall_ms), .5))} ms p95 ${f(p(rounds.map(r => r.wall_ms), .95))} ms, cpu p50 ${f(p(rounds.map(r => r.cpu_ms), .5))} ms`);
  const done = rows.filter(r => r.mode === "done" && r.label === label);
  console.log(`${label}: peak private ${done.map(d => f(d.memory.os_lifetime_peak_private_commit_bytes / 1048576)).join(" / ")} MiB`);
}
for (const order of ["Desc", "Asc"]) {
  let faster = 0, sumN = 0, sumC = 0, slower = [];
  console.log(`\n== ${order}: case | none p95 | cache p95 | ratio`);
  cases.forEach((text, id) => {
    const n = perCase.none[order][id], c = perCase.cache[order][id];
    sumN += n; sumC += c; if (c < n) faster++;
    if (c > 1.2 * n && c - n > 1) slower.push(`${text} ${f(n)} -> ${f(c)}`);
    console.log(`${id} ${text} | ${f(n)} | ${f(c)} | ${f(n / c, 1)}x`);
  });
  console.log(`${order}: cache faster in ${faster}/${cases.length}; p95 sums none ${f(sumN)} ms, cache ${f(sumC)} ms; slower than 1.2x and 1 ms: ${slower.length ? slower.join("; ") : "none"}`);
}
