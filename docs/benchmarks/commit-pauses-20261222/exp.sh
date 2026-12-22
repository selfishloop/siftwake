set -eu
. ~/.cargo/env; S=~/suite/20261222-0849-e5ad201-worktree; O=~/out/exp; rm -rf ~/exp $O ~/work/exp; mkdir -p $O ~/work/exp
cp -r $S/src ~/exp
grep -c "if self.runs.len() >= PENDING_RUN_LIMIT {" ~/exp/src/engine.rs
sed -i 's/let merged = if self.runs.len() >= PENDING_RUN_LIMIT {/let merged = if self.runs.len() >= 400 {/' ~/exp/src/engine.rs
(cd ~/exp/tools/validation && cargo build --release 2>&1 | tail -1)
cp ~/exp/tools/validation/target/release/siftwake-validation ~/exp/limit400
$S/new load ~/work/exp/base siftwake 10000 1000 1000 > /dev/null
for r in 1 2 3; do for v in new limit400; do
 b=$S/new; [ $v = new ] || b=~/exp/limit400
 rm -rf ~/work/exp/db; cp -r ~/work/exp/base ~/work/exp/db; sync
 $b commit ~/work/exp/db siftwake 10000 10000 3 0 > /dev/null
 echo "$v $r $($b commit ~/work/exp/db siftwake 10000 1 6 0 | grep -o '"ms":{[^}]*}\|"written[^,}]*' | tr '\n' ' ')"
done; done
