# mid.sh OTHER: the first commit after beta 2 twice, OTHER with two arenas between
set -e; . ~/.cargo/env 2>/dev/null || true
R=~/suite/20261226-0024-30272079; rm -rf midsrc; cp -a $R/src midsrc; rm -rf midsrc/src; tar x -C midsrc < mid.tar; find midsrc/src -type f -exec touch {} +
cd midsrc/tools/validation; CARGO_TARGET_DIR=~/midtarget cargo build --release 2>&1 | tail -3; cp ~/midtarget/release/siftwake-validation ~/mid; cd ~
export SIFTWAKE_LIGHT=0; mkdir -p md; rm -rf md/*; echo built > md/built
run() { rm -rf md/db; sync; sleep 5; MI_OUT=md/$1.heap LD_PRELOAD=$PWD/mi/mi.so "$2" soak md/db 100000 600 0 1 > md/$1.jsonl 2> md/$1.err; }
run 0-mid ~/mid; MALLOC_ARENA_MAX=2 run 1-$1-arena2 $R/$1; run 2-mid ~/mid
rm -rf md/db; echo done > md/done
