. ~/.cargo/env; set -e; cd ~/s29
for t in 4096 2048 1024; do sed -i "s/^const ZSTD_MAX: usize = .*/const ZSTD_MAX: usize = $t;/" new/src/payload.rs; (cd rn; cargo build --release 2>&1 | tail -1); cp rn/target/release/relq relq-$t; done
O=ro/target/release/relq
for c in full 1m; do n=50000; s=0; [ $c = 1m ] && n=1000000 && s=300; ts="4096 2048 1024"; [ $c = 1m ] && ts=4096
 for t in $ts; do echo "== $c $t"; rm -rf d/$c/$t; /usr/bin/time -f "cpu %U+%S wall %e maxrss %M KB" ./relq-$t load sift1 d/$c/$t $n ~/tr.payload $s 2>&1 | tail -3; echo "fdb $(cat d/$c/$t/*.fdb | wc -c) all $(cat d/$c/$t/* | wc -c)"; done
 for r in 1 2 3; do L="old $ts"; [ $r = 2 ] && L="$ts old"; for b in $L; do B=./relq-$b; D=d/$c/$b; [ $b = old ] && B=$O && D=d/$c/old-sift1
  for h in docs keys; do $B sift $D word $h 10 5 @mq.tsv > o/$c/$b-t-word-$h-$r.tsv;  SORT=key $B sift $D substring $h 10 3 @sub.tsv > o/$c/$b-t-substring-$h-$r.tsv; done; done; done
 python3 - $c $ts <<'P'
import sys,statistics as st
c=sys.argv[1]
for m in ('word','substring'):
  for h in ('keys','docs'):
    for b in ['old']+sys.argv[2:]:
      v=[[float(l.split('\t')[1]) for l in open(f'o/{c}/{b}-t-{m}-{h}-{r}.tsv')] for r in (1,2,3)]
      x=[st.median(y) for y in zip(*v)]; print(c,m,h,b,f"median {st.median(x):.0f} mean {st.mean(x):.0f} p95 {sorted(x)[len(x)*95//100]:.0f}")
P
done
echo ALLDONE
