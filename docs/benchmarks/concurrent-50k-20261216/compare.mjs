// node compare.mjs <dir>: base-a/base-b (before) against fix-a/fix-b (caches
// built beside running merges), ABBA order. Per configuration and phase:
// both blocks of each DLL, "before → after".
import fs from 'node:fs';
import path from 'node:path';

const dir = process.argv[2];
const load = (block) => {
  const out = {};
  const root = path.join(dir, block);
  for (const name of fs.readdirSync(root)) {
    const file = path.join(root, name, 'concurrent.jsonl');
    if (!fs.existsSync(file)) continue;
    const [readers, writer] = name.split('-');
    out[`${readers} ${writer}`] = fs.readFileSync(file, 'utf8').trim().split('\n').map((l) => JSON.parse(l));
  }
  return out;
};
const blocks = { base: [load('base-a'), load('base-b')], fix: [load('fix-a'), load('fix-b')] };
const ph = (lines, p) => lines.find((o) => o.phase === p);
const pair = (xs) => xs.join(' / ');
const mib = (b) => (b / 1048576).toFixed(1);
for (const key of Object.keys(blocks.base[0])) {
  console.log(`\n## ${key} (before a / b → after a / b)`);
  console.log('| Phase | q/s | p50 ms | p95 ms | p99 ms | runs | peak private MiB |');
  console.log('| --- | --- | --- | --- | --- | --- | --- |');
  for (const p of ['idle', 'writing', 'dirty', 'after']) {
    const get = (f) => ['base', 'fix'].map((k) => pair(blocks[k].map((b) => f(ph(b[key], p))))).join(' → ');
    console.log(`| ${p} | ${get((o) => o.reads.queries_per_s.toFixed(0))} | ${get((o) => o.reads.all.p50_ms)} | ${get((o) => o.reads.all.p95_ms)} | ${get((o) => o.reads.all.p99_ms)} | ${get((o) => o.stats.runs)} | ${get((o) => mib(o.memory.sampled_phase_peak_private_bytes))} |`);
  }
  const w = (f) => ['base', 'fix'].map((k) => pair(blocks[k].map((b) => f(ph(b[key], 'writing').writes)))).join(' → ');
  console.log(`writes: docs/s ${w((x) => x.documents_per_s.toFixed(0))}; commit p50 ${w((x) => x.commit.p50_ms)}; commit p95 ${w((x) => x.commit.p95_ms)}; tick p95 ${w((x) => x.tick.p95_ms)} ms`);
  console.log(`maintain after writing: ${['base', 'fix'].map((k) => pair(blocks[k].map((b) => ph(b[key], 'maintain').maintain_ms.toFixed(0)))).join(' → ')} ms`);
  console.log('| Group p50/p95 ms | writing | dirty |');
  console.log('| --- | --- | --- |');
  for (const g of Object.keys(ph(blocks.base[0][key], 'idle').reads.groups)) {
    const cell = (p) => ['base', 'fix'].map((k) => pair(blocks[k].map((b) => { const v = ph(b[key], p).reads.groups[g]; return `${v.p50_ms}/${v.p95_ms}`; }))).join(' → ');
    console.log(`| ${g} | ${cell('writing')} | ${cell('dirty')} |`);
  }
}
