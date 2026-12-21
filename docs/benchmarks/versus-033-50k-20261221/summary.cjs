// Medians per block and new/old per run folder.
const fs=require("fs"),d=process.argv[2];const rows={};
const blocks=[...new Set(fs.readdirSync(d).map(f=>f.match(/^(\d+-(?:old|new))-/)?.[1]).filter(Boolean))].sort((a,b)=>parseInt(a)-parseInt(b));
const med=a=>{a=[...a].sort((x,y)=>x-y);const n=a.length;return n%2?a[(n-1)/2]:(a[n/2-1]+a[n/2])/2};
const put=(b,k,v)=>{(rows[k]??={})[b]=v};
for(const b of blocks){const g=n=>JSON.parse(fs.readFileSync(`${d}/${b}-${n}.jsonl`,"utf8").trim().split("\n").pop());
 const s=g("seed"),v=g("versus");
 put(b,"seed write ms",s.write_ms);put(b,"seed commit p50 ms",med(s.commits_ms));put(b,"seed maintain ms",s.maintain_ms);put(b,"seed cpu ms",s.cpu_ms);
 put(b,"seed peak private MiB",s.memory.os_lifetime_peak_private_commit_bytes/2**20);put(b,"disk MB",s.bytes/1e6);
 put(b,"first open ms",g("open").open_ms);put(b,"reopen ms",g("reopen").open_ms);
 for(const k of ["open_calm","open_busy","commit_1","commit_batch","remove_1"])for(const q of ["p50_ms","p95_ms"])put(b,k+" "+q,v[k][q]);}
console.log(["",...blocks,"old","new","new/old"].join("\t"));
for(const k in rows){const o=med(blocks.filter(b=>b.endsWith("old")).map(b=>rows[k][b])),n=med(blocks.filter(b=>b.endsWith("new")).map(b=>rows[k][b]));
 console.log([k,...blocks.map(b=>rows[k][b].toFixed(2)),o.toFixed(2),n.toFixed(2),(n/o).toFixed(3)].join("\t"))}
