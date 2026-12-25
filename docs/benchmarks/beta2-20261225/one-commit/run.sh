. ~/.cargo/env; while pgrep -f "[t]5.sh" >/dev/null; do sleep 5; done
cat ~/t5/out; grep "test result" ~/t5/tests.log | awk '{p+=$4;f+=$6;i+=$8} END{print p,f,i}'; grep -E "panicked|FAILED|^error" ~/t5/tests.log | cut -c1-300 | head -20
cd ~/rr/r3; CARGO_PROFILE_RELEASE_DEBUG=1 RUSTFLAGS="-C force-frame-pointers=yes" CARGO_TARGET_DIR=~/rr/relp cargo build --release 2>&1 | grep -E "^error|Finished" -A9; cp ~/rr/relp/release/cmp ~/lp/cmp-c
export CORPUS=syn; rm -rf ~/lp/one-*; mkdir ~/lp/one-k ~/lp/one-s ~/lp/one-t
timeout -s KILL 40 ~/lp/cmp-c one sift ~/lp/one-k 1000000 2>&1 | tail -1; echo "killed: $(ls ~/lp/one-k | wc -l) files $(du -sm ~/lp/one-k | cut -f1) MB"
CORPUS=syn BATCH=1000 ~/lp/cmp-c query sift ~/lp/one-k 0 2>&1 | head -2 | cut -c1-200; echo "after open: $(ls ~/lp/one-k | wc -l) files $(du -sm ~/lp/one-k | cut -f1) MB"; rm -rf ~/lp/one-k
~/lp/cmp-c one sift ~/lp/one-s 1000000 2>&1 | cut -c1-900; rm -rf ~/lp/one-s/*
~/lp/cmp-c one tan ~/lp/one-t 1000000 2>&1 | cut -c1-900; rm -rf ~/lp/one-t
export CORPUS=$HOME/tr.payload; for v in b c b c b c; do D=~/lp/y-$RANDOM; mkdir $D; echo "$v $(BATCH=10000 ~/lp/cmp-$v load sift $D 50000 2>/dev/null | grep -o '"commit_max[^k]*\|"commit_p50":[0-9.]*\|"cpu":[0-9.]*\|"seconds":[0-9.]*\|"peak":[0-9.]*' | tr '\n' ' ')"; rm -rf $D; done
