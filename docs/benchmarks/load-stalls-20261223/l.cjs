const L=require("fs").readFileSync(process.argv[2],"utf8").split("\n").filter(x=>x.includes("long_commit")).map(JSON.parse);
console.log(L.length);const nested=new Set(["snapshot.mask","snapshot.prepare","mask.replace","mask.append","mask.full"]);
for(const l of L.sort((a,b)=>b.long_commit_ms-a.long_commit_ms).slice(0,30))console.log(l.at,l.segments,l.long_commit_ms,l.phases.map(p=>p.join(" ")).join(", "));
const t={};for(const l of L)for(const[n,v]of l.phases)t[n]=(t[n]||0)+v;console.log(t)
