set -u
. ~/.cargo/env; W=~/work/m2; rm -rf $W; mkdir -p $W
(cd ~/n36/tools/validation && cargo build --release 2>&1 | tail -1); cp ~/n36/tools/validation/target/release/siftwake-validation ~/n36/new
A=~/suite/20261222-0849-e5ad201-worktree/new; B=~/n35/new; C=~/n36/new
$A load $W/base siftwake 10000 1000 1000 > /dev/null
cp -r $W/base $W/s; $A commit $W/s sqlite 10 1 1 0 >/dev/null 2>&1; rm -rf $W/s
for r in 1 2 3 4; do o="A B C"; [ $((r%2)) = 0 ] && o="C B A"
 for b in 1 10 100 1000; do for v in $o; do rm -rf $W/db; cp -r $W/base $W/db; sync
  echo "$v $r batch $b $(${!v} commit $W/db siftwake 10000 $b 5 0 | grep -o '"documents_per[^,]*\|"ms":{[^}]*}\|"cpu_ms[^,]*' | tr '\n' ' ')"; done; done; done
for v in A C; do cp -r $W/base $W/t; strace -f -c -e trace=fsync -o $W/t.txt ${!v} commit $W/t siftwake 10000 1 2 0 | grep -o '"n":[0-9]*'; grep fsync $W/t.txt; rm -rf $W/t; done
rm -rf $W
