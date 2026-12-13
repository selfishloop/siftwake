// node peaks.mjs <dir>: per label (before1, after1, ...) and arm, the
// maintenance step's OS lifetime peak private commit (open + maintenance,
// own process), its private after open, its duration, and the large commits'
// engine share (peak private minus private after the document was built).
// Private = OS private commit of the bench process, not total process memory.
import fs from 'node:fs';
const dir = process.argv[2];
const mib = (b) => (b / 1048576).toFixed(1);
const one = (path) => JSON.parse(fs.readFileSync(path, 'utf8').trim().split('\n').pop());
const labels = fs.readdirSync(dir).filter((d) => fs.existsSync(`${dir}/${d}/complete.json`)).sort();
const rows = [];
for (const label of labels) {
  for (const arm of ['engine', 'capi']) {
    const m = one(`${dir}/${label}/${arm}-maintain.jsonl`);
    const opened = m.memory_opened ? mib(m.memory_opened.private_bytes) : '-';
    const shares = [0, 1, 2].map((i) => {
      const l = one(`${dir}/${label}/${arm}-large${i}.jsonl`);
      return mib(l.memory.os_lifetime_peak_private_commit_bytes - l.memory_built.private_bytes);
    });
    const seed = one(`${dir}/${label}/${arm}-seed.jsonl`);
    rows.push(
      `${label.padEnd(8)} ${arm.padEnd(6)} maintain peak ${mib(m.memory.os_lifetime_peak_private_commit_bytes)} MiB` +
        ` (opened ${opened}) ${(m.ms ?? m.maintain_ms).toFixed(0)} ms` +
        ` | large commit share 2/8/32 MiB: ${shares.join(' / ')}` +
        ` | seed peak ${mib(seed.memory.os_lifetime_peak_private_commit_bytes)} MiB` +
        ` | bytes after ${m.bytes_after}`,
    );
  }
}
console.log(rows.join('\n'));
