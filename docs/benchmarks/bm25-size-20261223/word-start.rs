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
 let qs=["ve","bir","ol","ka","b","a","s","ver","olduğu","büyük","arasında","sanat","ikinci","toplam","fatur","kita","istan","tarih","protest","ormanların","külliyatı","if","id","zx","19","2"];
 println!("start | words | records | A sum of all: us | B exact first: us, records, same top 10 as A of 10 | C best word, bounds: us, records, words opened | D as C, no bounds: us");
 let nd=n*rep;
 for k in [10usize,50]{println!("-- first {k}");for t in qs{let w=fold(t);let lo=sorted.partition_point(|x|x.0.as_str()<w.as_str());let set:Vec<u32>=sorted[lo..].iter().take_while(|x|x.0.starts_with(&w)).map(|x|x.1).collect();if set.is_empty(){continue}
  let exact=(sorted[lo].0==&w).then_some(set[0]);let parts=&set[exact.is_some() as usize..];let df:u64=set.iter().map(|&x|ls[x as usize].n as u64).sum();
  let time=|f:&mut dyn FnMut()->(Top,u64,u64)|{let mut v=vec![];let mut r=(Top::new(1),0,0);for _ in 0..7{let a=Instant::now();r=f();v.push(a.elapsed().as_secs_f64()*1e6)}v.sort_by(f64::total_cmp);(v[3],r)};
  let block_max=|l:&L,w:f32,top:&mut Top,rd:&mut u64|{for b in (0..l.nb()).rev(){if l.bmax(b)*w<top.min(){continue}*rd+=128.min(l.n as u64-b as u64*128);l.block(b,&mut|s,q|top.add(c.sc(s,q)*w,s))}};
  // Exact word, or C times the score of the summed counts of the parts.
  let sum=|top:&mut Top,rd:&mut u64|{let mut acc=vec![0u16;nd];for &x in parts{let l=&ls[x as usize];*rd+=l.n as u64;for b in 0..l.nb(){l.block(b,&mut|s,q|{let a=&mut acc[s as usize];*a=(*a&0x7fff).saturating_add((TF[(q&7) as usize]*2.0) as u16).min(0x7fff)|(*a&0x8000)|((q as u16&8)<<12)})}}
   for(s,&a)in acc.iter().enumerate(){if a!=0{let v=(a&0x7fff) as f32/2.0+if a>>15==1{3.0}else{0.0};let norm=c.s[c.len[s] as usize][0];let norm=1.0/norm-1.0;top.add(C*v/(v+norm),s as u32)}}};
  let (a,ra)=time(&mut||{let mut top=Top::new(k);let mut rd=0;if let Some(e)=exact{let l=&ls[e as usize];rd+=l.n as u64;for b in 0..l.nb(){l.block(b,&mut|s,q|top.add(c.sc(s,q),s))}}sum(&mut top,&mut rd);(top,rd,0)});
  let (b,rb)=time(&mut||{let mut top=Top::new(k);let mut rd=0;if let Some(e)=exact{block_max(&ls[e as usize],1.0,&mut top,&mut rd)}if top.min()<C{sum(&mut top,&mut rd)}(top,rd,0)});
  let best=|bounds:bool|{let mut top=Top::new(k);let mut rd=0;let mut op=0;if let Some(e)=exact{block_max(&ls[e as usize],1.0,&mut top,&mut rd)}
   if top.min()<C{let mut o:Vec<u32>=parts.to_vec();if bounds{o.sort_unstable_by_key(|&x|{let l=&ls[x as usize];std::cmp::Reverse((l.max,l.n))})}
    for &x in &o{let l=&ls[x as usize];if bounds&&l.mx()*C<top.min(){break}op+=1;block_max(l,C,&mut top,&mut rd)}}(top,rd,op)};
  let (cc,rc)=time(&mut||best(true));let (dd,rd)=time(&mut||best(false));
  assert_eq!(rc.0.v,rd.0.v);assert_eq!(ra.0.v,rb.0.v);
  let same=ra.0.v.iter().filter(|x|rc.0.v.iter().any(|y|y.1==x.1)).count();
  println!("{t} | {} | {df} | {a:.0} | {b:.0}, {}, {same} | {cc:.0}, {}, {} | {dd:.0}",set.len(),rb.1,rc.1,rc.2)}}
}
