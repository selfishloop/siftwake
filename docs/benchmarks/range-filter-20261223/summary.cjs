// Medians of three runs, old and new, of the `range` and `search` modes.
const fs = require("fs"), path = require("path");
const med = (a) => a.sort((x, y) => x - y)[a.length >> 1];
const f = (x) => (x < 10 ? x.toFixed(2) : x.toFixed(0));
for (const n of [100000, 1000000]) for (const mode of ["range", "search"]) {
  const read = (v) => [1, 2, 3].map((r) => path.join(__dirname, `${mode}-${v}-${n}-${r}.json`))
    .filter((p) => fs.existsSync(p) && fs.statSync(p).size).map((p) => JSON.parse(fs.readFileSync(p)));
  const a = read("old"), b = read("new");
  if (!a.length || !b.length) continue;
  console.log(`== ${mode} ${n} documents: ms p50 old -> new (runs ${a.length}/${b.length}); peak ${a[0].memory.peak} -> ${b[0].memory.peak} MB`);
  a[0].rows.forEach((row, i) => {
    const key = mode === "range" ? `${row.term || "(no word)"} ${row.per_mille / 10}% ${row.how}` : `${row.query} ${row.how}`;
    const of = (s) => med(s.map((x) => (x.rows[i].ms || x.rows[i].warm_ms).p50));
    const same = [...a, ...b].every((x) => x.rows[i].found === row.found && x.rows[i].right !== false);
    console.log(`${key.padEnd(34)} ${f(of(a)).padStart(7)} -> ${f(of(b)).padStart(7)}${same ? "" : "  DIFFERENT"}`);
  });
}
