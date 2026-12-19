// node analyze.mjs <report-dir>: per arm, both blocks pooled.
import fs from 'node:fs';
import path from 'node:path';

const dir = process.argv[2];
const files = fs.readdirSync(dir);
const read = (name) => {
  const f = path.join(dir, name);
  if (!fs.existsSync(f)) return [];
  return fs.readFileSync(f, 'utf8').split('\n').filter(Boolean).map((l) => JSON.parse(l));
};
const rows = (arm, tag) =>
  files
    .filter((f) => f.endsWith('.jsonl') && new RegExp(`^\\d-${arm}-${tag}\\.jsonl$`).test(f))
    .flatMap(read);
const q = (xs, p) => {
  const s = [...xs].sort((a, b) => a - b);
  return s.length ? s[Math.min(s.length - 1, Math.ceil(p * s.length) - 1)] : NaN;
};
const med = (xs) => q(xs, 0.5);
const mib = (b) => (b / 1048576).toFixed(1);
const f1 = (x) => (Number.isFinite(x) ? x.toFixed(1) : '-');
const plan = JSON.parse(fs.readFileSync(path.join(dir, 'plan.json'), 'utf8').replace(/^﻿/, ''));
const out = {};
for (const arm of plan.arms) {
  const o = (out[arm] = {});
  const seeds = rows(arm, 'seed(-retry\\d)?');
  o.seed_total_ms = seeds.map((s) => s.total_ms);
  o.seed_write_ms = seeds.map((s) => s.write_ms);
  o.seed_cpu_ms = seeds.map((s) => s.cpu_ms);
  o.seed_bytes = seeds.map((s) => s.bytes);
  o.seed_peak_private_mib = seeds.map((s) => mib(s.memory.os_lifetime_peak_private_commit_bytes));
  o.commit_p50_p95 = seeds.map((s) => [med(s.commits_ms), q(s.commits_ms, 0.95)].map(f1));
  const opens = rows(arm, 'open\\d');
  o.open_ms_p50_p95 = [med(opens.map((x) => x.open_ms)), q(opens.map((x) => x.open_ms), 0.95)].map(f1);
  o.first_result_ms_p50_p95 = [med(opens.map((x) => x.first_ms)), q(opens.map((x) => x.first_ms), 0.95)].map(f1);
  const idle = rows(arm, 'idle');
  o.idle_private_mib = idle.map((x) => mib(x.memory.private_bytes));
  for (const tag of ['matrix', 'matrix-large']) {
    const m = rows(arm, tag).filter((r) => r.mode === 'matrix');
    const byCase = {};
    for (const r of m)
      for (const c of r.calls) (byCase[`${c.capped ? 'first' : 'exact'}|${c.case}`] ??= []).push(c.ms);
    const sum = (kind, p) =>
      Object.entries(byCase)
        .filter(([k]) => k.startsWith(kind))
        .reduce((a, [, v]) => a + q(v, p), 0);
    o[tag] = {
      first_median_sum_ms: f1(sum('first', 0.5)),
      first_p95_sum_ms: f1(sum('first', 0.95)),
      exact_median_sum_ms: f1(sum('exact', 0.5)),
      exact_p95_sum_ms: f1(sum('exact', 0.95)),
      round_wall_p50_ms: f1(med(m.map((r) => r.wall_ms))),
      per_case_median_ms: Object.fromEntries(Object.entries(byCase).map(([k, v]) => [k, +med(v).toFixed(2)])),
    };
    const mem = files.filter((f) => new RegExp(`^\\d-${arm}-${tag}\\.jsonl$`).test(f));
    o[tag].rounds = m.length;
    o[tag].files = mem;
  }
  for (let i = 0; i < 3; i++) {
    const l = rows(arm, `large${i}`);
    o[`large${i}`] = {
      text_mib: l.map((x) => mib(x.text_bytes)),
      commit_ms: l.map((x) => f1(x.commit_ms)),
      finish_ms: l.map((x) => f1(x.finish_ms)),
      built_private_mib: l.map((x) => mib(x.memory_built.private_bytes)),
      opened_private_mib: l.map((x) => mib(x.memory_opened.private_bytes)),
      peak_private_mib: l.map((x) => mib(x.memory.os_lifetime_peak_private_commit_bytes)),
      engine_peak_over_built_mib: l.map((x) =>
        mib(x.memory.os_lifetime_peak_private_commit_bytes - x.memory_built.private_bytes)),
      disk_added_bytes: l.map((x) => x.bytes_after - x.bytes_before),
    };
  }
  const lm = rows(arm, 'large-maintain');
  o.large_maintain = {
    ms: lm.map((x) => f1(x.ms)),
    bytes_before: lm.map((x) => x.bytes_before),
    bytes_after: lm.map((x) => x.bytes_after),
    segments: lm.map((x) => x.segments),
  };
  const v = rows(arm, 'visibility(-retry\\d)?').filter((x) => x.mode === 'visibility');
  o.visibility = {
    n: v.length,
    commit_ms_p50_p95_max: [med(v.map((x) => x.commit_ms)), q(v.map((x) => x.commit_ms), 0.95), Math.max(...v.map((x) => x.commit_ms))].map(f1),
    visible_ms_p50_p95_max: [med(v.map((x) => x.visible_ms)), q(v.map((x) => x.visible_ms), 0.95), Math.max(...v.map((x) => x.visible_ms))].map(f1),
  };
}
const retries = path.join(dir, 'retries.log');
out.retries = fs.existsSync(retries) ? fs.readFileSync(retries, 'utf8').trim().split('\n') : [];
console.log(JSON.stringify(out, null, 1));
