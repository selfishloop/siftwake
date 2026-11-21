// Compares this run's summary.json with the 16 Nov one: seed, memory, open,
// update and per-case p95 for both engines. Usage: node compare.mjs
import { readFileSync, readdirSync } from "node:fs";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const runs = {
  nov21: here,
  nov16: join(here, "..", "tantivy-comparison-50k-20261116"),
};
const load = dir => JSON.parse(readFileSync(join(dir, "summary.json"), "utf8"));
const seedsOf = dir => [0, 1].map(b => JSON.parse(readFileSync(join(dir, `${b}-fdb-seed.jsonl`), "utf8")));
const mib = b => (b / 1048576).toFixed(2);
const f = (x, d = 2) => x === undefined || x === null ? "-" : Number(x).toFixed(d);

for (const [name, dir] of Object.entries(runs)) {
  const s = load(dir);
  console.log(`== ${name}`);
  for (const arm of ["fdb", "tantivy"]) {
    const a = s.arms[arm];
    for (const seed of a.seeds) {
      const m = seed.memory || {};
      console.log(`${arm} seed: total ${f(seed.total_ms / 1000)} s write ${f(seed.write_ms / 1000)} s derived ${f((seed.derived_ms ?? 0) / 1000)} s cpu ${f(seed.cpu_ms / 1000)} s bytes ${seed.bytes} segments ${seed.segments} peak private ${mib(m.os_lifetime_peak_private_commit_bytes)} MiB peak ws ${mib(m.os_lifetime_peak_working_set_bytes)} MiB`);
      const c = seed.commits_ms.slice().sort((x, y) => x - y);
      const at = p => c[Math.ceil(p * c.length) - 1];
      console.log(`   commits p50 ${f(at(.5))} p95 ${f(at(.95))} max ${f(c.at(-1))}`);
    }
    for (const idle of a.idle) console.log(`${arm} idle private ${mib(idle.memory.private_bytes)} MiB ws ${mib(idle.memory.working_set_bytes)} MiB`);
    console.log(`${arm} open p50/p95 ${f(a.open.p50)} / ${f(a.open.p95)}  first ${f(a.first.p50)} / ${f(a.first.p95)}  firstQuery ${f(a.firstQuery.p50)} / ${f(a.firstQuery.p95)}`);
    console.log(`${arm} round wall p50/p95 ${f(a.matrixWall.p50 / 1000)} / ${f(a.matrixWall.p95 / 1000)} s cpu ${f(a.matrixCpu.p50 / 1000)} / ${f(a.matrixCpu.p95 / 1000)} s`);
    const v = a.visibility;
    console.log(`${arm} update commit ${f(v.commit.p50)} / ${f(v.commit.p95)} / ${f(v.commit.max)}  visible ${f(v.visible.p50)} / ${f(v.visible.p95)} / ${f(v.visible.max)}  reload ${f(v.publishAfterCommit.p50)} / ${f(v.publishAfterCommit.p95)}`);
  }
}

// Per case p95: FDB vs Tantivy this run, and FDB this run vs 16 Nov.
const now = load(runs.nov21), old = load(runs.nov16);
const cases = Object.keys(now.arms.fdb.caseLatency).map(Number).sort((a, b) => a - b);
let firstWins = 0, exactWins = 0, sum = { ff: 0, tf: 0, fe: 0, te: 0, off: 0, ofe: 0 };
console.log("\ncase text | FDB first p95 (16 Nov) | Tantivy first p95 | FDB exact p95 (16 Nov) | Tantivy exact p95");
for (const id of cases) {
  const fn = now.arms.fdb.caseLatency[id], tn = now.arms.tantivy.caseLatency[id], fo = old.arms.fdb.caseLatency[id];
  const r = { ff: fn.cappedStats.p95, tf: tn.cappedStats.p95, fe: fn.exactStats.p95, te: tn.exactStats.p95, off: fo.cappedStats.p95, ofe: fo.exactStats.p95 };
  for (const k in sum) sum[k] += r[k];
  if (r.ff < r.tf) firstWins++;
  if (r.fe < r.te) exactWins++;
  console.log(`${id} ${fn.text} | ${f(r.ff)} (${f(r.off)}) | ${f(r.tf)} | ${f(r.fe)} (${f(r.ofe)}) | ${f(r.te)}`);
}
console.log(`\nFDB faster p95: first ${firstWins}/${cases.length}, exact ${exactWins}/${cases.length}`);
console.log(`p95 sums: FDB first ${f(sum.ff)} (16 Nov ${f(sum.off)}), Tantivy first ${f(sum.tf)}; FDB exact ${f(sum.fe)} (16 Nov ${f(sum.ofe)}), Tantivy exact ${f(sum.te)}`);
const failures = readdirSync(here).filter(n => /failure/.test(n));
console.log(`failure logs: ${failures.join(", ")}`);
