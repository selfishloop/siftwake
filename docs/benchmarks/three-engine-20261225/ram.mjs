// node ram.mjs <report-dir>: memory per arm and phase, both blocks.
// Private = OS private commit of the benchmark process (not total process
// memory); WS = working set. "Engine share" = peak private commit minus
// private commit after the large document was built.
import fs from 'node:fs';
import path from 'node:path';
const dir = process.argv[2];
const files = fs.readdirSync(dir);
const plan = JSON.parse(fs.readFileSync(path.join(dir, 'plan.json'), 'utf8').replace(/^﻿/, ''));
const lines = (arm, tag) =>
  files.filter((f) => new RegExp('^[0-9]-' + arm + '-' + tag + '[.]jsonl$').test(f)).sort()
    .flatMap((f) => fs.readFileSync(path.join(dir, f), 'utf8').split('\n').filter(Boolean).map((l) => JSON.parse(l)));
const mib = (b) => (b / 1048576).toFixed(1);
const span = (xs) => {
  const v = xs.filter(Number.isFinite).map((x) => +mib(x));
  if (!v.length) return '-';
  const lo = Math.min(...v), hi = Math.max(...v);
  return lo === hi ? lo.toFixed(1) : `${lo.toFixed(1)}–${hi.toFixed(1)}`;
};
const peak = (r) => r.memory?.os_lifetime_peak_private_commit_bytes;
const peakWs = (r) => r.memory?.os_lifetime_peak_working_set_bytes;
const pick = (arm, tag, mode) => lines(arm, tag).filter((r) => !mode || r.mode === mode);
const SEED = 'seed(-retry[0-9])?';
const rows = [
  ['Seed (50k load + maintenance): peak private', (a) => span(pick(a, SEED).map(peak))],
  ['Seed: peak working set', (a) => span(pick(a, SEED).map(peakWs))],
  ['Warm open to first result: peak private', (a) => span(pick(a, 'open[0-9]').map(peak))],
  ['Warm open: peak working set', (a) => span(pick(a, 'open[0-9]').map(peakWs))],
  ['Idle after open: private', (a) => span(pick(a, 'idle').map((r) => r.memory.private_bytes))],
  ['Idle: working set', (a) => span(pick(a, 'idle').map((r) => r.memory.working_set_bytes))],
  ['After 41-query matrix: private', (a) => span(pick(a, 'matrix', 'matrix-memory').map((r) => r.memory.private_bytes))],
  ['After matrix: working set', (a) => span(pick(a, 'matrix', 'matrix-memory').map((r) => r.memory.working_set_bytes))],
  ['Matrix: peak private', (a) => span(pick(a, 'matrix', 'matrix-memory').map(peak))],
  ['After matrix with large docs: private', (a) => span(pick(a, 'matrix-large', 'matrix-memory').map((r) => r.memory.private_bytes))],
  ['After matrix with large docs: working set', (a) => span(pick(a, 'matrix-large', 'matrix-memory').map((r) => r.memory.working_set_bytes))],
  ...[0, 1, 2].map((i) => [`${['2', '8', '32'][i]} MiB document: engine share`,
    (a) => span(pick(a, `large${i}`).map((r) => peak(r) - r.memory_built.private_bytes))]),
  ['32 MiB document: process peak private', (a) => span(pick(a, 'large2').map(peak))],
  ['Maintenance after large docs: peak private', (a) => span(pick(a, 'large-maintain').map(peak))],
];
console.log(['MiB', ...plan.arms].join(' | '));
for (const [name, f] of rows) console.log([name, ...plan.arms.map((a) => { try { return f(a); } catch (e) { return 'ERR ' + String(e.message).slice(0, 40); } })].join(' | '));
