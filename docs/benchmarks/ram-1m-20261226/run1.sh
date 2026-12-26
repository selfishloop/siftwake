# Waits for the suite, then: memory of both engines at 1,000,000 documents.
. ~/.cargo/env
set -u; cd ~/ram1m; R=~/suite/$1/results
until grep -qE 'FINISHED|STOPPED' $R/status.txt; do sleep 20; done
sleep 5; grep -E 'FINISHED|STOPPED' $R/status.txt > suite.txt
(cd src/tools/validation && CARGO_PROFILE_RELEASE_DEBUG=1 cargo build --release > ~/ram1m/build.log 2>&1) || { echo build failed > done; exit 1; }
B=$(ls src/tools/validation/target/release/siftwake-validation); mkdir -p out
for e in siftwake tantivy; do $B load d/$e $e 1000000 1000 1000 > out/load-$e.json 2> out/load-$e.err; done
ls -la d/siftwake > out/files.txt; ls -la d/tantivy >> out/files.txt
for i in 1 2 3; do for e in siftwake tantivy; do $B ram d/$e $e 1000000 > out/ram-$e-$i.json 2> out/ram-$e-$i.err; done; done
for e in siftwake tantivy; do for k in 0 99; do RAM_KEEP=1 RAM_STEPS=$k heaptrack -o ~/ram1m/out/ht-$e-$k $B ram d/$e $e 1000000 > out/ht-$e-$k.json 2>&1
f=$(ls out/ht-$e-$k.zst out/ht-$e-$k.gz 2>/dev/null | head -1); heaptrack_print -f $f -l 1 -p 1 -a 0 -T 0 -n 25 -s 8 > out/ht-$e-$k.txt 2>&1; done; done
date > done
