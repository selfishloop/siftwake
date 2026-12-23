// Median (min-max) per load, old = a1ad18e, new = working tree.
const fs=require("fs"),d=__dirname+"/ab/",g={};
for(const f of fs.readdirSync(d).sort()){const m=f.match(/^(old|new|small)-(\d+)-(\d+)-/);if(!m)continue;const j=JSON.parse(fs.readFileSync(d+f));
(g[`${m[2]} docs, commit ${m[3]}`]??={})[m[1]]??=[];g[`${m[2]} docs, commit ${m[3]}`][m[1]].push({written_mb:j.written_mb,load_s:j.load_s,commit_p50:j.commit_ms.p50,commit_p99:j.commit_ms.p99,commit_max:j.commit_ms.max,peak_rss_mb:j.memory_maintained.peak,disk_mb:j.disk_mb,cpu_ms_doc:j.cpu_ms_per_document,wrong:j.wrong_counts.length})}
for(const k in g){console.log(k);for(const v of ["old","new","small"]){const r=g[k][v];if(!r)continue;console.log(` ${v} n=${r.length} `+Object.keys(r[0]).map(m=>{const a=r.map(x=>x[m]).sort((x,y)=>x-y),h=a.length>>1,med=a.length%2?a[h]:(a[h-1]+a[h])/2;return `${m} ${+med.toFixed(3)} (${+a[0].toFixed(3)}-${+a.at(-1).toFixed(3)})`}).join(", "))}}
