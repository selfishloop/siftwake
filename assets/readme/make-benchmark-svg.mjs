// Writes benchmark-light.svg and benchmark-dark.svg next to this script:
// three small multiples from docs/THREE-ENGINE-50K-20261225.md (0.4.0-beta.2).
// Ranges are drawn at their midpoint and labelled as measured.
// Run: node assets/readme/make-benchmark-svg.mjs
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
// In the file names: browsers keep showing a cached picture of the same name.
const version = '0.4.0-beta.2';
const engines = ['Siftwake beta 2', 'Tantivy 0.27.0', 'SQLite FTS5'];
const panels = [
  {
    title: ['First 50 results,', '41 queries (ms)'],
    values: [[20.7], [47.8], [68.2]],
    callout: ['2.3× faster than Tantivy · 3.3× than SQLite', true],
  },
  {
    title: ['Committing a 32 MiB document', "(MiB, engine's share)"],
    values: [[18.2, 18.3], [249.8, 250.5], [141.3, 142.0]],
    callout: ['14× less than Tantivy · 7.8× than SQLite', true],
  },
  {
    title: ['Disk after maintenance', '(MB)'],
    values: [[132.7, 134.1], [128.4], [223.3]],
    callout: ['1.04× Tantivy, substring index included', false],
  },
];
const themes = {
  light: {
    text: '#191919',
    muted: '#666666',
    rule: '#d0d7de',
    win: '#10b981',
    winText: '#047857',
    series: ['#257de0', '#f47230', '#00b894'],
  },
  dark: {
    text: '#e6edf3',
    muted: '#9198a1',
    rule: '#30363d',
    win: '#34d399',
    winText: '#6ee7b7',
    series: ['#338ced', '#e76624', '#00a888'],
  },
};

const W = 960;
const H = 318;
const PANEL = W / panels.length;
const LABEL = 112;
const BAR_MAX = PANEL - LABEL - 82;
const BAR = 20;
const GAP = 14;
const TOP = 130;
const font = `font-family="-apple-system, 'Segoe UI', Helvetica, Arial, sans-serif"`;
const fmt = (v) => v.toFixed(1);
const label = (v) => (v.length === 1 ? fmt(v[0]) : `${fmt(v[0])}–${fmt(v[1])}`);
const mid = (v) => (v.length === 1 ? v[0] : (v[0] + v[1]) / 2);

/// A bar from the baseline with a 4px rounded data end.
function bar(x, y, w, h, fill) {
  const r = Math.min(4, w / 2);
  return `<path d="M${x} ${y}h${w - r}a${r} ${r} 0 0 1 ${r} ${r}v${h - 2 * r}a${r} ${r} 0 0 1 -${r} ${r}h-${w - r}z" fill="${fill}"/>`;
}

function svg(t) {
  const out = [];
  out.push(`<svg xmlns="http://www.w3.org/2000/svg" width="${W}" height="${H}" viewBox="0 0 ${W} ${H}" role="img" aria-labelledby="t d">`);
  out.push(`<title id="t">Siftwake 0.4.0-beta.2 against Tantivy 0.27.0 and SQLite FTS5, 50,000 documents</title>`);
  const desc = panels
    .map((p) => `${p.title.join(' ')}: ${engines.map((e, i) => `${e} ${label(p.values[i])}`).join(', ')}`)
    .join('. ');
  out.push(`<desc id="d">Lower is better. ${desc}.</desc>`);
  out.push(`<text x="0" y="22" ${font} font-size="17" font-weight="600" fill="${t.text}">50,000 Turkish Wikipedia documents · lower is better</text>`);
  out.push(`<text x="0" y="44" ${font} font-size="13" fill="${t.muted}">Siftwake 0.4.0-beta.2, one session, one harness, warm cache, Windows x64. Every result page checked against an independent model.</text>`);
  panels.forEach((p, n) => {
    const x0 = n * PANEL;
    const max = Math.max(...p.values.map(mid));
    p.title.forEach((line, k) => {
      out.push(`<text x="${x0}" y="${72 + k * 17}" ${font} font-size="13" font-weight="600" fill="${t.text}">${line}</text>`);
    });
    const [note, win] = p.callout;
    const cw = note.length * 6.3 + 20;
    out.push(`<rect x="${x0}" y="100" width="${cw}" height="24" rx="12" fill="${win ? t.win : t.rule}" fill-opacity="${win ? 0.16 : 0.5}"/>`);
    out.push(`<text x="${x0 + 10}" y="116.5" ${font} font-size="12" font-weight="600" fill="${win ? t.winText : t.muted}">${note}</text>`);
    const base = x0 + LABEL;
    out.push(`<line x1="${base}" y1="${TOP + 22 - 6}" x2="${base}" y2="${TOP + 22 + 3 * BAR + 2 * GAP + 6}" stroke="${t.rule}" stroke-width="1"/>`);
    p.values.forEach((v, i) => {
      const y = TOP + 22 + i * (BAR + GAP);
      const w = Math.max(2, (mid(v) / max) * BAR_MAX);
      const weight = i === 0 ? ' font-weight="600"' : '';
      out.push(`<text x="${base - 8}" y="${y + BAR / 2 + 4.5}" text-anchor="end" ${font} font-size="12.5"${weight} fill="${t.text}">${engines[i]}</text>`);
      out.push(bar(base, y, w, BAR, t.series[i]));
      out.push(`<text x="${base + w + 6}" y="${y + BAR / 2 + 4.5}" ${font} font-size="12.5"${weight} fill="${t.text}">${label(v)}</text>`);
    });
  });
  out.push(`<text x="0" y="${H - 8}" ${font} font-size="12" fill="${t.muted}">Ranges are min–max over two blocks per engine; bars sit at their midpoint. Source: docs/THREE-ENGINE-50K-20261225.md</text>`);
  out.push('</svg>');
  return out.join('\n') + '\n';
}

for (const [name, t] of Object.entries(themes)) {
  fs.writeFileSync(path.join(here, `benchmark-${name}-${version}.svg`), svg(t));
}
console.log('ok');
