R=~/suite/20261222-1400-8221fe9-worktree/results
until grep -q churn $R/default/progress.log; do sleep 3; done
P=$(pgrep -f "[s]uite.sh /home/bench/suite/20261222-1400" | head -1); G=$(ps -o pgid= -p $P | tr -d ' ')
trap 'kill -CONT -- -$G; echo "paket devam ediyor $(date -u +%T)"' EXIT
sleep 5; kill -STOP -- -$G; echo "paket durduruldu $(date -u +%T)"
W=~/work/ram; A=~/suite/20261222-0849-e5ad201-worktree/new; B=~/n35/new; C=~/n36/new; J=$(ls /usr/lib/x86_64-linux-gnu/libjemalloc.so* | head -1)
f() { grep -o '"load_s":[0-9.]*\|"memory_loaded":{[^}]*}\|"max":[0-9.]*' | tr '\n' ' '; }
for r in 1 2; do for v in A B C; do
 echo "$v glibc  $($(eval echo \$$v) load $W siftwake 100000 1000 1000 | f)"
 echo "$v arena2 $(MALLOC_ARENA_MAX=2 $(eval echo \$$v) load $W siftwake 100000 1000 1000 | f)"
 echo "$v jemalloc $(LD_PRELOAD=$J $(eval echo \$$v) load $W siftwake 100000 1000 1000 | f)"
done; done; rm -rf $W
