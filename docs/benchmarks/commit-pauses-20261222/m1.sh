set -u
. ~/.cargo/env; W=~/work/m1; A=~/suite/20261222-0849-e5ad201-worktree/new; rm -rf $W; mkdir -p $W
(cd ~/n35/tools/validation && cargo build --release 2>&1 | tail -1); B=~/n35/new; cp ~/n35/tools/validation/target/release/siftwake-validation $B
$A load $W/base siftwake 10000 1000 1000 >/dev/null
for i in 1 2; do $A commit $W/base siftwake 10000 10000 4 0 >/dev/null; $A commit $W/base siftwake 10000 1 2 0 >/dev/null; done; $A commit $W/base siftwake 10000 10000 4 0 >/dev/null
for r in 1 2 3; do for v in A B; do
 for b in 1 10 100; do rm -rf $W/db; cp -r $W/base $W/db; sync
 echo "$v $r batch $b $(${!v} commit $W/db siftwake 10000 $b 7 0 | grep -o '"ms":{[^}]*}\|"written[^,}]*\|"documents_per[^,]*' | tr '\n' ' ') runs $(ls $W/db/run-*.fdb | wc -l)"; done
done; done
for v in A B A B; do echo "$v load $(${!v} load $W/l siftwake 50000 1000 100)"; done
