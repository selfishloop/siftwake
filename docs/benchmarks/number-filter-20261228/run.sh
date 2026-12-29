. ~/.cargo/env; cd ~/nf/src/tools/validation; export CARGO_PROFILE_RELEASE_DEBUG=1 CARGO_PROFILE_RELEASE_STRIP=none
cargo build --release 2>&1 | grep -E "^error|Finished"; cp target/release/siftwake-validation ~/nf/n4
cd ~/nf; W=~/work/nf; rm -f r.jsonl rg.jsonl
for r in 1 2 3; do ./b search $W/s siftwake 100000 200 | sed 's/^/b /' >> r.jsonl; ./n4 search $W/s siftwake 100000 200 | sed 's/^/n4 /' >> r.jsonl; ./o search $W/o siftwake 100000 200 | sed 's/^/o /' >> r.jsonl; SORTED=size ./n4 search $W/z siftwake 100000 200 | sed 's/^/sorted /' >> r.jsonl
for a in "b s" "n4 s"; do set -- $a; ./$1 range $W/$2 100000 30 | sed "s/^/$1 /" >> rg.jsonl; done; SORTED=size ./n4 range $W/z 100000 30 | sed 's/^/sorted /' >> rg.jsonl; done
echo done > nf2.done
