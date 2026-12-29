// node ana.cjs DIR [prefix]: medians per group of queries, three runs each, in microseconds.
const fs=require('fs');const [,,dir,pre='']=process.argv;
const g=fs.readFileSync(__dirname+'/mq.tsv','utf8').trim().split(/\r?\n/).map(l=>l.split('\t'));
const md=v=>{v=[...v].sort((a,b)=>a-b);const n=v.length;return (v[(n-1)>>1]+v[n>>1])/2};
const rd=(a)=>{const f=[1,2,3].map(r=>`${dir}/${pre}${a}-${r}.tsv`).filter(x=>fs.existsSync(x)&&fs.statSync(x).size);const v=f.map(x=>fs.readFileSync(x,'utf8').trim().split(/\r?\n/).map(l=>+l.split('\t')[1])).filter(x=>x.length===g.length);return v.length?g.map((_,i)=>md(v.map(x=>x[i]))):null};
const p=(v,q)=>[...v].sort((a,b)=>a-b)[Math.min(v.length-1,Math.floor(v.length*q))];
for(const h of ['docs','keys'])for(const [m,t] of [['word','both'],['prefix','both'],['prefix','pfx']]){
 const arms={sift:rd(`sift-${m}-${h}`),sift1:rd(`sift1-${m}-${h}`),tan:rd(`tan-${t}-${h}`),tan1:rd(`tan1-${t}-${h}`)};if(!arms.tan||!arms.sift)continue;
 console.log(`== ${h}, siftwake ${m}, tantivy ${t==='both'?'whole words':'word starts'}: median / mean / p95 us`);
 for(const c of ['all',...new Set(g.map(x=>x[0]))]){const i=g.map((x,k)=>c==='all'||x[0]===c?k:-1).filter(k=>k>=0);
  console.log(c.padEnd(24),Object.entries(arms).filter(x=>x[1]).map(([a,v])=>{const w=i.map(k=>v[k]);return `${a} ${md(w).toFixed(0).padStart(6)} /${(w.reduce((s,x)=>s+x)/w.length).toFixed(0).padStart(6)} /${p(w,.95).toFixed(0).padStart(6)}`}).join('  '),' ahead',i.filter(k=>arms.sift[k]<arms.tan[k]).length,'/',arms.sift1?i.filter(k=>arms.sift1[k]<(arms.tan1??arms.tan)[k]).length:'-','of',i.length)}
}
