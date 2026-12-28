// node table.mjs <summary.txt>: one line per measurement, arms as columns,
// and the fastest arm per query for the first page (fdb vs others).
import fs from 'node:fs';
const j = JSON.parse(fs.readFileSync(process.argv[2], 'utf8'));
const arms = Object.keys(j).filter((a) => a !== 'retries');
const r = (x) => (Array.isArray(x) ? x.join(' / ') : String(x));
const rows = [
  ['seed total ms', (a) => a.seed_total_ms.map((x) => (x / 1000).toFixed(2) + ' s')],
  ['seed write ms', (a) => a.seed_write_ms.map((x) => (x / 1000).toFixed(2) + ' s')],
  ['seed cpu', (a) => a.seed_cpu_ms.map((x) => (x / 1000).toFixed(1) + ' s')],
  ['disk MB', (a) => a.seed_bytes.map((x) => (x / 1e6).toFixed(1))],
  ['peak private MiB', (a) => a.seed_peak_private_mib],
  ['commit p50/p95', (a) => a.commit_p50_p95.map((x) => x.join('/'))],
  ['open p50/p95', (a) => a.open_ms_p50_p95],
  ['open->first p50/p95', (a) => a.first_result_ms_p50_p95],
  ['idle MiB', (a) => a.idle_private_mib],
  ['matrix first med sum (p95)', (a) => `${a.matrix.first_median_sum_ms} (${a.matrix.first_p95_sum_ms})`],
  ['matrix exact med sum', (a) => a.matrix.exact_median_sum_ms],
  ['large first med sum', (a) => a['matrix-large']?.first_median_sum_ms],
  ['32MiB commit', (a) => a.large2?.commit_ms],
  ['32MiB built MiB', (a) => a.large2?.built_private_mib],
  ['large maintain ms', (a) => a.large_maintain?.ms],
  ['disk after large MB', (a) => a.large_maintain?.bytes_after.map((x) => (x / 1e6).toFixed(1))],
  ['visible p50/p95', (a) => a.visibility?.visible_ms_p50_p95_max.slice(0, 2)],
];
console.log(['measure', ...arms].join(' | '));
for (const [name, f] of rows) console.log([name, ...arms.map((a) => { try { return r(f(j[a])); } catch { return '-'; } })].join(' | '));
const cases = Object.keys(j[arms[0]].matrix.per_case_median_ms).filter((k) => k.startsWith('first|'));
// Each Siftwake arm by itself against the other engines.
for (const own of arms.filter((a) => a.startsWith('fdb'))) {
const wins = Object.fromEntries(arms.filter((a) => a === own || !a.startsWith('fdb')).map((a) => [a, 0]));
let worst = 0;
for (const c of cases) {
  const vals = Object.keys(wins).map((a) => [a, j[a].matrix.per_case_median_ms[c]]);
  vals.sort((x, y) => x[1] - y[1]);
  wins[vals[0][0]]++;
  if (vals[0][0] !== own) worst = Math.max(worst, j[own].matrix.per_case_median_ms[c] - vals[0][1]);
}
console.log('fastest first page of', cases.length, JSON.stringify(wins), own, 'max behind', worst.toFixed(2), 'ms');
}
