// Compatibility with the previous release (14a8b5a) through both CLIs:
// node compat.mjs <old siftwake.exe> <new siftwake.exe> <scratch dir>
// Temporary databases live under the scratch dir and are removed.
import { execFileSync } from "node:child_process";
import { mkdirSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const [oldExe, newExe, scratch] = process.argv.slice(2);
const doc = (id, text) => ({ op: "put", guard: { kind: "any" }, document: { key: { scope: "shared", collection: "c", id }, title: "", text, fields: {}, links: [] } });
const run = (exe, dir, request) => {
  const file = join(scratch, "request.json");
  writeFileSync(file, JSON.stringify(request));
  try {
    return { ok: true, out: execFileSync(exe, [dir, file], { encoding: "utf8", maxBuffer: 1 << 28 }).slice(0, 300) };
  } catch (e) {
    return { ok: false, out: String(e.stderr || e.stdout || e.message).slice(0, 300) };
  }
};
const big = "kelime ".repeat(Math.ceil((3 * 1024 * 1024) / 7));
const results = [];
const check = (name, got, wantOk) => {
  results.push({ name, ok: got.ok, expected_ok: wantOk, pass: got.ok === wantOk, out: got.out.trim() });
};
for (const n of ["a", "b", "c"]) rmSync(join(scratch, n), { recursive: true, force: true });
mkdirSync(scratch, { recursive: true });

// A: new release writes a 3 MiB document; the old one refuses to open.
const a = join(scratch, "a");
check("new writes 3 MiB", run(newExe, a, { op: "commit", mutations: [doc("big", big)] }), true);
check("old opens it (must refuse)", run(oldExe, a, { op: "stats" }), false);
check("new still reads it", run(newExe, a, { op: "get", key: { scope: "shared", collection: "c", id: "big" } }), true);

// B: new release with small documents only; the old one reads it.
const b = join(scratch, "b");
check("new writes small", run(newExe, b, { op: "commit", mutations: [doc("s", "kucuk belge")] }), true);
check("old reads small", run(oldExe, b, { op: "search", query: { scope: "shared", text: "kucuk" } }), true);

// C: old release creates; new adds a large document; old then refuses.
const c = join(scratch, "c");
check("old writes small", run(oldExe, c, { op: "commit", mutations: [doc("s", "eski belge")] }), true);
check("new reads old", run(newExe, c, { op: "search", query: { scope: "shared", text: "eski" } }), true);
check("new adds 3 MiB", run(newExe, c, { op: "commit", mutations: [doc("big", big)] }), true);
check("old opens it (must refuse)", run(oldExe, c, { op: "stats" }), false);

for (const n of ["a", "b", "c"]) rmSync(join(scratch, n), { recursive: true, force: true });
for (const r of results) console.log(JSON.stringify(r));
console.log(`all pass: ${results.every(r => r.pass)}`);
