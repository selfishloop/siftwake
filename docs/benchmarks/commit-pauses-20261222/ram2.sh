. ~/.cargo/env; W=~/work/ram; mkdir -p ~/work; (cd ~/n36/tools/validation && cargo build --release 2>&1 | tail -1); cp ~/n36/tools/validation/target/release/siftwake-validation ~/n36/newP
A=~/suite/20261222-0849-e5ad201-worktree/new; C=~/n36/new; P=~/n36/newP
f() { grep -o '"load_s":[0-9.]*\|"memory_loaded":{[^}]*}\|"memory_maintained":{[^}]*}' | sed 's/"fds[^}]*"peak"/"peak"/;s/,"private_dirty[^}]*//' | tr '\n' ' '; }
for r in 1 2 3; do for v in A C P; do echo "$v $(eval "\$$v load $W siftwake 100000 1000 1000" | f)"; done; done
for r in 1 2 3; do for v in A C P; do rm -rf $W; eval "\$$v load $W siftwake 10000 1000 1000" >/dev/null; echo "$v b1 $(eval "\$$v commit $W siftwake 10000 1 5 0" | grep -o '"p50":[0-9.]*\|"p95":[0-9.]*' | tr '\n' ' ')"; done; done; rm -rf $W
