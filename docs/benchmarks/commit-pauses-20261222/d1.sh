until grep -q READY setup.log; do sleep 1; done; . ~/.cargo/env
cp -r diag diagL; sed -i 's/^const PENDING_RUN_LIMIT: usize = 20;/const PENDING_RUN_LIMIT: usize = 200;/' diagL/src/engine.rs
for d in diag diagL; do (cd $d/tools/validation && CARGO_TARGET_DIR=~/t_$d cargo build --release > ~/b_$d.log 2>&1; cp ~/t_$d/release/siftwake-validation ~/bin/$d) & done; wait; ls bin
for v in diag diagL; do echo "== $v"; bin/$v load ~/w siftwake 1200000 1000 1000 2> $v.err | grep -o '"documents_per_s":[0-9.]*\|"commit_ms":{[^}]*}\|"memory_loaded":{[^}]*}\|"maintenance_s":[0-9.]*' | tr '\n' ' '; echo; grep commit $v.err | cut -c1-420; done
