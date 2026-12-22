// node compare.cjs BEFORE AFTER [percent=10]: two result directories of run.sh
// (docs/benchmarks/suite/RUN). Lists what moved by more than the limit, and
// with one directory given twice the numbers themselves. A row marked "?" has
// a spread between its own repeats as large as the change: measure it again.
const fs = require('fs'), path = require('path');
const [before, after, limit = 10] = process.argv.slice(2);
const median = v => { const s = [...v].sort((a, b) => a - b), n = s.length; return (s[(n - 1) >> 1] + s[n >> 1]) / 2; };
function load(dir) {
  const values = {}, bad = [];
  const add = (key, v) => { if (typeof v === 'number' && isFinite(v)) (values[key] ??= []).push(v); };
  for (const mode of ['default', 'light']) for (const phase of ['commit', 'scale', 'concurrent', 'churn', 'memory', 'soak-fixed', 'soak-grow', 'soak-2h', 'soak-8h']) {
    const file = [path.join(dir, mode, phase + '.jsonl'), mode === 'default' && path.join(dir, phase + '.jsonl')].find(f => f && fs.existsSync(f));
    if (!file) continue;
    for (const line of fs.readFileSync(file, 'utf8').split('\n').filter(Boolean)) {
      const { label, data: d } = JSON.parse(line), who = label.split('/')[0];
      if (d.status === 'FAIL') bad.push(`${mode} ${phase} ${label} ${d.mode ?? ''} ${d.documents ?? ''} ${d.error ?? ''}`);
      if (d.mode === 'commit' && d.ms) {
        const k = `${phase} ${who} batch ${d.batch}`;
        add(k + ' p50 ms', d.ms.p50); add(k + ' p95 ms', d.ms.p95); add(k + ' written kB', d.written_kb_per_commit); add(k + ' cpu ms', d.cpu_ms_per_commit);
      } else if (d.mode === 'search') for (const q of d.rows) add(`${phase} ${who} ${d.documents} ${q.query} ${q.how} p50 ms`, q.warm_ms?.p50);
      else if (phase === 'scale' && d.disk_mb) {
        const k = `${phase} ${who} ${d.documents}`;
        add(k + ' ms/1000 docs', 1e6 / d.documents_per_s); add(k + ' disk MB', d.disk_mb); add(k + ' maintenance s', d.maintenance_s); add(k + ' write amplification', d.write_amplification);
      } else if (d.mode === 'concurrent') {
        const k = `${phase} ${mode} ${d.readers} readers${d.writer ? ' + writer' : ''}`;
        add(k + ' p50 ms', d.ms?.p50); add(k + ' p99 ms', d.ms?.p99); add(k + ' commit p50 ms', d.commit_ms?.p50);
      } else if (phase === 'churn' && d.write_amplification) add(`${phase} write amplification`, d.write_amplification);
    }
  }
  return { values, bad };
}
const a = load(before), b = load(after), same = path.resolve(before) === path.resolve(after);
for (const [name, x] of [['before', a], ['after', b]]) if (x.bad.length) console.log(`FAIL lines, ${name}:\n  ${x.bad.join('\n  ')}`);
const rows = [], keys = Object.keys(b.values);
for (const k of keys) {
  if (same) { console.log(k.padEnd(60), median(b.values[k]).toFixed(3)); continue; }
  if (!a.values[k]) continue;
  const x = median(a.values[k]), y = median(b.values[k]), change = (y / x - 1) * 100;
  // Below 20 microseconds the clock and the scheduler decide.
  if (!(Math.abs(change) > limit) || (k.endsWith(' ms') && Math.max(x, y) < 0.02)) continue;
  const spread = Math.max(...[a, b].map(s => { const v = s.values[k], m = median(v); return (Math.max(...v) - Math.min(...v)) / m * 100; }));
  rows.push([change, `${spread > Math.abs(change) ? '?' : ' '} ${k.padEnd(60)} ${x.toFixed(3).padStart(10)} ${y.toFixed(3).padStart(10)} ${(change > 0 ? '+' : '') + change.toFixed(0)}%`]);
}
if (!same) {
  rows.sort((p, q) => q[0] - p[0]);
  const both = keys.filter(k => a.values[k]).length;
  console.log(`${both} numbers in both runs; smaller is better in every one. Moved by more than ${limit}%:`);
  console.log('  worse:'); rows.filter(r => r[0] > 0).forEach(r => console.log(r[1]));
  console.log('  better:'); rows.filter(r => r[0] < 0).reverse().forEach(r => console.log(r[1]));
  if (!both) process.exitCode = 1;
}
