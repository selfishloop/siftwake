// node summarize.mjs <runs dir>: one table per configuration and phase,
// both repeats side by side (repeat 1 / repeat 2).
import fs from 'node:fs';
import path from 'node:path';

const dir = process.argv[2];
const runs = {};
for (const name of fs.readdirSync(dir).sort()) {
  const file = path.join(dir, name, 'concurrent.jsonl');
  if (!fs.existsSync(file)) continue;
  const [readers, writer, repeat] = name.split('-');
  const key = `${readers} ${writer}`;
  runs[key] ??= {};
  runs[key][repeat] = fs.readFileSync(file, 'utf8').trim().split('\n').map((l) => JSON.parse(l));
}
const mib = (b) => (b / 1048576).toFixed(1);
const pair = (values) => values.map((v) => (v === undefined ? '-' : v)).join(' / ');
for (const [key, repeats] of Object.entries(runs)) {
  console.log(`\n## ${key} (repeat ${Object.keys(repeats).join(' / ')})`);
  const lines = Object.values(repeats);
  const phase = (l, p) => l.find((o) => o.phase === p);
  console.log('| Phase | q/s | all p50 | p95 | p99 | max | peak private MiB | runs |');
  console.log('| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |');
  for (const p of ['idle', 'writing', 'dirty', 'after'].filter((p) => lines.every((l) => phase(l, p)))) {
    const os = lines.map((l) => phase(l, p));
    console.log(
      `| ${p} | ${pair(os.map((o) => o.reads.queries_per_s.toFixed(0)))} | ${pair(os.map((o) => o.reads.all.p50_ms))} | ${pair(os.map((o) => o.reads.all.p95_ms))} | ${pair(os.map((o) => o.reads.all.p99_ms))} | ${pair(os.map((o) => o.reads.all.max_ms))} | ${pair(os.map((o) => mib(o.memory.sampled_phase_peak_private_bytes)))} | ${pair(os.map((o) => o.stats.runs))} |`,
    );
  }
  const w = lines.map((l) => phase(l, 'writing').writes);
  console.log(
    `writes: docs/s ${pair(w.map((x) => x.documents_per_s.toFixed(0)))}, commit p50/p95/max ${pair(w.map((x) => `${x.commit.p50_ms}/${x.commit.p95_ms}/${x.commit.max_ms}`))} ms, tick p95/max ${pair(w.map((x) => `${x.tick.p95_ms}/${x.tick.max_ms}`))} ms, pending ticks ${pair(w.map((x) => `${x.pending_ticks}/${x.batches}`))}`,
  );
  console.log(`maintain after writing: ${pair(lines.map((l) => phase(l, 'maintain').maintain_ms.toFixed(0)))} ms`);
  console.log('| Group (p50 / p95 ms) | idle | writing | after |');
  console.log('| --- | --- | --- | --- |');
  for (const g of Object.keys(phase(lines[0], 'idle').reads.groups)) {
    const cell = (p) => pair(lines.map((l) => { const v = phase(l, p).reads.groups[g]; return `${v.p50_ms}/${v.p95_ms}`; }));
    console.log(`| ${g} | ${cell('idle')} | ${cell('writing')} | ${cell('after')} |`);
  }
}
