// Private memory of an open 1-million-document database and search times,
// before (new = with the range filter work) and after (pg). load: before (new), after (mem, the same code but larger pages).
const fs = require("fs"), path = require("path");
const med = (a) => a.sort((x, y) => x - y)[a.length >> 1];
const f = (x) => (x < 10 ? x.toFixed(2) : x.toFixed(0));
const read = (m, v) => [1, 2, 3].map((r) => path.join(__dirname, `${m}-${v}-${r}.json`))
  .filter((p) => fs.existsSync(p) && fs.statSync(p).size).map((p) => JSON.parse(fs.readFileSync(p)));
const [a, b] = [read("ram", "new"), read("ram", "pg")];
console.log(`== private memory MB (runs ${a.length}/${b.length}), and peak RSS`);
a[0].steps.forEach((s, i) => {
  const of = (x, k) => med(x.map((r) => r.steps[i].memory[k]));
  console.log(`${s.after.padEnd(12)} ${f(of(a, "anon")).padStart(6)} -> ${f(of(b, "anon")).padStart(6)}   peak ${f(of(a, "peak"))} -> ${f(of(b, "peak"))}`);
});
const [c, d] = [read("search", "new"), read("search", "pg")];
console.log("== search ms, warm p50 and cold");
c[0].rows.forEach((row, i) => {
  const w = (x) => med(x.map((r) => r.rows[i].warm_ms.p50)), k = (x) => med(x.map((r) => r.rows[i].cold_ms));
  console.log(`${`${row.query} ${row.how}`.padEnd(24)} ${f(w(c)).padStart(6)} -> ${f(w(d)).padStart(6)}   cold ${f(k(c)).padStart(6)} -> ${f(k(d)).padStart(6)}`);
});
const [e, g] = [read("load", "new"), read("load", "mem")];
console.log("== load 300,000, raw"); for (const x of [...e, ...g]) console.log(JSON.stringify(x).slice(0, 420));
