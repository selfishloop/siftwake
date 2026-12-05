// node summary.mjs <run-dir>: C ABI 50k summary, both blocks.
import fs from 'node:fs';
const dir = process.argv[2];
const read = (f) => fs.readFileSync(`${dir}/${f}`, 'utf8').split('\n').filter(Boolean).map((l) => JSON.parse(l));
const files = fs.readdirSync(dir);
const blocks = [...new Set(files.map((f) => f.split('-')[0]).filter((b) => /^[0-9]$/.test(b)))];
const mib = (b) => (b / 1048576).toFixed(1);
const q = (xs, p) => { const s = [...xs].sort((a, b) => a - b); return s[Math.min(s.length - 1, Math.ceil(p * s.length) - 1)]; };
const span = (xs, f = (x) => x) => { const v = xs.map(f); const lo = Math.min(...v), hi = Math.max(...v); return lo === hi ? `${lo}` : `${lo}–${hi}`; };
const seeds = blocks.map((b) => read(`${b}-seed.jsonl`)[0]);
console.log('seed write s', span(seeds, (s) => +(s.write_ms / 1000).toFixed(2)));
console.log('commit p50 ms', span(seeds, (s) => +q(s.commits_ms, 0.5).toFixed(1)), 'p95', span(seeds, (s) => +q(s.commits_ms, 0.95).toFixed(1)));
console.log('maintenance s', span(seeds, (s) => +(s.maintain_ms / 1000).toFixed(2)), 'ticks', span(seeds, (s) => s.ticks));
console.log('substring', seeds[0].substring_queries, 'queries, sum ms before maintenance', span(seeds, (s) => +s.substring_before_maintenance_ms.toFixed(1)), 'after', span(seeds, (s) => +s.substring_after_maintenance_ms.toFixed(1)));
console.log('disk MB written', span(seeds, (s) => +(s.bytes_written / 1e6).toFixed(1)), 'after maintenance', span(seeds, (s) => +(s.bytes / 1e6).toFixed(1)), 'runs', span(seeds, (s) => s.stats.runs));
console.log('seed peak private MiB', span(seeds, (s) => +mib(s.memory.os_lifetime_peak_private_commit_bytes)), 'after writes private', span(seeds, (s) => +mib(s.memory_written.private_bytes)));
const opens = blocks.flatMap((b) => [0, 1, 2, 3, 4, 5].map((i) => read(`${b}-open${i}.jsonl`)[0]));
console.log('open p50/p95 ms', q(opens.map((o) => o.open_ms), 0.5).toFixed(1), q(opens.map((o) => o.open_ms), 0.95).toFixed(1),
  'open->first p50/p95', q(opens.map((o) => o.first_ms), 0.5).toFixed(1), q(opens.map((o) => o.first_ms), 0.95).toFixed(1),
  'peak private', span(opens, (o) => +mib(o.memory.os_lifetime_peak_private_commit_bytes)));
const idles = blocks.map((b) => read(`${b}-idle.jsonl`)[0]);
console.log('idle private MiB', span(idles, (i) => +mib(i.memory.private_bytes)), 'ws', span(idles, (i) => +mib(i.memory.working_set_bytes)));
const m = blocks.flatMap((b) => read(`${b}-matrix.jsonl`));
const groups = {};
for (const r of m.filter((r) => r.mode === 'matrix')) for (const c of r.calls) ((groups[`${r.matching} ${r.order}`] ??= {})[c.query] ??= []).push(c.ms);
for (const [k, byQ] of Object.entries(groups)) {
  const med = Object.values(byQ).reduce((a, v) => a + q(v, 0.5), 0), p95 = Object.values(byQ).reduce((a, v) => a + q(v, 0.95), 0);
  console.log('matrix', k.padEnd(22), Object.keys(byQ).length, 'queries, sum of medians', med.toFixed(1), 'ms (p95', p95.toFixed(1) + ')');
}
const mm = m.filter((r) => r.mode === 'matrix-memory');
console.log('after matrix private MiB', span(mm, (r) => +mib(r.memory.private_bytes)), 'ws', span(mm, (r) => +mib(r.memory.working_set_bytes)));
