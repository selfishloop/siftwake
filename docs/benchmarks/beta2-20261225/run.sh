A=~/pb; B=~/b2/tools/validation/target/release/siftwake-validation; O=~/ab10; rm -rf $O; mkdir -p $O; cd $O
(cd ~/b2/tools/validation; . ~/.cargo/env; cargo build --release 2>&1 | grep -E "^error|Finished" -A6)
run(){ [ $1 = a ] && $A "${@:2}" || $B "${@:2}"; }
. ~/.cargo/env; (cd ~/rr/r3; CARGO_TARGET_DIR=~/rr/rel2/target cargo build --release 2>&1 | grep -E "^error|Finished" -A6; cp ~/rr/rel2/target/release/cmp ~/rr/cmpnew); cmp ~/rr/cmpb ~/rr/cmpnew | head -1
( export CORPUS=$HOME/tr.payload; cd ~/rr; rm -rf d/r-a d/r-b
for w in a b; do X=./cmpb; [ $w = b ] && X=./cmpnew; $X load sift d/r-$w 50000 | tail -2 | cut -c1-600; done
export QUERIES="ve,bir,istanbul,futbolcu,ve bir,bir futbolcu,türkiye cumhuriyeti,osmanlı devleti,ve timmy,ka mi,ol ka,leyla ka,k t"
rm -rf d/r-tan; ./cmpnew load tan d/r-tan 50000 >/dev/null 2>&1
rm -f mo.*; for r in 1 2 3; do ./cmpnew query tan d/r-tan 50000 2>/dev/null | grep '"ids_ms"' > mo.tan.t.$r; for m in word prefix substring; do for w in $([ $r = 2 ] && echo b a || echo a b); do X=./cmpb; [ $w = b ] && X=./cmpnew; MATCH=$m $X query sift d/r-$w 50000 2>/dev/null | grep '"ids_ms"' > mo.$m.$w.$r; done; done; done
python3 - <<P
import json
from statistics import median
T={}
for r in "123":
    for l in open(f"mo.tan.t.{r}"):
        j=json.loads(l[l.index("{"):])
        if j["k"]==10: T.setdefault(j["q"],[]).append((j["ids_ms"],j["ms"]))
print("tan ids/docs"," | ".join(f"{q} {median(x[0] for x in v):.3f}/{median(x[1] for x in v):.3f}" for q,v in T.items()))
import json
from statistics import median
for m in ["word","prefix","substring"]:
    D={}
    for w in "ab":
        for r in "123":
            for l in open(f"mo.{m}.{w}.{r}"):
                j=json.loads(l[l.index("{"):])
                if j["k"]==10: D.setdefault(j["q"],{}).setdefault(w,[]).append(j["ms"])
    print(m," | ".join(f"{q} {median(v['a']):.3f}->{median(v['b']):.3f}" for q,v in D.items()))
P
rm -rf d/r-a d/r-b d/r-tan d/p-* ) > real.txt 2>&1
for r in 1 2 3; do for w in $([ $r = 2 ] && echo b a || echo a b); do run $w load $O/d siftwake 100000 1000 1000 > load100-$w-$r.json 2>&1; rm -rf $O/d; done; done
for w in a b; do run $w load $O/$w siftwake 1000000 1000 1000 > load1m-$w.json 2>&1; done
for r in 1 2; do for w in $([ $r = 2 ] && echo b a || echo a b); do run $w search $O/$w siftwake 1000000 100 > search-$w-$r.json 2>&1; done; done
for w in a b; do echo $w $(ls -l $w | awk '{n=$9; sub(/^[^.]*\./,"",n); s[n]+=$5} END{for(k in s) if (s[k]>1e6) printf "%s=%.1f ", k, s[k]/1e6}'); done > files.txt
$B search $O/a siftwake 1000000 20 > upgrade.json 2>&1
rm -rf a b
cd ~/b2; timeout 1800 cargo test --workspace --no-fail-fast > ~/ab10/tests.log 2>&1; echo "exit $?" > ~/ab10/tests.done
