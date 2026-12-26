set -eu; . ~/.cargo/env; R=~/suite/20261226-1116-30272079-worktree; W=~/ma; rm -rf $W; mkdir -p $W/tool/src $W/q; cd $W
cat > tool/Cargo.toml <<T
[package]
name="ma"
version="0.1.0"
edition="2024"
[dependencies]
siftwake={path="$R/src"}
[workspace]
T
cat > tool/src/main.rs <<'T'
fn main(){let a:Vec<_>=std::env::args().collect();let mut db=siftwake::Database::open(&a[2]).unwrap();let t=std::time::Instant::now();
if a[1]=="merge"{db.merge_all().unwrap();println!("merged {:.2} s, runs {}",t.elapsed().as_secs_f64(),db.stats().unwrap().segments);return}
let wait:u64=a[3].parse().unwrap();db.start_merge_all().unwrap();std::thread::sleep(std::time::Duration::from_millis(wait));let run=db.merge_all_running();let t=std::time::Instant::now();drop(db);let c=t.elapsed().as_secs_f64()*1e3;
let db=siftwake::Database::open(&a[2]).unwrap();println!("closed {wait} ms into the merge (running {run}) in {c:.1} ms, runs {}, documents {}",db.stats().unwrap().segments,db.stats().unwrap().documents);}
T
(cd tool && cargo build --release 2>&1 | tail -1); T=$W/tool/target/release/ma
cp -r ~/rr/d/p-sift p1; $T merge p1; ls p1/*.fdb | wc -l
cp -r ~/ram1m/d/siftwake m1; sync; for w in 500 2000 5000 8000 11000 14000; do $T close m1 $w; done; rm -rf m1
cd ~/rr; P=~/prof4/target/release/prof; o=$W/q
for r in 1 2 3; do for m in prefix word; do for h in keys docs; do for a in two one tan; do case $a in
 tan) [ $m = word ] && ~/prof2/target/release/prof tan d/p-tan both $h 10 15 @$HOME/mq.tsv > $o/tan-any-$h-$r.tsv || true;;
 two) $P sift d/p-sift $m $h 10 15 @$HOME/mq.tsv > $o/two-$m-$h-$r.tsv;;
 one) $P sift $W/p1 $m $h 10 15 @$HOME/mq.tsv > $o/one-$m-$h-$r.tsv;; esac; done; done; done; done
for m in prefix word; do $P sift d/p-sift $m keys 10 1 %$HOME/mq.tsv > $o/hits-two-$m.txt; $P sift $W/p1 $m keys 10 1 %$HOME/mq.tsv > $o/hits-one-$m.txt; cmp $o/hits-two-$m.txt $o/hits-one-$m.txt && echo "same results $m" || diff $o/hits-two-$m.txt $o/hits-one-$m.txt | grep -c '^<' || true; done
python3 ~/ana5.py $o two one tan
