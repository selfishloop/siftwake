. ~/.cargo/env; cd ~; (cd e36/tools/validation && cargo build --release 2>&1 | tail -3); cp e36/tools/validation/target/release/siftwake-validation E || exit 1
sum() { awk '/^(\[pid *[0-9]+\] |[0-9]+ )?p?writev?(64)?\(|pwrite64\(|write\(/ && match($0,/<[^>]*>/){p=substr($0,RSTART+1,RLENGTH-2); sub(/.*\//,"",p); gsub(/[0-9]+/,"N",p); if($0 ~ /= [0-9]+$/){n=$NF; b[p]+=n; c[p]++}} END{for(p in b) printf "%8.1f MB %7d %s\n",b[p]/1e6,c[p],p}' $1 | sort -rn | head -14; }
w() { strace -f --seccomp-bpf -y -e trace=write,pwrite64,writev,pwritev -s 0 -o st$1 ./E load w$1 siftwake $2 1000 $3 > w$1.json 2> w$1.err; echo "== $2 belge, commit $3"; grep -o '"written_mb":[0-9.]*\|"text_mb":[0-9.]*\|"disk_mb":[0-9.]*' w$1.json | tr '\n' ' '; echo; sum st$1; }
w 1 300000 1000 > o1 & w 2 100000 100 > o2 & wait; cat o1 o2; rm -f st1 st2
echo "== alt dize"; for r in 1 2; do for t in 64 4096; do PAGE_TOKENS=$t ./E churn c$t 100000 1 > c$t.$r.jsonl; echo "sinir $t"; grep -o '"query_ms":{[^}]*}\|"step":"[a-z]*"' c$t.$r.jsonl | paste - -; done; done
echo "== RAM"; ./E load r1 siftwake 1000000 1000 1000 > r1.json; ./E ram r1; echo EXPDONE
