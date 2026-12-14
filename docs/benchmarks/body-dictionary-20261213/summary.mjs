// node summary.mjs <label>...: per label, engine and C ABI seed, disk by
// file kind, private commit peaks, and search matrix sums of per-query medians.
import fs from 'node:fs';
const read = (f) => fs.readFileSync(f, 'utf8').split('\n').filter(Boolean).map((l) => JSON.parse(l));
const med = (xs) => { const s = [...xs].sort((a, b) => a - b); return s[s.length >> 1]; };
const mb = (b) => (b / 1e6).toFixed(1);
const mib = (b) => (b / 1048576).toFixed(1);
const kinds = (files) => {
  const out = {};
  for (const f of files) {
    const k = f.name.endsWith('.fdb') ? (f.name.startsWith('run-') ? 'fdb' : 'wal') : f.name.replace(/^run-[0-9a-f]+\./, '').replace(/^generation-[0-9a-f]+\./, '');
    out[k] = (out[k] || 0) + f.bytes;
  }
  return out;
};
const sums = (rows, key) => {
  const m = {};
  for (const r of rows.filter((r) => Array.isArray(r.calls))) for (const c of r.calls) {
    const k = key(r, c);
    if (k === null) continue;
    (m[k] = m[k] || []).push(c.ms);
  }
  const by = {};
  for (const [k, v] of Object.entries(m)) { const g = k.split('|')[0]; by[g] = (by[g] || 0) + med(v); }
  return by;
};
for (const label of process.argv.slice(2)) {
  console.log(`== ${label}`);
  const e = read(`${label}/engine-seed.jsonl`)[0];
  const c = read(`${label}/capi-seed.jsonl`)[0];
  console.log(`engine seed: write ${(e.write_ms / 1000).toFixed(2)} s, maintain+derived ${((e.total_ms - e.write_ms) / 1000).toFixed(2)} s (derived ${(e.derived_ms / 1000).toFixed(2)}), cpu ${(e.cpu_ms / 1000).toFixed(1)} s, disk ${mb(e.bytes)} MB, peak private ${mib(e.memory.os_lifetime_peak_private_commit_bytes)} MiB`);
  console.log(`capi seed: write ${(c.write_ms / 1000).toFixed(2)} s, maintain ${(c.maintain_ms / 1000).toFixed(2)} s (${c.ticks} ticks), cpu ${(c.cpu_ms / 1000).toFixed(1)} s, disk ${mb(c.bytes)} MB, peak private ${mib(c.memory.os_lifetime_peak_private_commit_bytes)} MiB, substring after maintenance ${c.substring_after_maintenance_ms.toFixed(1)} ms`);
  for (const arm of ['engine', 'capi']) {
    const k = kinds(JSON.parse(fs.readFileSync(`${label}/${arm}.files.json`, 'utf8')));
    console.log(`${arm} files MB: ` + Object.entries(k).sort((a, b) => b[1] - a[1]).map(([n, b]) => `${n} ${mb(b)}`).join(', '));
  }
  const em = read(`${label}/engine-matrix.jsonl`);
  const es = sums(em, (r, x) => `${x.capped ? 'first-page' : 'exact-count'}|${x.case}|${x.offset}|${x.limit}`);
  const mem = em.find((r) => r.mode === 'matrix-memory');
  console.log(`engine matrix sum of medians ms: ` + Object.entries(es).map(([k, v]) => `${k} ${v.toFixed(1)}`).join(', ') + `, private after ${mib(mem.memory.private_bytes)} MiB`);
  const cm = read(`${label}/capi-matrix.jsonl`);
  const cs = sums(cm, (r, x) => `${r.matching}/${r.order}|${x.query}`);
  console.log(`capi matrix sum of medians ms: ` + Object.entries(cs).map(([k, v]) => `${k} ${v.toFixed(1)}`).join(', '));
}
