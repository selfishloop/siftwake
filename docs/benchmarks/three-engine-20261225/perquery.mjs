// node perquery.mjs <summary.txt> <a matrix.jsonl>: first-page median per query
// (both blocks pooled by analyze.mjs), arms as columns, fastest in bold.
import fs from 'node:fs';
const j = JSON.parse(fs.readFileSync(process.argv[2], 'utf8'));
const names = {};
for (const l of fs.readFileSync(process.argv[3], 'utf8').split('\n').filter(Boolean))
  for (const c of JSON.parse(l).calls || []) names[c.case] = c.text;
const arms = ['fdb-layer', 'tantivy', 'sqlite']; // fdb-layer: the default since 0.4.0
for (let i = 0; i < 41; i++) {
  const v = arms.map((a) => j[a].matrix.per_case_median_ms['first|' + i]);
  const best = Math.min(...v.map((x) => +x.toFixed(2)));
  console.log(`| ${names[i]} | ` + v.map((x) => (+x.toFixed(2) === best ? `**${x.toFixed(2)}**` : x.toFixed(2))).join(' | ') + ' |');
}
