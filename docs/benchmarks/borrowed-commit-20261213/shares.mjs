// node shares.mjs <dir>: per label and arm, each large commit's engine share
// in MiB: the OS lifetime peak private commit right after the commit
// (`memory_committed`) minus private bytes before it (`memory_built`), own
// process; then the same with the final peak (C ABI: after `doc_stat` too).
// HIDDEN marks a peak from building the document that the commit did not
// pass, so that share is not measured. Private = the bench process's OS
// private commit, not total process memory.
import fs from 'node:fs';
const dir = process.argv[2];
const mib = (b) => (b / 1048576).toFixed(1);
const one = (path) => JSON.parse(fs.readFileSync(path, 'utf8').trim().split('\n').pop());
const labels = fs.readdirSync(dir).filter((d) => fs.existsSync(`${dir}/${d}/complete.json`)).sort();
for (const label of labels) {
  for (const arm of ['engine', 'capi']) {
    const cells = [0, 1, 2].map((i) => {
      const l = one(`${dir}/${label}/${arm}-large${i}.jsonl`);
      const base = l.memory_built.private_bytes;
      const committed = l.memory_committed.os_lifetime_peak_private_commit_bytes;
      const final = l.memory.os_lifetime_peak_private_commit_bytes;
      const hidden = l.memory_built.os_lifetime_peak_private_commit_bytes >= committed ? ' HIDDEN' : '';
      return `${mib(committed - base)}/${mib(final - base)} ${l.commit_ms.toFixed(0)} ms${hidden}`;
    });
    const m = one(`${dir}/${label}/${arm}-maintain.jsonl`);
    console.log(
      `${label.padEnd(8)} ${arm.padEnd(6)} 2|8|32 MiB commit share/final, time: ${cells.join(' | ')}` +
        ` || maintain peak ${mib(m.memory.os_lifetime_peak_private_commit_bytes)} MiB`,
    );
  }
}
