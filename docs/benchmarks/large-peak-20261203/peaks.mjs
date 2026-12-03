// node peaks.mjs <dir>: per large commit, MiB = peak private commit minus
// private commit after the document was built (the engine's share), commit ms.
import fs from 'node:fs';
const dir = process.argv[2];
for (const f of fs.readdirSync(dir).filter((f) => /-large\d\.jsonl$/.test(f)).sort()) {
  const j = JSON.parse(fs.readFileSync(`${dir}/${f}`, 'utf8').trim().split('\n')[0]);
  const mib = (b) => (b / 1048576).toFixed(1);
  console.log(f.padEnd(22), 'doc', j.doc, 'built', mib(j.memory_built.private_bytes),
    'peak', mib(j.memory.os_lifetime_peak_private_commit_bytes),
    'engine', mib(j.memory.os_lifetime_peak_private_commit_bytes - j.memory_built.private_bytes),
    'commit', j.commit_ms.toFixed(0), 'ms');
}
