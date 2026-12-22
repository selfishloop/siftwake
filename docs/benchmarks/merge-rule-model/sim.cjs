// Model of the merge rule (src/engine.rs select_merge, small and large lane).
// Time and MB are simulated; the constants are fitted to the 1M load on the VM.
const LIMIT=20,SPEED=+process.env.SPEED||18; // MB of .fdb per second
const base={keys:100000,mb:64,inputs:8,min:4,fill:null,small:{keys:20000,mb:4}};
function select(R,auto,p,size){
  const free=r=>!r.busy;
  const fits=(a,b)=>b&&free(b)&&a.k+b.k<=size.keys&&a.b+b.b<=size.mb;
  const mergeable=R.filter((s,n)=>s.k<=size.keys/2&&s.b<=size.mb/2&&free(s)&&(fits(s,R[n-1])||fits(s,R[n+1]))).length;
  const backlog=mergeable>=LIMIT;let best=null;
  for(let i=0;i<R.length-1;i++){let k=0,b=0,mn=1e12,mx=0;
    for(let j=i;j<R.length&&j<i+p.inputs;j++){const s=R[j];if(!free(s))break;k+=s.k;b+=s.b;mn=Math.min(mn,s.k);mx=Math.max(mx,s.k);
      if(k>size.keys||b>size.mb)break;const n=j-i+1;
      let ok=auto?(backlog||(n>=p.min&&mx<=k-mx)):(n<=Math.max(4,p.drain||0)&&(backlog||mx<=mn*4));
      // An output too large to be merged again, yet far from full, is a dead end.
      if(auto&&p.fill&&!backlog&&size.mb===p.mb){const f=Math.max(b/size.mb,k/size.keys);if(f>p.reuse&&f<p.fill)ok=false}
      if(n<2||!ok)continue;
      if(!best||k*(best[1]-best[0]-1)<best[2]*(n-1))best=[i,j+1,k]}}
  return best}
function run(p,{docs,batch,mbPerDoc=0.00069,commit=0.045,speed=SPEED,seed=1}){
  p={...base,...p};let x=seed;const rnd=()=>(x=(x*16807)%2147483647)/2147483647;
  let R=[],t=0,merged=0,most=0,waits=0,waited=0,area=0;const jobs={L:null,S:null};
  const start=(lane,sel)=>{const inp=R.slice(sel[0],sel[1]);inp.forEach(r=>r.busy=1);const b=inp.reduce((a,r)=>a+r.b,0);jobs[lane]={inp,end:t+0.02+b/speed*(0.85+0.3*rnd())}};
  const finish=l=>{const j=jobs[l];jobs[l]=null;const i=R.indexOf(j.inp[0]);const o={k:0,b:0};for(const r of j.inp){o.k+=r.k;o.b+=r.b}merged+=o.b;R.splice(i,j.inp.length,o)};
  const poll=()=>{for(const l of 'LS')if(jobs[l]&&jobs[l].end<=t)finish(l)};
  const small={keys:p.small.keys,mb:p.small.mb},large={keys:p.keys,mb:p.mb};
  const sched=()=>{if(!jobs.S&&jobs.L){const s=select(R,true,p,small);if(s)start('S',s)}if(!jobs.L){const s=select(R,true,p,large);if(s)start('L',s)}};
  const many=()=>{if(R.length<LIMIT)return false;const f=(a,b)=>b&&a.k+b.k<=large.keys&&a.b+b.b<=large.mb;return R.filter((s,n)=>s.k<=large.keys/2&&s.b<=large.mb/2&&(f(s,R[n-1])||f(s,R[n+1]))).length>=LIMIT};
  for(let d=0;d<docs;d+=batch){poll();while(many()&&(jobs.L||jobs.S)){const l=jobs.S?'S':'L';const w=Math.max(0,jobs[l].end-t);waits++;waited=Math.max(waited,w);t+=w;finish(l);sched()}
    R.push({k:batch,b:batch*mbPerDoc});t+=commit*(0.8+0.4*rnd());poll();sched();most=Math.max(most,R.length);area+=R.length}
  for(;;){for(const l of 'SL')if(jobs[l]){t=Math.max(t,jobs[l].end);finish(l)}const s=select(R,false,p,large);if(!s)break;start('L',s)}
  return{runs:R.length,avg:area/(docs/batch),most,merged,amp:merged/(docs*mbPerDoc),waited}}
module.exports={run};
if(require.main===module){const P={'now':{},'0.3.4-like (one lane)':{small:{keys:0,mb:0}},
 'fill .75 reuse .30':{fill:.75,reuse:.30},'fill .75 reuse .25':{fill:.75,reuse:.25},'fill .8 reuse .30':{fill:.8,reuse:.30},
 'min 6':{min:6},'min 8, 12 in':{min:8,inputs:12},'min 6, fill .75/.25, 12 in':{min:6,inputs:12,fill:.75,reuse:.25},'min 8, fill .75/.2, 16 in':{min:8,inputs:16,fill:.75,reuse:.2},
 '256 MB':{mb:256,keys:400000}};
 const W=[['1M x1000',{docs:1e6,batch:1000,commit:.07}],['100k x1000',{docs:1e5,batch:1000,commit:.07}],['50k x100',{docs:5e4,batch:100,commit:.018}],['20k x10',{docs:2e4,batch:10,commit:.0105}]];
 for(const[n,w]of W){console.log('\n'+n+'  '.padEnd(12)+'runs  avg/most while loading  merged x data  longest wait s');for(const k in P){const a=[1,2,3,4,5,6].map(s=>run(P[k],{...w,seed:s*7919}));const m=f=>a.reduce((s,r)=>s+f(r),0)/a.length;console.log(k.padEnd(28),m(r=>r.runs).toFixed(1).padStart(5),m(r=>r.avg).toFixed(1).padStart(6),Math.max(...a.map(r=>r.most)).toString().padStart(4),m(r=>r.amp).toFixed(2).padStart(7),Math.max(...a.map(r=>r.waited)).toFixed(2).padStart(7))}}}
