set -eu; . ~/.cargo/env; mkdir -p ~/one; cd ~/one; rm -rf eng tool
mkdir eng; cp -r ~/ram1m/src/{src,Cargo.toml,Cargo.lock,capi,tests,examples,README.md} eng/ ; cp -r ~/ram1m/src/benches eng/ 2>/dev/null || true
sed -i 's/keys: 100_000,/keys: 100_000_000,/; s/bytes: 64 \* 1024 \* 1024,/bytes: 16 * 1024 * 1024 * 1024,/' eng/src/engine.rs
grep -n -A4 'const LARGE_MERGE' eng/src/engine.rs
mkdir -p tool/src; cat > tool/Cargo.toml <<T
[package]
name="one"
version="0.1.0"
edition="2024"
[dependencies]
siftwake={path="../eng"}
[workspace]
T
cat > tool/src/main.rs <<T
fn main(){let d=std::env::args().nth(1).unwrap();let t=std::time::Instant::now();let mut db=siftwake::Database::open(&d).unwrap();for _ in 0..12{db.maintain_idle().unwrap();}let n=std::fs::read_dir(&d).unwrap().filter(|e|{let n=e.as_ref().unwrap().file_name().into_string().unwrap();n.starts_with("run-")&&n.ends_with(".fdb")}).count();println!("runs {n} seconds {:.1}",t.elapsed().as_secs_f64());let s=std::fs::read_to_string("/proc/self/io").unwrap();println!("{}",s.lines().find(|l|l.starts_with("write_bytes")).unwrap());}
T
(cd tool && cargo build --release 2>&1 | tail -3)
rm -rf p1 m1; cp -r ~/rr/d/p-sift p1; ./tool/target/release/one p1; ls p1/*.fdb; cp -r ~/ram1m/d/siftwake m1; ./tool/target/release/one m1; ls m1/*.fdb; du -sm p1 ~/rr/d/p-sift m1 ~/ram1m/d/siftwake
echo READY
