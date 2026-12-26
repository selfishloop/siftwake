// node where.cjs FILE: what is still allocated at the end, by the first two
// places of the engine's own source in each stack.
const fs=require('fs');const L=fs.readFileSync(process.argv[2],'utf8').split('\n');const U={B:1/1048576,K:1/1024,M:1};
let i=L.indexOf('MEMORY LEAKS'),cur=null,sum={},tot=0;
const flush=()=>{if(cur){const k=cur.at.slice(0,2).join(' < ')||cur.first||'?';(sum[k]??=[0,0]);sum[k][0]+=cur.mb;sum[k][1]+=cur.n;tot+=cur.mb}cur=null};
for(;i<L.length;i++){if(/^MOST TEMP|^total runtime/.test(L[i]))break;
 const m=L[i].match(/^(\s*)([\d.]+)([BKM]) leaked over (\d+) calls from(:?)/);
 if(m){flush();if(m[5]===':')cur={mb:m[2]*U[m[3]],n:+m[4],at:[],first:''};continue}
 if(cur){const a=L[i].match(/^\s+at (?:\/home\/bench\/ram1m\/src\/)?(src\/(?:engine|segment|manifest|sql|lib|store|format|paged|[a-z_]+)[\w\/.]*:\d+)/);if(a){if(!cur.at.includes(a[1]))cur.at.push(a[1])}else if(!cur.first&&/^\s+at /.test(L[i])&&!/rustc|library/.test(L[i]))cur.first=L[i].trim()}}
flush();for(const [k,v] of Object.entries(sum).sort((a,b)=>b[1][0]-a[1][0]).slice(0,28))console.log(v[0].toFixed(2).padStart(6),'MB',String(v[1]).padStart(7),k);console.log('listed',tot.toFixed(2));
