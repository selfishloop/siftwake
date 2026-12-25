// Writes the README artwork next to this script:
//   hero.svg                         banner (one file, dark on both themes)
//   features-{light,dark}.svg        six feature cards
//   architecture-{light,dark}.svg    write and read path
// Numbers come from docs/THREE-ENGINE-50K-20261225.md (0.4.0-beta.2).
// Run: node assets/readme/make-readme-art.mjs
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
// In the file names: browsers keep showing a cached picture of the same name.
const version = '0.4.0-beta.2';
const font = `font-family="'Segoe UI', -apple-system, 'Helvetica Neue', Helvetica, Arial, sans-serif"`;
const mono = `font-family="ui-monospace, 'Cascadia Code', SFMono-Regular, Consolas, Menlo, monospace"`;
const esc = (s) => s.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');

// The brand mark (dark-surface variant), nested as its own <svg>.
const mark = fs
  .readFileSync(path.join(here, '../brand/siftwake-mark-dark.svg'), 'utf8')
  .replace(/<title[^>]*>.*?<\/title>/, '')
  .replace(/ role="img" aria-labelledby="title"/, '');
const placedMark = (x, y, size) =>
  mark.replace(/<svg ([^>]*?)width="332" height="332"/, `<svg $1x="${x}" y="${y}" width="${size}" height="${size}"`);

function hero() {
  const W = 1280;
  const H = 440;
  const o = [];
  o.push(`<svg xmlns="http://www.w3.org/2000/svg" width="${W}" height="${H}" viewBox="0 0 ${W} ${H}" role="img" aria-labelledby="ht hd">`);
  o.push(`<title id="ht">Siftwake — embedded document database with full-text search, written in Rust</title>`);
  o.push(`<desc id="hd">Search typed as you go: the query kitap finds kitaplarımızdan. First page 2.3 times faster than Tantivy, 14 times less memory committing a 32 MiB document, about 1 MiB idle.</desc>`);
  o.push(`<defs>
  <linearGradient id="bg" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#06122a"/><stop offset="0.55" stop-color="#0B244B"/><stop offset="1" stop-color="#0d3470"/></linearGradient>
  <radialGradient id="glow" cx="0.78" cy="0.35" r="0.55"><stop offset="0" stop-color="#0663EB" stop-opacity="0.55"/><stop offset="1" stop-color="#0663EB" stop-opacity="0"/></radialGradient>
  <radialGradient id="glow2" cx="0.08" cy="1" r="0.5"><stop offset="0" stop-color="#287BBB" stop-opacity="0.35"/><stop offset="1" stop-color="#287BBB" stop-opacity="0"/></radialGradient>
  <pattern id="dots" width="24" height="24" patternUnits="userSpaceOnUse"><circle cx="2" cy="2" r="1.2" fill="#A7DDFB" fill-opacity="0.09"/></pattern>
  <linearGradient id="card" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#112d5a"/><stop offset="1" stop-color="#0a1f42"/></linearGradient>
  <clipPath id="typed"><rect x="0" y="0" width="0" height="40"><animate attributeName="width" dur="7s" repeatCount="indefinite" keyTimes="0;0.08;0.26;0.92;1" values="0;0;56;56;0"/></rect></clipPath>
  <style>
    .fade{opacity:0;animation:show 7s infinite}
    .r1{animation-delay:0s}.r2{animation-delay:.25s}.r3{animation-delay:.5s}.r4{animation-delay:.75s}
    @keyframes show{0%,30%{opacity:0;transform:translateY(6px)}38%,90%{opacity:1;transform:none}96%,100%{opacity:0}}
    .caret{animation:blink 1s steps(1) infinite}
    @keyframes blink{50%{opacity:0}}
  </style>
</defs>`);
  o.push(`<rect width="${W}" height="${H}" rx="18" fill="url(#bg)"/>`);
  o.push(`<rect width="${W}" height="${H}" rx="18" fill="url(#dots)"/>`);
  o.push(`<rect width="${W}" height="${H}" rx="18" fill="url(#glow)"/>`);
  o.push(`<rect width="${W}" height="${H}" rx="18" fill="url(#glow2)"/>`);
  // Left: mark, name, tagline.
  o.push(placedMark(60, 58, 112));
  o.push(`<text x="190" y="128" ${font} font-size="70" font-weight="700" fill="#F7FAFF" letter-spacing="-1">siftwake</text>`);
  o.push(`<text x="194" y="160" ${font} font-size="17" font-weight="600" fill="#A7DDFB" letter-spacing="3">DOCUMENT STORAGE · CONTENT SEARCH</text>`);
  o.push(`<text x="64" y="222" ${font} font-size="25" font-weight="600" fill="#F7FAFF">An embedded document database with full-text</text>`);
  o.push(`<text x="64" y="254" ${font} font-size="25" font-weight="600" fill="#F7FAFF">search, written in Rust. No server, no engine to run.</text>`);
  // Stat pills.
  const pills = [
    ['2.3×', 'faster first page', 'than Tantivy', '#38bdf8'],
    ['14×', 'less memory on a', '32 MiB commit', '#34d399'],
    ['~1 MiB', 'idle after open', 'private commit', '#fbbf24'],
  ];
  pills.forEach(([big, a, b, c], i) => {
    const x = 64 + i * 218;
    o.push(`<rect x="${x}" y="290" width="202" height="96" rx="14" fill="#F7FAFF" fill-opacity="0.06" stroke="#A7DDFB" stroke-opacity="0.22"/>`);
    o.push(`<rect x="${x}" y="290" width="4" height="96" rx="2" fill="${c}"/>`);
    o.push(`<text x="${x + 20}" y="333" ${font} font-size="32" font-weight="700" fill="${c}">${big}</text>`);
    o.push(`<text x="${x + 20}" y="358" ${font} font-size="14" fill="#dbe7f7">${a}</text>`);
    o.push(`<text x="${x + 20}" y="376" ${font} font-size="14" fill="#9fb3cf">${b}</text>`);
  });
  // Right: code card with a typed query and its hits.
  const cx = 772;
  const cy = 56;
  const cw = 456;
  const ch = 330;
  o.push(`<rect x="${cx + 6}" y="${cy + 10}" width="${cw}" height="${ch}" rx="14" fill="#000" fill-opacity="0.28"/>`);
  o.push(`<rect x="${cx}" y="${cy}" width="${cw}" height="${ch}" rx="14" fill="url(#card)" stroke="#A7DDFB" stroke-opacity="0.25"/>`);
  ['#f87171', '#fbbf24', '#34d399'].forEach((c, i) => o.push(`<circle cx="${cx + 22 + i * 18}" cy="${cy + 22}" r="5.5" fill="${c}"/>`));
  o.push(`<text x="${cx + cw - 18}" y="${cy + 27}" text-anchor="end" ${mono} font-size="12.5" fill="#7f95b5">main.rs</text>`);
  o.push(`<line x1="${cx}" y1="${cy + 42}" x2="${cx + cw}" y2="${cy + 42}" stroke="#A7DDFB" stroke-opacity="0.15"/>`);
  const line = (y, parts) => {
    let x = cx + 22;
    const out = [`<text x="${x}" y="${y}" ${mono} font-size="15" xml:space="preserve">`];
    for (const [t, c] of parts) out.push(`<tspan fill="${c}">${esc(t)}</tspan>`);
    out.push('</text>');
    return out.join('');
  };
  o.push(line(cy + 74, [['let ', '#c084fc'], ['mut ', '#c084fc'], ['q ', '#e2e8f0'], ['= ', '#94a3b8'], ['Query', '#38bdf8'], ['::', '#94a3b8'], ['new', '#fbbf24'], ['(', '#94a3b8'], ['"shared"', '#86efac'], [');', '#94a3b8']]));
  // q.text = "kitap" with the value typed in.
  o.push(line(cy + 100, [['q.text ', '#e2e8f0'], ['= ', '#94a3b8'], ['"', '#86efac']]));
  const tx = cx + 22 + 10 * 9.05;
  o.push(`<g transform="translate(${tx} ${cy + 84})"><g clip-path="url(#typed)"><text x="0" y="16" ${mono} font-size="15" fill="#86efac">kitap"</text></g></g>`);
  o.push(`<rect class="caret" x="${tx + 57}" y="${cy + 86}" width="2" height="18" fill="#F7FAFF"/>`);
  o.push(line(cy + 126, [['for ', '#c084fc'], ['hit ', '#e2e8f0'], ['in ', '#c084fc'], ['db', '#e2e8f0'], ['.', '#94a3b8'], ['search', '#fbbf24'], ['(&amp;q)?', '#94a3b8'], ['.hits ', '#e2e8f0'], ['{ … }', '#94a3b8']].map(([t, c]) => [t.replace('&amp;', '&'), c])));
  o.push(`<line x1="${cx + 22}" y1="${cy + 146}" x2="${cx + cw - 22}" y2="${cy + 146}" stroke="#A7DDFB" stroke-opacity="0.12" stroke-dasharray="3 5"/>`);
  const hits = [
    ['kickoff', ['Ankara’nın ', 'kitap', 'larımızdan seçtiği…']],
    ['okuma', ['', 'Kitap', 'lık düzeni ve yeni ', 'kitap', 'lar']],
    ['arsiv', ['Eski ', 'kitap', 'çılar sokağı']],
  ];
  hits.forEach(([key, parts], i) => {
    const y = cy + 176 + i * 34;
    const g = [`<g class="fade r${i + 1}">`];
    g.push(`<text x="${cx + 22}" y="${y}" ${mono} font-size="14" fill="#34d399">→</text>`);
    g.push(`<text x="${cx + 44}" y="${y}" ${mono} font-size="14" fill="#7dd3fc">${key}</text>`);
    const spans = parts.map((p, k) =>
      k % 2 ? `<tspan fill="#fbbf24" font-weight="700" text-decoration="underline">${esc(p)}</tspan>` : `<tspan>${esc(p)}</tspan>`,
    );
    g.push(`<text x="${cx + 124}" y="${y}" ${font} font-size="14.5" fill="#c9d6ea" xml:space="preserve">${spans.join('')}</text>`);
    g.push('</g>');
    o.push(g.join(''));
  });
  o.push(`<g class="fade r4"><rect x="${cx + 22}" y="${cy + 274}" width="${cw - 44}" height="32" rx="8" fill="#34d399" fill-opacity="0.12" stroke="#34d399" stroke-opacity="0.35"/>`);
  o.push(`<text x="${cx + 38}" y="${cy + 295}" ${font} font-size="14" fill="#a7f3d0"><tspan font-weight="700">50+ hits</tspan> · first page returns as soon as it is full</text></g>`);
  o.push('</svg>');
  return o.join('\n') + '\n';
}

const themes = {
  light: { bg: '#ffffff', card: '#f6f8fb', stroke: '#d8e0ea', text: '#0B244B', body: '#4a5a72', muted: '#6b7a90', arrow: '#8aa0bd', soft: 0.12 },
  dark: { bg: '#0d1117', card: '#141c28', stroke: '#2a3748', text: '#F7FAFF', body: '#aab8cc', muted: '#8a99ad', arrow: '#5d7392', soft: 0.2 },
};

// Simple line icons on a 24-unit grid.
const icons = {
  search: '<circle cx="10.5" cy="10.5" r="6.5"/><path d="M15.5 15.5 21 21"/>',
  letters: '<path d="M4 19 9 5l5 14M5.8 14h6.4"/><path d="M17 9v10M17 6v.01"/>',
  bolt: '<path d="M13 2 4 14h7l-1 8 9-12h-7z"/>',
  shield: '<path d="M12 3 4 6v6c0 5 3.5 8 8 9 4.5-1 8-4 8-9V6z"/><path d="m8.5 12 2.5 2.5 4.5-5"/>',
  layers: '<path d="m12 3 9 5-9 5-9-5z"/><path d="m3 13 9 5 9-5"/>',
  chip: '<rect x="6" y="6" width="12" height="12" rx="2"/><path d="M9 2v4M15 2v4M9 18v4M15 18v4M2 9h4M2 15h4M18 9h4M18 15h4"/>',
};

function features(t) {
  const cards = [
    ['search', '#257de0', 'Search as you type', ['Word start by default: kitap finds', 'kitaplarımızdan. Word and substring too.']],
    ['letters', '#00b894', 'Turkish-aware', ['Unicode lowercase plus İ/ı → i,', 'ş → s, ğ → g on text and queries.']],
    ['bolt', '#f2a600', 'Fast first pages', ['Returns as soon as the page is full,', 'with a proved “50+” lower bound.']],
    ['shield', '#6a4ce2', 'Atomic, crash-safe', ['One synced WAL frame per commit,', 'checksummed sources, WAL replay.']],
    ['layers', '#ee7fac', 'Snapshot readers', ['Readers keep a committed view while', 'commits and maintenance continue.']],
    ['chip', '#f47230', 'Small memory', ['~1 MiB idle, ~30 MiB peak while', 'ingesting 50,000 documents.']],
  ];
  const W = 960;
  const cw = 304;
  const chh = 132;
  const gap = 24;
  const H = 2 * chh + gap;
  const o = [`<svg xmlns="http://www.w3.org/2000/svg" width="${W}" height="${H}" viewBox="0 0 ${W} ${H}" role="img" aria-labelledby="ft">`];
  o.push(`<title id="ft">${cards.map((c) => `${c[2]}: ${c[3].join(' ')}`).join(' ')}</title>`);
  cards.forEach(([icon, color, title, lines], i) => {
    const x = (i % 3) * (cw + 24);
    const y = Math.floor(i / 3) * (chh + gap);
    o.push(`<rect x="${x + 0.5}" y="${y + 0.5}" width="${cw - 1}" height="${chh - 1}" rx="14" fill="${t.card}" stroke="${t.stroke}"/>`);
    o.push(`<rect x="${x + 0.5}" y="${y + 0.5}" width="${cw - 1}" height="4" rx="2" fill="${color}"/>`);
    o.push(`<rect x="${x + 20}" y="${y + 24}" width="44" height="44" rx="12" fill="${color}" fill-opacity="${t.soft}"/>`);
    o.push(`<g transform="translate(${x + 30} ${y + 34})" fill="none" stroke="${color}" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">${icons[icon]}</g>`);
    o.push(`<text x="${x + 78}" y="${y + 52}" ${font} font-size="18" font-weight="700" fill="${t.text}">${title}</text>`);
    lines.forEach((l, k) => o.push(`<text x="${x + 20}" y="${y + 94 + k * 20}" ${font} font-size="14" fill="${t.body}">${esc(l)}</text>`));
  });
  o.push('</svg>');
  return o.join('\n') + '\n';
}

function architecture(t) {
  const W = 960;
  const H = 330;
  const o = [`<svg xmlns="http://www.w3.org/2000/svg" width="${W}" height="${H}" viewBox="0 0 ${W} ${H}" role="img" aria-labelledby="at">`];
  o.push(`<title id="at">Write path: the application commits, the commit is one synced WAL frame, then an immutable run with LZ4 documents, a word dictionary and field postings; background maintenance merges runs, builds gram and order caches and reclaims old revisions. Read path: search and snapshot readers read the published runs.</title>`);
  o.push(`<defs><marker id="ah" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="7" markerHeight="7" orient="auto-start-reverse"><path d="M0 0 10 5 0 10z" fill="${t.arrow}"/></marker></defs>`);
  const box = (x, y, w, h, color, title, lines) => {
    o.push(`<rect x="${x + 0.5}" y="${y + 0.5}" width="${w}" height="${h}" rx="12" fill="${t.card}" stroke="${t.stroke}"/>`);
    o.push(`<rect x="${x + 0.5}" y="${y + 0.5}" width="5" height="${h}" rx="2.5" fill="${color}"/>`);
    o.push(`<text x="${x + 20}" y="${y + 30}" ${font} font-size="16" font-weight="700" fill="${t.text}">${title}</text>`);
    lines.forEach((l, k) => o.push(`<text x="${x + 20}" y="${y + 54 + k * 20}" ${font} font-size="13.5" fill="${t.body}">${esc(l)}</text>`));
  };
  const arrow = (x1, y1, x2, y2, label, dy = -8) => {
    o.push(`<path d="M${x1} ${y1} L${x2} ${y2}" stroke="${t.arrow}" stroke-width="2" fill="none" marker-end="url(#ah)"/>`);
    if (label) o.push(`<text x="${(x1 + x2) / 2}" y="${(y1 + y2) / 2 + dy}" text-anchor="middle" ${mono} font-size="12.5" fill="${t.muted}">${label}</text>`);
  };
  o.push(`<text x="0" y="18" ${font} font-size="13" font-weight="700" letter-spacing="2" fill="${t.muted}">WRITE PATH</text>`);
  box(0, 36, 170, 92, '#257de0', 'Your app', ['documents, text,', 'JSON fields, links']);
  arrow(172, 82, 228, 82, 'commit');
  box(232, 36, 200, 92, '#6a4ce2', 'WAL', ['one synced frame,', 'up to 10,000 changes']);
  arrow(434, 82, 490, 82, '');
  box(494, 36, 212, 112, '#00b894', 'Immutable run', ['documents (LZ4 each)', 'word dictionary', 'field postings']);
  arrow(708, 82, 760, 82, '');
  box(764, 36, 196, 132, '#f47230', 'Maintenance', ['merges small runs', 'gram index (substring)', 'order caches', 'reclaims old revisions']);
  o.push(`<text x="0" y="214" ${font} font-size="13" font-weight="700" letter-spacing="2" fill="${t.muted}">READ PATH</text>`);
  box(0, 232, 170, 92, '#257de0', 'Your app', ['search(), get(),', 'snapshot readers']);
  o.push(`<path d="M172 278 H540 V154" stroke="${t.arrow}" stroke-width="2" fill="none" marker-end="url(#ah)"/>`);
  o.push(`<text x="356" y="270" text-anchor="middle" ${mono} font-size="12.5" fill="${t.muted}">consistent snapshot</text>`);
  o.push(`<path d="M660 232 V154" stroke="${t.arrow}" stroke-width="2" fill="none" stroke-dasharray="4 5" marker-end="url(#ah)"/>`);
  box(600, 232, 360, 92, '#ee7fac', 'Open and verify', ['seal check per run, WAL replay; blocks and', 'documents verified as they are read']);
  o.push('</svg>');
  return o.join('\n') + '\n';
}

fs.writeFileSync(path.join(here, `hero-${version}.svg`), hero());
for (const [name, t] of Object.entries(themes)) {
  fs.writeFileSync(path.join(here, `features-${name}-${version}.svg`), features(t));
  fs.writeFileSync(path.join(here, `architecture-${name}-${version}.svg`), architecture(t));
}
console.log('ok');
