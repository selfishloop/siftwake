// long.cjs DIR: the longest commits of each load with their steps, beside the disk in that second.
const fs = require('fs'), path = require('path'), dir = process.argv[2], most = +process.argv[3] || 10;
const read = f => { const b = fs.readFileSync(path.join(dir, f)); return b[0] === 0xff ? b.toString('utf16le') : b.toString('utf8'); };
for (const f of fs.readdirSync(dir).filter(f => f.endsWith('.steps.txt'))) {
  const text = read(f).replace(/[\r\n]+/g, ''), name = f.slice(0, -10);
  const rows = [...text.matchAll(/\{"at_s".*?"segments":\d+\}(?:,\{.*?\})*\]?\}?\}/g)].map(m => { try { return JSON.parse(m[0]); } catch { const at = /"at_s":([\d.]+)/.exec(m[0]); return { at_s: +at[1], raw: m[0], long: { long_ms: +(/"long_ms":(\d+)/.exec(m[0]) || [])[1] } }; } });
  const all = rows.map(r => ({ at: r.at_s, commit: r.commit, l: Array.isArray(r.long) ? r.long[0] : r.long })).sort((a, b) => b.l.long_ms - a.l.long_ms);
  const disk = read(name + '.disk.txt').split(/\r?\n/).filter(l => /^"\d/.test(l)).map(l => l.split(',').map(x => x.replace(/"/g, '')));
  console.log('==', name, 'commits >= 250 ms:', all.length, 'over 400:', all.filter(r => r.l.long_ms > 400).length);
  for (const r of all.slice(0, most)) {
    const d = [-1, 0, 1].map(k => disk[Math.floor(r.at) + k]).filter(Boolean).map(d => `${(d[1] / 1e6) | 0}MB/s q${+d[2]} ${(d[3] * 1000).toFixed(0)}ms cpu${(+d[6]) | 0}`).join(' | ');
    console.log(r.l.long_ms, 'at', r.at.toFixed(0), 'runs', r.l.segments, (r.l.phases || [r.raw]).map(p => Array.isArray(p) ? p.join(' ') : p).join(', '), '##', d);
  }
}
