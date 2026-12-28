#![allow(dead_code)]
#[path = "REPO/src/payload/dict_lz4.rs"]
mod dict_lz4;
use std::time::Instant;
use std::hint::black_box;
fn corpus(path:&str,n:usize,size:usize)->Vec<(String,String)>{
    use std::io::Read;
    let mut f=std::io::BufReader::with_capacity(1<<20,std::fs::File::open(path).unwrap());
    f.read_exact(&mut [0u8;20]).unwrap(); let mut out=vec![];
    while out.len()<n { let mut h=[0u8;16]; if f.read_exact(&mut h).is_err(){break}
        let mut b=vec![0;u32::from_le_bytes(h[..4].try_into().unwrap()) as usize]; f.read_exact(&mut b).unwrap();
        let j:serde_json::Value=serde_json::from_slice(&b).unwrap(); let d=&j["document"];
        let (t,x)=(d["title"].as_str().unwrap(),d["text"].as_str().unwrap());
        let mut p=String::new();
        for w in x.split_inclusive(char::is_whitespace){p.push_str(w); if p.len()>=size{out.push((t.into(),std::mem::take(&mut p))); if out.len()==n{break}}}
        if out.len()<n && p.len()>40 {out.push((t.into(),p))}
    } out }
// abi: the key and the two fields a C ABI (C#) document has.
fn key(id:usize,abi:bool)->[String;3]{if abi{["frunner".into(),"files".into(),format!("{id:016x}")]}else{["s".into(),"c".into(),format!("{id:08}")]}}
fn nums(id:usize,x:&str)->[(&'static str,u8,u64);2]{[("mtime",3,1_700_000_000_000+(id as u64).wrapping_mul(0x9E3779B97F4A7C15)%50_000_000_000),("size",4,x.len() as u64)]}
fn off1(id:usize,t:&str,x:&str,abi:bool)->Vec<u8>{
    let k=key(id,abi); let mut tail=vec![];
    if abi{tail.extend(2u32.to_le_bytes()); for (n,g,v) in nums(id,x){tail.extend((n.len() as u32).to_le_bytes()); tail.extend(n.bytes()); tail.push(g); tail.extend(v.to_le_bytes())}}else{tail.extend([0;4])}
    let mut h=b"OFF1".to_vec(); h.extend((id as u64/1000+1).to_le_bytes()); h.resize(44,0);
    let mut at=44u32; for (i,l) in [k[0].len(),k[1].len(),k[2].len(),t.len(),x.len(),tail.len(),4].into_iter().enumerate(){h[12+i*4..16+i*4].copy_from_slice(&at.to_le_bytes()); at+=l as u32}
    h[40..44].copy_from_slice(&at.to_le_bytes()); for s in &k{h.extend(s.bytes())} h.extend(t.bytes()); h.extend(x.bytes()); h.extend(tail); h.extend([0;4]); h }
fn var(h:&mut Vec<u8>,mut n:u64){loop{let b=(n&127) as u8; n>>=7; h.push(if n>0{b|128}else{b}); if n==0{break}}}
// The same facts, key and version included (the .fdb stays complete), lengths as varints.
fn small(id:usize,t:&str,x:&str,abi:bool)->Vec<u8>{
    let k=key(id,abi); let mut h=vec![]; var(&mut h,id as u64/1000+1); var(&mut h,t.len() as u64);
    if abi{for (_,_,v) in nums(id,x){var(&mut h,v)}}
    h.push(k[2].len() as u8); h.extend(k[2].bytes()); h.push(k[0].len() as u8); h.push(k[1].len() as u8); h.extend(k[0].bytes()); h.extend(k[1].bytes());
    if abi{h.push(2); for (n,g,_) in nums(id,x){h.push(n.len() as u8); h.extend(n.bytes()); h.push(g)}}else{h.push(0)} h.push(0);
    h.extend(t.bytes()); h.extend(x.bytes()); h }
fn sample(p:&[Vec<u8>],samples:usize,per:usize,skip:usize)->Vec<u8>{let mut d=vec![]; for s in 0..samples{let r=&p[s*p.len()/samples]; d.extend(&r[skip..r.len().min(skip+per)]); if d.len()>=65536{break}} d.truncate(65536); d}
struct Rng(u64); impl Rng{fn n(&mut self,m:usize)->usize{self.0^=self.0<<13;self.0^=self.0>>7;self.0^=self.0<<17;(self.0%m as u64) as usize}}
fn show(name:&str,bytes:usize,n:usize,enc:f64,mut read:impl FnMut(usize)->usize){
    let mut r=Rng(88172645463325252); let ids:Vec<usize>=(0..40000).map(|_|r.n(n)).collect();
    let mut best=f64::MAX; for _ in 0..3{let t=Instant::now(); for &i in &ids{black_box(read(i));} best=best.min(t.elapsed().as_secs_f64()/ids.len() as f64*1e6);}
    println!("{name:<44} {:>6.1} B/doc  {:>5.2} us/read  {:>5.1} us/doc write",bytes as f64/n as f64,best,enc*1e6/n as f64); }
const ENTRY:usize=5;
fn each_lz4(name:&str,p:&[Vec<u8>],dict:&[u8],head:usize){
    let t=Instant::now(); let mut e=dict_lz4::DictEncoder::new(dict); let mut v=vec![]; let mut b=dict.len();
    for r in p{let mut o=vec![]; if !e.compress(r,r.len().saturating_sub(head+1),&mut o){o=vec![]} b+=ENTRY+if o.is_empty(){r.len()+head.min(1)}else{o.len()+head}; v.push(o)}
    let s=t.elapsed().as_secs_f64();
    show(name,b,p.len(),s,|i|{if v[i].is_empty(){return p[i].len()} lz4_flex::block::decompress_with_dict(&v[i],p[i].len(),dict).unwrap().len()}); }
fn blocks(name:&str,p:&[Vec<u8>],size:usize,dict:&[u8],z:Option<i32>){
    let t=Instant::now(); let mut e=(!dict.is_empty()).then(||dict_lz4::DictEncoder::new(dict)); let mut v:Vec<(Vec<u8>,usize)>=vec![]; let mut of=vec![]; let mut b=dict.len(); let mut raw=vec![];
    let mut zc=z.map(|l|zstd::bulk::Compressor::new(l).unwrap());
    for (i,r) in p.iter().enumerate(){ of.push(v.len()); raw.extend_from_slice(r);
        if raw.len()>=size||i+1==p.len(){let o=if let Some(z)=&mut zc{z.compress(&raw).unwrap()}else if let Some(e)=&mut e{let mut o=vec![]; assert!(e.compress(&raw,raw.len()*2+64,&mut o)); o}else{lz4_flex::block::compress(&raw)}; b+=o.len()+13; v.push((o,raw.len())); raw.clear()}}
    b+=2*p.len(); // length of each document in its block
    let s=t.elapsed().as_secs_f64(); let mut zd=zstd::bulk::Decompressor::new().unwrap();
    show(name,b,p.len(),s,|i|{let (o,n)=&v[of[i]]; if z.is_some(){zd.decompress(o,*n).unwrap().len()}else if dict.is_empty(){lz4_flex::block::decompress(o,*n).unwrap().len()}else{lz4_flex::block::decompress_with_dict(o,*n,dict).unwrap().len()}}); }
fn each_zstd(name:&str,p:&[Vec<u8>],kb:usize,level:i32){
    let mut r=Rng(4242); let s:Vec<&Vec<u8>>=(0..(kb*1024*100/p[0].len()).min(p.len())).map(|_|&p[r.n(p.len())]).collect();
    let tt=Instant::now(); let dict=zstd::dict::from_samples(&s,kb*1024).unwrap(); let train=tt.elapsed().as_secs_f64();
    let t=Instant::now(); let mut c=zstd::bulk::Compressor::with_dictionary(level,&dict).unwrap();
    c.include_checksum(false).unwrap(); c.include_dictid(false).unwrap(); c.include_contentsize(false).unwrap();
    let v:Vec<_>=p.iter().map(|r|c.compress(r).unwrap()).collect(); let e=t.elapsed().as_secs_f64();
    let b=dict.len()+v.iter().map(|o|o.len()+ENTRY+3).sum::<usize>(); let mut d=zstd::bulk::Decompressor::with_dictionary(&dict).unwrap();
    show(&format!("{name} (train {train:.1} s)"),b,p.len(),e,|i|d.decompress(&v[i],p[i].len()).unwrap().len()); }
fn main(){
    let a:Vec<String>=std::env::args().collect(); let n:usize=a[2].parse().unwrap(); let size:usize=a[3].parse().unwrap();
    let abi=a[4]=="abi"; let mut docs=corpus(&a[1],n,size); let n=docs.len();
    for shuffled in [false,true]{
        if shuffled{let mut r=Rng(99); for i in (1..n).rev(){docs.swap(i,r.n(i+1))}}
        println!("\n{n} passages, {}; title+text {:.1} B/doc",if shuffled{"shuffled"}else{"neighbours come from one article"},docs.iter().map(|(t,x)|t.len()+x.len()).sum::<usize>() as f64/n as f64);
        let o:Vec<_>=docs.iter().enumerate().map(|(i,(t,x))|off1(i,t,x,abi)).collect(); let s:Vec<_>=docs.iter().enumerate().map(|(i,(t,x))|small(i,t,x,abi)).collect();
        let d1=sample(&o,64,1024,44); let d2=sample(&o,65536/200,1024,44); let d3=sample(&s,65536/200,1024,0);
        println!("dictionary today {} bytes",d1.len());
        each_lz4("today: each alone, LZ4, 64 samples",&o,&d1,12);
        each_lz4("same format, dictionary filled to 64 KB",&o,&d2,12);
        each_lz4("small header, LZ4, full dictionary",&s,&d3,3);
        for kb in [4,8,16,32]{blocks(&format!("blocks {kb} KB, small header, LZ4"),&s,kb*1024,&[],None);}
        blocks("blocks 4 KB + dictionary",&s,4096,&d3,None); blocks("blocks 16 KB + dictionary",&s,16384,&d3,None);
        each_zstd("each alone, zstd 3, 64 KB dictionary",&s,64,3); each_zstd("each alone, zstd 3, 256 KB dictionary",&s,256,3);
        blocks("blocks 4 KB, zstd 3",&s,4096,&[],Some(3)); blocks("blocks 16 KB, zstd 3",&s,16384,&[],Some(3));
    }}
