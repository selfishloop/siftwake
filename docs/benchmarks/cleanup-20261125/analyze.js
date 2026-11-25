// Summary of one cleanup step: node analyze.js <step folder>
const fs = require('fs');
const path = require('path');
const dir = process.argv[2];
const rows = (f) => fs.readFileSync(path.join(dir, f), 'utf8').split('\n').filter(Boolean).map(JSON.parse);
const med = (a) => { a = a.slice().sort((x, y) => x - y); return a[Math.floor(a.length / 2)]; };
const p95 = (a) => { a = a.slice().sort((x, y) => x - y); return a[Math.min(a.length - 1, Math.floor(a.length * 0.95))]; };
const out = [];
const ingest = rows('ingest.jsonl');
for (const arm of ['old', 'new']) {
    const r = ingest.filter((x) => x.label === arm);
    out.push(`${arm} ingest: total ${med(r.map((x) => x.total_ms)).toFixed(0)} ms, commits ${med(r.map((x) => x.commit_ms)).toFixed(0)} ms, ` +
        `maintain ${med(r.map((x) => x.maintain_ms)).toFixed(0)} ms, peak private ${med(r.map((x) => x.memory.sampled_phase_peak_private_bytes / 1048576)).toFixed(2)} MiB, idx ${med(r.map((x) => x.idx_bytes))} B`);
}
const s = rows('samples.jsonl');
const setup = s.filter((r) => r.mode === 'setup');
const names = setup[0].digests.map((d) => d.text);
const labels = [...new Set(s.map((r) => r.label))];
const sums = {};
out.push('', 'label | arms | first-page p95 sum (ms) | sealed open (ms) | read peak private (MiB)');
for (const l of labels) {
    const blocks = [...new Set(s.filter((r) => r.label === l).map((r) => r.block))];
    const perArm = blocks.map((b) => {
        const calls = {};
        for (const r of s) if (r.label === l && r.block === b && r.mode === 'round') for (const c of r.calls) (calls[c.case] ??= []).push(c.ms);
        return names.reduce((t, _, i) => t + p95(calls[i]), 0);
    });
    sums[l] = med(perArm);
    const open = med(setup.filter((r) => r.label === l).map((r) => r.sealed_open_ms));
    const mem = med(s.filter((r) => r.label === l && r.mode === 'done').map((r) => r.memory.sampled_phase_peak_private_bytes / 1048576));
    out.push(`${l} | ${blocks.length} | ${sums[l].toFixed(1)} | ${open.toFixed(1)} | ${mem.toFixed(2)}`);
}
out.push('');
for (const c of ['prefix+full', 'substring+full']) {
    const a = setup.filter((r) => r.label === `old/${c}`).map((r) => JSON.stringify(r.digests));
    const b = setup.filter((r) => r.label === `new/${c}`).map((r) => JSON.stringify(r.digests));
    const ratio = sums[`new/${c}`] / sums[`old/${c}`];
    out.push(`${c}: new/old p95 sum ${ratio.toFixed(3)} (within 5%: ${ratio <= 1.05}); pages equal: ${new Set([...a, ...b]).size === 1}`);
}
console.log(out.join('\n'));
