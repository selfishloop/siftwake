const fs=require('fs'),d=process.argv[2];const L=(v,r)=>JSON.parse(fs.readFileSync(`${d}/s_${v}${r}.json`));
const m=a=>a.sort((x,y)=>x-y)[1],q={};for(const v of 'AF')for(const r of [1,2,3]){const j=L(v,r);console.log(v,r,JSON.stringify(j.memory));for(const x of j.rows){const k=x.query+'/'+x.how;((q[k]??={})[v]??=[]).push([x.warm_ms.p50,x.cold_ms,x.right])}}
let g=[];for(const k in q){const a=q[k].A,f=q[k].F,A=m(a.map(x=>x[0])),F=m(f.map(x=>x[0]));g.push(Math.log(F/A));console.log(k.padEnd(28),A.toFixed(3),F.toFixed(3),((F/A-1)*100).toFixed(0)+'%','cold',m(a.map(x=>x[1])).toFixed(1),m(f.map(x=>x[1])).toFixed(1),[...a,...f].every(x=>x[2])?'':'WRONG')}
console.log('geomean',Math.exp(g.reduce((x,y)=>x+y)/g.length).toFixed(3));
