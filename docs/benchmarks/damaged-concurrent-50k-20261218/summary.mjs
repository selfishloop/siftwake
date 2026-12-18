// Summary of damaged-cache concurrent runs: node summary.mjs <out-dir>
import fs from "node:fs";
import path from "node:path";
const out = process.argv[2];
for (const run of fs.readdirSync(out).filter((d) => fs.statSync(path.join(out, d)).isDirectory()).sort()) {
  const file = path.join(out, run, "concurrent.jsonl");
  if (!fs.existsSync(file)) continue;
  for (const l of fs.readFileSync(file, "utf8").trim().split("\n")) {
    const j = JSON.parse(l);
    const d = j.damage ? `damage w/g/o ${j.damage.words}/${j.damage.grams}/${j.damage.order} skipped ${j.damage.skipped}` : "";
    if (j.reads) {
      const g = j.reads.groups || {};
      console.log(run.padEnd(20), j.phase.padEnd(8), "q/s", String(Math.round(j.reads.queries_per_s)).padStart(5),
        "p50/p95", Object.entries(g).map(([k, v]) => k.split("/")[0][0] + (k.includes("mtime") ? "m" : "i") + " " + v.p50_ms.toFixed(1) + "/" + v.p95_ms.toFixed(0)).join(" "),
        j.writes ? `| docs ${j.writes.documents} removed ${j.writes.removed} tick p95 ${j.writes.tick.p95_ms.toFixed(1)}` : "", d);
    } else if (j.phase === "maintain") console.log(run.padEnd(20), "maintain", j.maintain_ms.toFixed(0), "ms", j.ticks, "ticks");
    else if (j.phase === "reopen") console.log(run.padEnd(20), "reopen   first round", (j.first_round_ms / 1000).toFixed(1), "s, maintain", j.maintain_ms.toFixed(0), "ms", j.ticks, "ticks");
  }
}
