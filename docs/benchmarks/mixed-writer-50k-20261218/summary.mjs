// node summary.mjs <dir>...: one row per run and phase.
import fs from "fs";
import path from "path";
const f = (x) => (x === undefined ? "-" : x.toFixed(2));
for (const dir of process.argv.slice(2)) {
  for (const run of fs.readdirSync(dir).filter((d) => d.startsWith("r")).sort()) {
    const file = path.join(dir, run, "concurrent.jsonl");
    for (const l of fs.readFileSync(file, "utf8").trim().split("\n").map(JSON.parse)) {
      if (l.phase === "maintain") {
        console.log(`${run.padEnd(18)} maintain ${l.maintain_ms.toFixed(0)} ms, ${l.ticks} ticks`);
        continue;
      }
      const g = l.reads.groups;
      const w = l.writes;
      console.log(
        `${run.padEnd(18)} ${l.phase.padEnd(8)} q/s ${l.reads.queries_per_s.toFixed(0).padStart(5)}` +
          ` substr/mtime p95 ${f(g["substring/mtime_desc"].p95_ms)} word p95 ${f(g["word/id"].p95_ms)}` +
          ` priv ${(l.memory.sampled_phase_peak_private_bytes / 1048576).toFixed(1)}` +
          (w
            ? ` | docs/s ${w.documents_per_s.toFixed(0)} commit p50/p95 ${f(w.commit.p50_ms)}/${f(w.commit.p95_ms)}` +
              (w.remove && w.remove.n ? ` remove p50/p95 ${f(w.remove.p50_ms)}/${f(w.remove.p95_ms)}` : "") +
              ` tick p95 ${f(w.tick.p95_ms)} removed ${w.removed ?? 0}`
            : "")
      );
    }
  }
}
