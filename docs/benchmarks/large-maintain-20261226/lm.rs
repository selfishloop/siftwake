// lm <seed|large|maint|maintidle|tick> <dir> [i]
use std::{alloc::*, io::Read, sync::atomic::{AtomicUsize, Ordering::Relaxed}, time::Instant};
struct A; static NOW: AtomicUsize = AtomicUsize::new(0); static TOP: AtomicUsize = AtomicUsize::new(0);
fn add(n: usize) { let v = NOW.fetch_add(n, Relaxed) + n; TOP.fetch_max(v, Relaxed); }
unsafe impl GlobalAlloc for A {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 { add(l.size()); unsafe { System.alloc(l) } }
    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 { add(l.size()); unsafe { System.alloc_zeroed(l) } }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) { NOW.fetch_sub(l.size(), Relaxed); unsafe { System.dealloc(p, l) } }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 { if n > l.size() { add(n - l.size()) } else { NOW.fetch_sub(l.size() - n, Relaxed); } unsafe { System.realloc(p, l, n) } }
}
#[global_allocator] static G: A = A;
type R<T> = Result<T, Box<dyn std::error::Error>>;
fn docs() -> R<impl Iterator<Item = (String, String)>> { let mut f = std::io::BufReader::with_capacity(1 << 20, std::fs::File::open("/home/bench/tr.payload")?); f.read_exact(&mut [0u8; 20])?;
    Ok((0..50_000).map(move |_| { let mut h = [0u8; 16]; f.read_exact(&mut h).unwrap(); let mut b = vec![0; u32::from_le_bytes(h[..4].try_into().unwrap()) as usize]; f.read_exact(&mut b).unwrap(); let j: serde_json::Value = serde_json::from_slice(&b).unwrap(); let d = &j["document"]; (d["title"].as_str().unwrap().into(), d["text"].as_str().unwrap().into()) })) }
fn put(id: usize, title: String, text: String) -> siftwake::Mutation { siftwake::Mutation::Put { document: siftwake::Document { key: siftwake::Key::new("s", "c", &format!("{id:08}")), title, text, fields: Default::default(), links: Default::default() }, guard: siftwake::Guard::Any } }
fn main() -> R<()> {
    let a: Vec<String> = std::env::args().collect(); let dir = std::path::Path::new(&a[2]); let t = Instant::now(); let ms = |t: Instant| t.elapsed().as_secs_f64() * 1e3; let kib = |n: &AtomicUsize| n.load(Relaxed) as f64 / 1048576.0;
    match a[1].as_str() {
        "seed" => { let mut db = siftwake::Database::open(dir)?; let mut d = docs()?.enumerate(); loop { let b: Vec<_> = d.by_ref().take(1000).map(|(i, (x, y))| put(i, x, y)).collect(); if b.is_empty() { break } db.commit(b)?; } db.maintain_idle()?; db.wait_for_derived_indexes()?; }
        "large" => { let i: usize = a[3].parse()?; let to = [2 << 20, 8 << 20, (32 << 20) - (64 << 10)]; let mut d = docs()?; let mut text = String::new(); for &n in &to[..=i] { text = String::with_capacity(n); for (_, x) in d.by_ref() { if text.len() + x.len() >= n { break } text += &x; text.push('\n'); } }
            let mut db = siftwake::Database::open(dir)?; let t = Instant::now(); db.commit(vec![put(50_000 + i, format!("large {i}"), text)])?; println!("large {i} {:.0} ms", ms(t)); }
        "small" => { let mut db = siftwake::Database::open(dir)?; for i in 0..3 { db.commit(vec![put(60_000 + i, "x".into(), "kısa belge".into())])?; } }
        what => { let mut db = siftwake::Database::open(dir)?; let open = ms(t); let t = Instant::now();
            if what == "tick" { while db.poll_maintenance(std::time::Duration::from_millis(5))? != siftwake::MaintenanceStep::Idle { if t.elapsed().as_secs() > 60 { return Err("tick".into()); } } } else { db.maintain_idle()?; } let m = ms(t); let t = Instant::now(); db.wait_for_derived_indexes()?;
            println!("{what} open {open:.1} maintain {m:.1} derived {:.1} ms heap {:.1} MiB runs {}", ms(t), kib(&TOP), db.stats()?.segments); }
    }
    Ok(())
}
