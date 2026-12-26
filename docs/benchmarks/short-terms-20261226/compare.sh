python3 - <<'P'
import json,os
p=os.path.expanduser("~/rr/d/p-tan/meta.json"); m=json.load(open(p)); print([(f["name"],f["type"],f["options"]) for f in m["schema"]], len(m["segments"]))
f=os.path.expanduser("~/prof6/src/main.rs"); s=open(f).read()
if "new_prefix" not in s:
    a="t(tx))])) as Box<dyn Query> }"
    assert s.count(a)==1
    s=s.replace(a,"t(tx))].into_iter().chain(pfx.then(|| [ti,tx].map(|f| (Occur::Should, Box::new(BoostQuery::new(Box::new(FuzzyTermQuery::new_prefix(Term::from_field_text(f,w),0,true)),0.3)) as Box<dyn Query>))).into_iter().flatten()).collect())) as Box<dyn Query> }")
    s=s.replace("(Occur::Must, if both { Box::new(BooleanQuery::new(vec![","(Occur::Must, if both { Box::new(BooleanQuery::new([")
    s=s.replace("let both = a[2] != \"text\";","let both = a[2] != \"text\"; let pfx = a[2] == \"pfx\";")
    open(f,"w").write(s)
P
. ~/.cargo/env; cd ~/prof6; RUSTFLAGS="-C force-frame-pointers=yes" CARGO_PROFILE_RELEASE_DEBUG=1 cargo build --release 2>&1 | grep -E "^error|Finished" -A9
cd ~/rr; N=~/prof6/target/release/prof
for g in 1_nadir 1_orta 2_yan 3_yan baslik; do l="$g"; for x in "sift d/p-sift word" "sift d/p-sift prefix" "tan d/p-tan both" "tan d/p-tan pfx"; do for h in keys docs; do l="$l | ${x##* } $h $($N $x $h 10 1 @$HOME/mq-$g.tsv 2>/dev/null | grep -P "\t" | awk -F"\t" '{s+=$2} END{printf "%.0f",s/NR}')"; done; done; echo "$l"; done
