for(const f of process.argv.slice(2)){const L=require("fs").readFileSync(f,"utf8").split("\n").filter(x=>x.startsWith('{"commit_ms"')).map(JSON.parse);
const s=(g)=>L.map(g).sort((a,b)=>a-b),q=(a,p)=>a[Math.min(a.length-1,Math.floor(a.length*p))];
const m=s(x=>x.commit_ms.max),p=s(x=>x.commit_ms.p50),r=s(x=>x.search_ms.p99),a=s(x=>x.memory.anon||0);
console.log(f.split("/").pop(),L.length,"slices; longest",m.slice(-6).reverse().map(Math.round).join(" "),"median max",Math.round(q(m,.5)),"slices>100",m.filter(x=>x>100).length,">150",m.filter(x=>x>150).length,"p50",q(p,.5).toFixed(1),"search p99",q(r,.5).toFixed(1),"ops",L.at(-1).operations,"mem",q(a,.5))}
