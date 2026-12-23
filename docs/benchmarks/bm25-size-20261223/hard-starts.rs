// Throwaway: ways to score a word start. Lists are encoded as they would be
// on disk (varint gaps; per 128: one bit "not exactly once", then a nibble).
use std::{collections::HashMap, io::Read, time::Instant};
fn fold(t: &str) -> String { t.chars().flat_map(|c| match c {'I'|'İ'|'ı'=>'i','Ç'|'ç'=>'c','Ğ'|'ğ'=>'g','Ö'|'ö'=>'o','Ş'|'ş'=>'s','Ü'|'ü'=>'u',_=>c}.to_lowercase()).collect() }
fn words(t: &str) -> impl Iterator<Item=&str> { t.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()) }
fn enc(l: u32) -> u8 { if l<8 {l as u8} else {let s=31-l.leading_zeros()-3; ((s+1)<<3) as u8 | ((l>>s)&7) as u8} }
fn dec(b: u8) -> u32 { let (e,m)=((b>>3) as u32,(b&7) as u32); if e==0 {m} else {(8|m)<<(e-1)} }
const TF:[f32;8]=[1.0,2.0,3.0,4.5,7.0,11.5,20.0,40.0];
fn code(c:u32)->u8{match c{0|1=>0,2=>1,3=>2,4|5=>3,6..=8=>4,9..=14=>5,15..=25=>6,_=>7}}
struct Block{last:u32,gap:u32,tf:u32,max:u8}
struct L{n:u32,max:u8,gaps:Vec<u8>,tf:Vec<u8>,blocks:Vec<Block>}
fn put(o:&mut Vec<u8>,mut v:u32){while v>=128{o.push(v as u8|128);v>>=7}o.push(v as u8)}
struct Ctx{len:Vec<u8>,s:Vec<[f32;16]>} // s[len][nibble]
impl Ctx{#[inline(always)] fn sc(&self,slot:u32,q:u8)->f32{self.s[self.len[slot as usize] as usize][q as usize]}}
impl L{ fn new(slots:&[u32],q:&[u8],c:&Ctx)->L{let mut l=L{n:slots.len() as u32,max:0,gaps:vec![],tf:vec![],blocks:vec![]};let mut prev=0;
  for (s,t) in slots.chunks(128).zip(q.chunks(128)){let (g,f)=(l.gaps.len() as u32,l.tf.len() as u32);let mut m=0f32;let mut bits=vec![0u8;s.len().div_ceil(8)];let mut nib=vec![];
   for (i,(&x,&t)) in s.iter().zip(t).enumerate(){put(&mut l.gaps,x-prev);prev=x;m=m.max(c.sc(x,t));if t!=0{bits[i/8]|=1<<(i%8);nib.push(t)}}
   l.tf.extend(bits);for p in nib.chunks(2){l.tf.push(p[0]|p.get(1).copied().unwrap_or(0)<<4)}
   let mb=(m*255.0).ceil().min(255.0) as u8;l.max=l.max.max(mb);l.blocks.push(Block{last:prev,gap:g,tf:f,max:mb})} if l.n<=128{l.blocks.clear()} l}
 #[inline(always)] fn block(&self,b:usize,f:&mut impl FnMut(u32,u8)){let (mut g,mut t,mut p)=if b==0{(0,0,0)}else{let x=&self.blocks[b];(x.gap as usize,x.tf as usize,self.blocks[b-1].last)};
  let n=(self.n as usize-b*128).min(128);let bits=t;t+=n.div_ceil(8);let mut k=0;
  for i in 0..n{let mut v=0u32;let mut sh=0;loop{let y=self.gaps[g];g+=1;v|=((y&127) as u32)<<sh;if y<128{break}sh+=7}p+=v;
   let q=if self.tf[bits+i/8]>>(i%8)&1==1{let y=self.tf[t+k/2]>>(k%2*4)&15;k+=1;y}else{0};f(p,q)}}
 fn nb(&self)->usize{(self.n as usize).div_ceil(128)}
 fn bmax(&self,b:usize)->f32{(if self.blocks.is_empty(){self.max}else{self.blocks[b].max}) as f32/255.0}
 fn mx(&self)->f32{self.max as f32/255.0}}
#[derive(Clone)] struct Top{v:Vec<(f32,u32)>,k:usize}
impl Top{fn new(k:usize)->Self{Top{v:vec![],k}} fn min(&self)->f32{if self.v.len()<self.k{-1.0}else{self.v[self.k-1].0}}
 // One document may come more than once: its best score counts.
 fn add(&mut self,s:f32,d:u32){let full=self.v.len()==self.k;if full{let m=self.v[self.k-1];if s<m.0||(s==m.0&&d<=m.1){return}}
  if let Some(i)=self.v.iter().position(|x|x.1==d){if self.v[i].0>=s{return}self.v.remove(i);}else if full{self.v.pop();}
  let at=self.v.partition_point(|x|x.0>s||(x.0==s&&x.1>d));self.v.insert(at,(s,d))}}
const C:f32=0.3;
fn main(){let n:usize=50000;let rep:usize=std::env::args().nth(1).map_or(1,|x|x.parse().unwrap());
 let mut f=std::io::BufReader::with_capacity(1<<20,std::fs::File::open("D:/frunner-corpus/trwiki-100k-cap200k/corpus.payload-bench").unwrap());let mut h=[0u8;20];f.read_exact(&mut h).unwrap();
 let mut d:HashMap<String,u32>=HashMap::new();let mut ps:Vec<(Vec<u32>,Vec<u8>)>=vec![];let mut len=vec![];let mut total=0u64;let mut local:HashMap<u32,(u32,bool)>=HashMap::new();
 for id in 0..n{let mut h=[0u8;16];f.read_exact(&mut h).unwrap();let z=u32::from_le_bytes(h[..4].try_into().unwrap()) as usize;let mut b=vec![0;z];f.read_exact(&mut b).unwrap();let j:serde_json::Value=serde_json::from_slice(&b).unwrap();let doc=&j["document"];
  local.clear();let mut l=0u32;for(p,title)in[("title",true),("text",false)]{let s=fold(doc[p].as_str().unwrap());for w in words(&s){l+=1;let k=match d.get(w){Some(&k)=>k,None=>{let k=ps.len() as u32;d.insert(w.into(),k);ps.push((vec![],vec![]));k}};let e=local.entry(k).or_insert((0,false));e.0+=1;e.1|=title}}
  len.push(enc(l));total+=l as u64;for(&k,&(c,t))in&local{let p=&mut ps[k as usize];p.0.push(id as u32);p.1.push(code(c)|if t{8}else{0})}}
 let avg=total as f32/n as f32;let mut c=Ctx{len:len.repeat(rep),s:vec![]};for b in 0..=255u8{let norm=1.2*(0.25+0.75*dec(b) as f32/avg);let mut r=[0f32;16];for q in 0..16{let v=TF[q&7]+if q>7{3.0}else{0.0};r[q]=v/(v+norm)}c.s.push(r)}
 let ls:Vec<L>=ps.iter().map(|(s,q)|{let mut a=vec![];for r in 0..rep{a.extend(s.iter().map(|x|x+(r*n) as u32))}L::new(&a,&q.repeat(rep),&c)}).collect();
 let mb=|x:usize|x as f64/1e6;println!("documents {} | gaps {:.1} MB, counts {:.2}, block table {:.2} (11 B each), one bound per word {:.2}",n*rep,mb(ls.iter().map(|l|l.gaps.len()).sum()),mb(ls.iter().map(|l|l.tf.len()).sum()),mb(ls.iter().map(|l|l.blocks.len()*11).sum()),mb(ls.len()));
 let mut sorted:Vec<(&String,u32)>=d.iter().map(|(a,&b)|(a,b)).collect();sorted.sort();

 let nd=n*rep;let range=|w:&str|{let lo=sorted.partition_point(|x|x.0.as_str()<w);let set:Vec<u32>=sorted[lo..].iter().take_while(|x|x.0.starts_with(w)).map(|x|x.1).collect();let e=lo<sorted.len()&&sorted[lo].0==w;(set,e)};
 let time=|f:&mut dyn FnMut()->(Top,u64,u64)|{let mut v=vec![];let mut r=(Top::new(1),0,0);for _ in 0..7{let a=Instant::now();r=f();v.push(a.elapsed().as_secs_f64()*1e6)}v.sort_by(f64::total_cmp);(v[3],r)};
 let block_max=|l:&L,w:f32,known:bool,top:&mut Top,rd:&mut u64|{for b in (0..l.nb()).rev(){let m=if known||!l.blocks.is_empty(){l.bmax(b)}else{1.0};if m*w<top.min(){continue}*rd+=128.min(l.n as u64-b as u64*128);l.block(b,&mut|s,q|top.add(c.sc(s,q)*w,s))}};
 // Hard starts: the word itself is missing or in fewer than 10 documents.
 let mut pre:HashMap<String,(u64,u64)>=HashMap::new();for(w,k)in &sorted{for m in 1..=6{let p:String=w.chars().take(m).collect();if p.chars().count()<m{break}let e=pre.entry(p.clone()).or_default();let x=ls[*k as usize].n as u64;e.0+=x;if &p==*w{e.1=x}}}
 let mut hard:Vec<_>=pre.into_iter().filter(|x|x.1.1<10*rep as u64).collect();hard.sort_by_key(|x|(std::cmp::Reverse(x.1.0),x.0.clone()));
 println!("hard starts, first 10: start | words | records | bounds for every word: us, records, words | bounds only above 128 documents: us, records, words");
 for (t,_) in hard.iter().take(8).chain(hard.iter().filter(|x|x.0.chars().count()==3).take(6)).chain(hard.iter().filter(|x|x.0.chars().count()==5).take(6)){let (set,e)=range(t);let df:u64=set.iter().map(|&x|ls[x as usize].n as u64).sum();
  let mut run=|known:bool|time(&mut||{let mut top=Top::new(10);let(mut rd,mut op)=(0,0);let parts=if e{block_max(&ls[set[0] as usize],1.0,known,&mut top,&mut rd);&set[1..]}else{&set[..]};
   let mut o:Vec<u32>=parts.to_vec();let key=|l:&L|if known||!l.blocks.is_empty(){l.max}else{255};o.sort_unstable_by_key(|&x|{let l=&ls[x as usize];std::cmp::Reverse((key(l),l.n))});
   for &x in &o{let l=&ls[x as usize];if key(l) as f32/255.0*C<top.min(){break}op+=1;block_max(l,C,known,&mut top,&mut rd)}(top,rd,op)});
  let(x,a)=run(true);let(y,b)=run(false);assert_eq!(a.0.v,b.0.v);println!("{t} | {} | {df} | {x:.0}, {}, {} | {y:.0}, {}, {}",set.len(),a.1,a.2,b.1,b.2)}
 println!("two words, every record read: query | records | documents | us");
 for q in ["geldiği buldu","chicago studio","ilçesine köyleri","türkiye cumhuriyeti","ve bir","olduğu için","büyük istanbul"]{let f=fold(q);let r:Vec<_>=words(&f).map(|w|range(w)).collect();let mut hits=0;let rec:u64=r.iter().flat_map(|x|&x.0).map(|&x|ls[x as usize].n as u64).sum();
  let(x,_)=time(&mut||{let mut acc:Vec<Vec<f32>>=vec![];for(set,e)in&r{let mut a=vec![0f32;nd];for(i,&x)in set.iter().enumerate(){let w=if i==0&&*e{1.0}else{C};let l=&ls[x as usize];for b in 0..l.nb(){l.block(b,&mut|s,q|{let v=c.sc(s,q)*w;let a=&mut a[s as usize];if v>*a{*a=v}})}}acc.push(a)}
   let mut top=Top::new(10);hits=0;for s in 0..nd{if acc.iter().all(|a|a[s]>0.0){hits+=1;top.add(acc.iter().map(|a|a[s]).sum(),s as u32)}}(top,0,0)});println!("{q} | {rec} | {hits} | {x:.0}")}
}
