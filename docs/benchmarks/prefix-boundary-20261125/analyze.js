const fs=require('fs');const L=fs.readFileSync(process.argv[2],'utf8').split('\n').filter(Boolean).map(JSON.parse);
const names=L.find(r=>r.mode=='setup').digests.map(d=>d.text);
const labs=[...new Set(L.map(r=>r.label))];
const med=a=>{a=a.slice().sort((x,y)=>x-y);return a[Math.floor(a.length/2)]};
const p95=a=>{a=a.slice().sort((x,y)=>x-y);return a[Math.min(a.length-1,Math.floor(a.length*0.95))]};
const per={};for(const r of L){if(r.mode!='round')continue;for(const c of r.calls){(per[r.label+'|'+c.case]??=[]).push(c.ms)}}
const digest={};for(const r of L){if(r.mode=='setup'){const k=r.label;const d=JSON.stringify(r.digests);if(digest[k]&&digest[k]!=d)console.log('UNSTABLE',k);digest[k]=d}}
console.log('label                p95sum   median-sum  peak MiB');
for(const l of labs){let s=0,m=0;names.forEach((_,i)=>{s+=p95(per[l+'|'+i]);m+=med(per[l+'|'+i])});
 const mem=L.filter(r=>r.mode=='done'&&r.label==l).map(r=>r.memory.sampled_phase_peak_private_bytes/1048576);
 console.log(l.padEnd(20),s.toFixed(1).padStart(8),m.toFixed(1).padStart(10),med(mem).toFixed(2).padStart(8))}
const pairs=process.argv.slice(3);
for(const pr of pairs){const [a,b]=pr.split(',');console.log('\n'+a+' vs '+b+' (median ms, largest changes); pages equal:',digest[a]===digest[b]);
 const rows=names.map((n,i)=>[n,med(per[a+'|'+i]),med(per[b+'|'+i])]).sort((x,y)=>Math.abs(y[2]-y[1])-Math.abs(x[2]-x[1]));
 for(const r of rows.slice(0,12))console.log(r[0].padEnd(22),r[1].toFixed(2).padStart(7),r[2].toFixed(2).padStart(7))}
