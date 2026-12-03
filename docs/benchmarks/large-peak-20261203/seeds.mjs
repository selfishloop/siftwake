// node seeds.mjs <dir>: per binary, 50k seed load time, total with maintenance,
// CPU and peak private commit of the seed process.
import fs from 'node:fs';
const dir = process.argv[2];
for (const f of fs.readdirSync(dir).filter((f) => /-seed\.jsonl$/.test(f)).sort()) {
  const j = JSON.parse(fs.readFileSync(`${dir}/${f}`, 'utf8').trim().split('\n')[0]);
  const mib = (b) => (b / 1048576).toFixed(1);
  console.log(f.padEnd(18), 'write', j.write_ms.toFixed(0), 'ms', 'total', j.total_ms.toFixed(0), 'ms',
    'cpu', j.cpu_ms.toFixed(0), 'ms', 'peak', mib(j.memory.os_lifetime_peak_private_commit_bytes), 'MiB',
    'bytes', j.bytes);
}
