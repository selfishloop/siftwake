set -u
. ~/.cargo/env; W=~/work/exp; L=~/exp/limit400; P=~/exp/pool24
sed -i 's/Pool::with_baseline(20 \* 1024/Pool::with_baseline(24 * 1024/' ~/exp/src/write_budget.rs; grep -c "with_baseline(24" ~/exp/src/write_budget.rs
(cd ~/exp/tools/validation && cargo build --release 2>&1 | tail -1); cp ~/exp/tools/validation/target/release/siftwake-validation $P
for r in 1 2 3; do for v in limit400 pool24; do b=~/exp/$v
 rm -rf $W/db; cp -r $W/big $W/db; sync
 echo "$v $r $($b commit $W/db siftwake 10000 1 7 0 | grep -o '"ms":{[^}]*}')"
done; done
