// Summary of a reads.ps1 folder: node reads-summary.js <folder>...
// Per arm, two sums over the 41 cases: p95 (with 8 rounds this is the worst
// round, so it carries OS scheduling spikes) and median (robust to them).
const fs = require('fs');
const path = require('path');
const med = (a) => { a = a.slice().sort((x, y) => x - y); return a[Math.floor(a.length / 2)]; };
const p95 = (a) => { a = a.slice().sort((x, y) => x - y); return a[Math.min(a.length - 1, Math.floor(a.length * 0.95))]; };
for (const dir of process.argv.slice(2)) {
    const L = fs.readFileSync(path.join(dir, 'samples.jsonl'), 'utf8').split('\n').filter(Boolean).map(JSON.parse);
    const n = L.find((r) => r.mode === 'setup').digests.length;
    const arms = {};
    for (const r of L) {
        if (r.mode !== 'round') continue;
        const a = (arms[r.label + '|' + r.block] ??= { label: r.label, c: {} });
        for (const c of r.calls) (a.c[c.case] ??= []).push(c.ms);
    }
    const by = {};
    for (const a of Object.values(arms)) {
        let sp = 0, sm = 0;
        for (let i = 0; i < n; i++) { sp += p95(a.c[i]); sm += med(a.c[i]); }
        const b = (by[a.label] ??= { p: [], m: [] });
        b.p.push(sp); b.m.push(sm);
    }
    const pages = new Set(L.filter((r) => r.mode === 'setup').map((r) => JSON.stringify(r.digests))).size === 1;
    const o = by['old/prefix+full'], w = by['new/prefix+full'];
    console.log(`${path.basename(dir)}: p95 sum old ${med(o.p).toFixed(1)} new ${med(w.p).toFixed(1)} (${(med(w.p) / med(o.p)).toFixed(3)}); ` +
        `median sum old ${med(o.m).toFixed(1)} new ${med(w.m).toFixed(1)} (${(med(w.m) / med(o.m)).toFixed(3)}); ` +
        `median-sum spread old ${Math.min(...o.m).toFixed(1)}-${Math.max(...o.m).toFixed(1)} new ${Math.min(...w.m).toFixed(1)}-${Math.max(...w.m).toFixed(1)}; pages equal: ${pages}`);
}
