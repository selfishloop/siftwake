// phase timeline with max private per phase interval
import fs from 'node:fs';
const ls = fs.readFileSync(process.argv[2], 'utf8').split(/\r?\n/);
const phases = [], mem = [];
for (const l of ls) { const p = l.split(' '); if (p[0] === 'PHASE') phases.push([p[1], +p[2]]); if (p[0] === 'MEM') mem.push([+p[1], +p[2]]); }
const t0 = phases[0][1];
for (let i = 0; i < phases.length; i++) {
  const [n, t] = phases[i]; const end = i + 1 < phases.length ? phases[i + 1][1] : Infinity;
  const xs = mem.filter(([x]) => x >= t && x < end).map(([, v]) => v);
  console.log(n.padEnd(20), ((t - t0) / 1000).toFixed(1).padStart(8), 'ms', 'max private', xs.length ? (Math.max(...xs) / 1048576).toFixed(1) : '-', 'MiB', 'samples', xs.length);
}
