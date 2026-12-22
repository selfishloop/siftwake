. ~/.cargo/env; (cd n37/tools/validation && cargo build --release 2>&1 | tail -1); cp n37/tools/validation/target/release/siftwake-validation bin/F; sync
f() { grep -o '"documents_per_s":[0-9.]*\|"commit_ms":{[^}]*}\|"memory_loaded":{[^}]*}\|"maintenance_s":[0-9.]*\|"written_mb":[0-9.]*\|"disk_mb":[0-9.]*' | sed 's/"fds[^}]*"peak"/"peak"/;s/,"private_dirty[^}]*//' | tr '\n' ' '; }
for v in F A; do echo "$v load $(bin/$v load w$v siftwake 1000000 1000 1000 | f)"; done
for r in 1 2 3; do for v in A F; do bin/$v search w$v siftwake 1000000 100 > s_$v$r.json; done; done; echo SEARCH; ls -la s_*.json | awk '{print $5,$9}'
