// Throwaway: what BM25 data costs and how much of it a top-10 reads.
use std::{collections::HashMap, io::Read, time::Instant};
fn fold(t: &str) -> String { t.chars().flat_map(|c| match c {'I'|'İ'|'ı'=>'i','Ç'|'ç'=>'c','Ğ'|'ğ'=>'g','Ö'|'ö'=>'o','Ş'|'ş'=>'s','Ü'|'ü'=>'u',_=>c}.to_lowercase()).collect() }
fn words(t: &str) -> impl Iterator<Item=&str> { t.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()) }
fn vl(v: u32) -> usize { match v {0..=127=>1,128..=16383=>2,16384..=2097151=>3,_=>4} }
// Length in one byte: 3 bits after the leading one.
fn enc(l: u32) -> u8 { if l<8 {l as u8} else {let s=31-l.leading_zeros()-3; ((s+1)<<3) as u8 | ((l>>s)&7) as u8} }
fn dec(b: u8) -> u32 { let (e,m)=((b>>3) as u32,(b&7) as u32); if e==0 {m} else {(8|m)<<(e-1)} }
struct P { slot: Vec<u32>, tf: Vec<u8> } // tf: bit 7 = in the title
struct Top { v: Vec<(f32,u32)> }
impl Top { fn new()->Self{Top{v:vec![]}} fn min(&self)->f32{ if self.v.len()<10 {-1.0} else {self.v[9].0} }
 fn add(&mut self,s:f32,d:u32){ if self.v.len()==10 && (s,d)<=(self.v[9].0,self.v[9].1) {return} let at=self.v.iter().position(|x|(s,d)>(x.0,x.1)).unwrap_or(self.v.len()); self.v.insert(at,(s,d)); self.v.truncate(10);} }
fn main() {
  let n: usize = 50000; let t0=Instant::now();
  let mut f = std::io::BufReader::with_capacity(1<<20, std::fs::File::open("D:/frunner-corpus/trwiki-100k-cap200k/corpus.payload-bench").unwrap());
  let mut h=[0u8;20]; f.read_exact(&mut h).unwrap();
  let mut d: HashMap<String,u32>=HashMap::new(); let mut ps: Vec<P>=vec![]; let mut len=vec![0u8;n]; let mut total=0u64;
  let mut local: HashMap<u32,(u32,bool)>=HashMap::new(); let mut text=0u64;
  for id in 0..n { let mut h=[0u8;16]; f.read_exact(&mut h).unwrap(); let z=u32::from_le_bytes(h[..4].try_into().unwrap()) as usize; let mut b=vec![0;z]; f.read_exact(&mut b).unwrap();
    let j: serde_json::Value=serde_json::from_slice(&b).unwrap(); let doc=&j["document"]; let (ti,tx)=(doc["title"].as_str().unwrap(),doc["text"].as_str().unwrap()); text+=tx.len() as u64;
    local.clear(); let mut l=0u32;
    for (part,title) in [(ti,true),(tx,false)] { let s=fold(part); for w in words(&s) { l+=1; let k=match d.get(w){Some(&k)=>k,None=>{let k=ps.len() as u32; d.insert(w.into(),k); ps.push(P{slot:vec![],tf:vec![]}); k}}; let e=local.entry(k).or_insert((0,false)); e.0+=1; e.1|=title; } }
    len[id]=enc(l); total+=l as u64;
    for (&k,&(c,t)) in &local { let p=&mut ps[k as usize]; p.slot.push(id as u32); p.tf.push(c.min(127) as u8 | if t {128} else {0}); } }
  println!("docs {n} text {:.1} MB words {} occurrences {} read {:.1}s", text as f64/1e6, ps.len(), total, t0.elapsed().as_secs_f64());
  let (mut post,mut gaps,mut nib,mut packed,mut one,mut split,mut blocks,mut titles)=(0u64,0u64,0u64,0u64,0u64,0u64,0u64,0u64); let mut hist=[0u64;5];
  for p in &ps { let c=p.slot.len(); post+=c as u64; let mut q=0; for (i,&s) in p.slot.iter().enumerate(){ gaps+=vl(if i==0{s}else{s-q}) as u64; q=s; }
    let mut big=0u64; for &t in &p.tf { let v=(t&127) as u32; titles+=(t>>7) as u64; hist[match v{1=>0,2=>1,3..=7=>2,8..=15=>3,_=>4}]+=1; if v>=8 {big+=1} }
    nib+=(c as u64+1)/2+big; // 3 bits count + title bit, escape byte
    for b in p.tf.chunks(128) { let m=b.iter().map(|t|(t&127) as u32).max().unwrap()-1; let bits=32-m.leading_zeros(); let any=b.iter().any(|t|t>>7==1); packed+=1+((bits + any as u32)*b.len() as u32).div_ceil(8) as u64; }
    // one bit "more than once or title", then a nibble for those
    let more=p.tf.iter().filter(|&&t|t!=1).count() as u64; if more==0 {one+=1; split+=0} else {one+=1+(c as u64).div_ceil(8)+more.div_ceil(2)+big; split+=1}
    if c>128 {blocks+=(c as u64).div_ceil(128)*8} }
  let mb=|x:u64|x as f64/1e6; let all1=ps.iter().filter(|p|p.tf.iter().all(|&t|t==1)).count();
  println!("postings {post}, in title {titles}, tf 1/2/3-7/8-15/16+ {hist:?}, words with only tf=1 {all1} ({split} others)");
  println!("MB: slot gaps {:.1} | tf byte {:.1}, nibble {:.1}, packed per 128 {:.1}, one bit+nibble {:.1} | lengths {:.2} | block bounds {:.2}", mb(gaps),mb(post),mb(nib),mb(packed),mb(one),n as f64/1e6,mb(blocks));
  // Top 10.
  let avg=total as f32/n as f32; let norm: Vec<f32>=(0..=255u8).map(|b|1.2*(0.25+0.75*dec(b) as f32/avg)).collect();
  let sc=|t:u8,l:u8|{let v=(t&127) as f32+if t>>7==1{3.0}else{0.0}; v/(v+norm[l as usize])};
  let q:serde_json::Value=serde_json::from_slice(&std::fs::read("D:/frunner-corpus/trwiki-100k-cap200k/queries.json").unwrap()).unwrap();
  let mut terms:Vec<String>=vec![]; for (_,v) in q.as_object().unwrap(){ if let Some(a)=v.as_array(){ for x in a { if let Some(t)=x["text"].as_str(){terms.push(t.into())} } } } for t in ["ve","bir","if","id"]{terms.push(t.into())}
  let mut sorted:Vec<(&String,u32)>=d.iter().map(|(a,&b)|(a,b)).collect(); sorted.sort();
  println!("query | df | exact: all us, blocks us, blocks read | prefix words, df, all us");
  for t in &terms { let s=fold(t); let ks:Vec<u32>=words(&s).filter_map(|w|d.get(w).copied()).collect(); if ks.is_empty(){continue}
    let time=|f:&mut dyn FnMut()->usize|{let mut v=vec![];let mut r=0;for _ in 0..9{let a=Instant::now();r=f();v.push(a.elapsed().as_secs_f64()*1e6)}v.sort_by(f64::total_cmp);(v[4],r)};
    if ks.len()==1 { let p=&ps[ks[0] as usize]; let idf=1.0;
      let mx:Vec<f32>=p.slot.chunks(128).zip(p.tf.chunks(128)).map(|(s,t)|s.iter().zip(t).map(|(&s,&t)|sc(t,len[s as usize])).fold(0.0,f32::max)).collect();
      let mut a1=vec![]; let (a,_)=time(&mut||{let mut top=Top::new(); for (&s,&t) in p.slot.iter().zip(&p.tf){top.add(idf*sc(t,len[s as usize]),s)} a1=top.v; 0});
      let mut b1=vec![]; let (b,rd)=time(&mut||{let mut top=Top::new(); let mut rd=0; for i in (0..mx.len()).rev(){ if mx[i]<top.min(){continue} rd+=1; let r=i*128..((i+1)*128).min(p.slot.len()); for k in r.rev(){top.add(sc(p.tf[k],len[p.slot[k] as usize]),p.slot[k])} } b1=top.v; rd});
      assert_eq!(a1,b1);
      let w=words(&s).next().unwrap().to_owned(); let lo=sorted.partition_point(|x|x.0.as_str()<w.as_str()); let set:Vec<u32>=sorted[lo..].iter().take_while(|x|x.0.starts_with(&w)).map(|x|x.1).collect();
      let mut df=0; let (c,_)=time(&mut||{let mut acc=vec![0u8;n]; for &k in &set{let p=&ps[k as usize]; for (&s,&t) in p.slot.iter().zip(&p.tf){let a=&mut acc[s as usize]; *a=((*a&127) as u32+(t&127) as u32).min(127) as u8|(*a&128)|(t&128)}} let mut top=Top::new(); df=0; for (s,&t) in acc.iter().enumerate(){ if t!=0 {df+=1; top.add(sc(t,len[s]),s as u32)}} 0});
      println!("{t} | {} | {a:.0} {b:.0} {rd}/{} | {} {df} {c:.0}",p.slot.len(),mx.len(),set.len()); } }
}
