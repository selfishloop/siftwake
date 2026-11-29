// Summarize a run.ps1 output directory: node summary.mjs <dir>
// Seed: total/write/derived ms, peak private commit, bytes. Files: bytes per
// extension. Matrices: per case the median of its samples, then the sum over
// the cases, first page (capped) and exact count separately.
import fs from 'node:fs';
import path from 'node:path';
const dir = process.argv[2];
const med = (a) => { const s = [...a].sort((x, y) => x - y); return s.length % 2 ? s[s.length >> 1] : (s[s.length / 2 - 1] + s[s.length / 2]) / 2; };
const lines = (f) => fs.readFileSync(f, 'utf8').split('\n').filter((l) => l.trim()).map((l) => JSON.parse(l));
const tags = new Map();
for (const f of fs.readdirSync(dir)) {
  const m = f.match(/^(\d+)-([^-]+)-(.+)\.(jsonl|json)$/);
  if (!m) continue;
  const [, round, arm, what] = m;
  if (!tags.has(arm)) tags.set(arm, {});
  const t = tags.get(arm);
  (t[what] ??= []).push({ round, file: path.join(dir, f) });
}
for (const [arm, t] of tags) {
  console.log(`== ${arm}`);
  for (const { round, file } of t.seed ?? []) {
    const r = lines(file).find((x) => x.mode === 'seed');
    console.log(`  seed r${round}: total ${(r.total_ms / 1000).toFixed(2)} s, write ${(r.write_ms / 1000).toFixed(2)} s, derived ${((r.derived_ms ?? 0) / 1000).toFixed(2)} s, peak private ${(r.memory.os_lifetime_peak_private_commit_bytes / 2 ** 20).toFixed(1)} MiB, bytes ${(r.bytes / 1e6).toFixed(1)} MB`);
  }
  for (const { round, file } of t.files ?? []) {
    const r = JSON.parse(fs.readFileSync(file, 'utf8').replace(/^﻿/, ''));
    const list = Array.isArray(r) ? r : [r];
    const total = list.reduce((s, x) => s + Number(x.bytes), 0);
    console.log(`  files r${round}: ${(total / 1e6).toFixed(1)} MB  ` + list.filter((x) => Number(x.bytes)).map((x) => `${x.ext || '-'} ${(Number(x.bytes) / 1e6).toFixed(1)}`).join(', '));
  }
  for (const mode of ['prefix', 'word', 'substring']) {
    for (const { round, file } of t[`matrix-${mode}`] ?? []) {
      const cases = { true: new Map(), false: new Map() };
      for (const r of lines(file)) for (const c of r.calls ?? []) {
        const m = cases[c.capped];
        if (!m.has(c.case)) m.set(c.case, []);
        m.get(c.case).push(c.ms);
      }
      const sum = (m) => [...m.values()].reduce((s, a) => s + med(a), 0);
      console.log(`  ${mode} r${round}: first page ${sum(cases.true).toFixed(1)} ms / ${cases.true.size} cases, exact ${sum(cases.false).toFixed(1)} ms / ${cases.false.size}`);
    }
  }
}
