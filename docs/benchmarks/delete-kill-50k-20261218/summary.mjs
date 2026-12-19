// node summary.mjs <dir>...: what each kill hit and what the reopen found.
import fs from "fs";
for (const dir of process.argv.slice(2)) {
  const rows = fs.readFileSync(`${dir}/delete-kill.jsonl`, "utf8").trim().split("\n").map(JSON.parse);
  const hit = {};
  for (const r of rows) hit[r.in_flight] = (hit[r.in_flight] ?? 0) + 1;
  const range = (v) => {
    v.sort((a, b) => a - b);
    return `${v[0].toFixed(0)} / ${v[v.length >> 1].toFixed(0)} / ${v.at(-1).toFixed(0)}`;
  };
  console.log(dir, `${rows.length} kills, ${rows.reduce((n, r) => n + r.acknowledged, 0)} calls acknowledged`, hit);
  console.log("  min / median / max: documents", range(rows.map((r) => r.documents)),
    "| open ms", range(rows.map((r) => r.open_ms)),
    "| 6 x 41 searches ms", range(rows.map((r) => r.searches_ms)),
    "| maintain ms", range(rows.filter((r) => r.idle).map((r) => r.idle.maintain_ms)),
    "| searches after ms", range(rows.filter((r) => r.idle).map((r) => r.idle.searches_ms)));
}
