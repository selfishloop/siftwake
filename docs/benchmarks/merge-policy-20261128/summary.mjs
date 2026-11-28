// node summary.mjs <dir> <rounds> <configs...>: per config seed and probe medians.
import fs from 'node:fs';
const [dir, rounds, ...cfgs] = process.argv.slice(2);
const med = (a) => { const s = [...a].sort((x, y) => x - y); return (s[(s.length - 1) >> 1] + s[s.length >> 1]) / 2; };
let base;
for (const c of cfgs) {
  const seeds = [], sums = {}, rows = [];
  for (let r = 0; r < +rounds; r++) {
    const sd = JSON.parse(fs.readFileSync(`${dir}/${r}-${c}.jsonl.seed.jsonl`, 'utf8').trim().split('\n').pop());
    seeds.push(sd);
    const res = {};
    for (const l of fs.readFileSync(`${dir}/${r}-${c}.jsonl`, 'utf8').split('\n').filter(Boolean)) {
      const x = JSON.parse(l); if (x.mode !== 'probe') continue; sd.runs = x.runs;
      const k = `${x.text}|${x.capped}|${x.full}|${x.limit}`;
      (sums[k] ??= []).push(med(x.ms)); res[k] = `${x.total}/${x.hits}`;
    }
    base ??= res;
    for (const k in base) if (base[k] !== res[k]) throw new Error(`result mismatch ${c} ${k}`);
    rows.push(r);
  }
  const keys = Object.keys(sums), m = (k) => med(sums[k]);
  const s = (p) => keys.filter(p).reduce((a, k) => a + m(k), 0);
  const f = (g) => med(seeds.map(g));
  console.log(`${c.padEnd(7)} total ${(f((x) => x.total_ms) / 1000).toFixed(2)} write ${(f((x) => x.write_ms) / 1000).toFixed(2)} maint ${(f((x) => x.total_ms - x.write_ms - x.derived_ms) / 1000).toFixed(2)} derived ${(f((x) => x.derived_ms) / 1000).toFixed(2)} cpu ${(f((x) => x.cpu_ms) / 1000).toFixed(1)} commit-p50 ${f((x) => med(x.commits_ms)).toFixed(1)} bytes ${(seeds[0].bytes / 1e6).toFixed(1)} runs ${seeds[0].runs} peak ${(f((x) => x.memory.os_lifetime_peak_private_commit_bytes) / 1048576).toFixed(1)} | first+50 ${s((k) => k.endsWith('|true|true|50')).toFixed(2)} exact+50 ${s((k) => k.includes('|false|true|50')).toFixed(2)} limit1-keys ${s((k) => k.endsWith('|false|1')).toFixed(2)}`);
  console.log('        per round total', seeds.map((x) => (x.total_ms / 1000).toFixed(1)).join(' '));
}
