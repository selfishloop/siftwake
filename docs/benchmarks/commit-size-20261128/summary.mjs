// node summary.mjs <dir>: seed and probe per arm/batch, both rounds.
import fs from 'node:fs';
const dir = process.argv[2];
const med = (a) => { const s = [...a].sort((x, y) => x - y); return (s[(s.length - 1) >> 1] + s[s.length >> 1]) / 2; };
const by = {}, ref = {};
for (const f of fs.readdirSync(dir).filter((f) => f.endsWith('.seed.jsonl'))) {
  const [, r, arm, b] = f.match(/^(\d)-(\w+)-b(\d+)-a\d+/);
  const seed = JSON.parse(fs.readFileSync(`${dir}/${f}`, 'utf8').trim().split('\n').pop());
  const probe = `${dir}/${f.replace('.seed.jsonl', '.probe.jsonl')}`;
  const sums = { first: 0, exact: 0, keys1: 0 };
  for (const l of fs.readFileSync(probe, 'utf8').split('\n').filter(Boolean)) {
    const x = JSON.parse(l); if (x.mode !== 'probe') continue;
    const k = `${x.text}|${x.capped}|${x.full}|${x.limit}`;
    const v = `${x.total}/${x.hits}`;
    if (ref[k] && ref[k] !== v) throw new Error(`mismatch ${f} ${k} ${v} vs ${ref[k]}`);
    ref[k] ??= v;
    const m = med(x.ms);
    if (x.full && x.limit === 50) sums[x.capped ? 'first' : 'exact'] += m;
    if (!x.full && x.limit === 1 && !x.capped) sums.keys1 += m;
  }
  (by[`${arm} ${b.padStart(4)}`] ??= []).push({ r, seed, sums });
}
for (const [k, rs] of Object.entries(by).sort()) {
  const s = (g) => rs.map(g).map((v) => v.toFixed(2)).join('/');
  console.log(`${k}  total ${s((x) => x.seed.total_ms / 1000)} write ${s((x) => x.seed.write_ms / 1000)} maint ${s((x) => (x.seed.total_ms - x.seed.write_ms - x.seed.derived_ms) / 1000)} derived ${s((x) => x.seed.derived_ms / 1000)} cpu ${s((x) => x.seed.cpu_ms / 1000)} peak ${s((x) => x.seed.memory.os_lifetime_peak_private_commit_bytes / 1048576)} MiB disk ${(rs[0].seed.bytes / 1e6).toFixed(1)} segs ${rs[0].seed.segments} | first+50 ${s((x) => x.sums.first)} exact+50 ${s((x) => x.sums.exact)} keys1 ${s((x) => x.sums.keys1)}`);
}
