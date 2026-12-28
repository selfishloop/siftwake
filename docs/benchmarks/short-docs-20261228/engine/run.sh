# Old 0.4.0 against the compact/zstd documents: load, disk, search. One reader, warm.
. ~/.cargo/env; set -e; cd ~/s29
N=rn/target/release/relq; O=ro/target/release/relq
for c in 1m full; do mkdir -p d/$c o/$c; n=50000; s=0; [ $c = 1m ] && n=1000000 && s=300
 for r in 1 2; do L="old new"; [ $r = 2 ] && L="new old"; e=sift; [ $r = 2 ] && e=sift1
  for b in $L; do B=$O; [ $b = new ] && B=$N; echo "== $c $b $e"; /usr/bin/time -f "cpu %U+%S wall %e maxrss %M KB" $B load $e d/$c/$b-$e $n ~/tr.payload $s 2>&1
   echo "fdb $(cat d/$c/$b-$e/*.fdb | wc -c) all $(cat d/$c/$b-$e/* | wc -c)"; done; done; done
awk -F'\t' '{n=split($2,w," "); o=""; for(i=1;i<=n;i++) if(length(w[i])>=6) o=o (o?" ":"") substr(w[i],2,length(w[i])-2); if(o) print $1"\t"o}' mq.tsv > sub.tsv; wc -l sub.tsv
for c in 1m full; do for r in 1 2 3; do L="old new"; [ $r = 2 ] && L="new old"
 for b in $L; do B=$O; [ $b = new ] && B=$N; for e in sift sift1; do
  for h in docs keys; do for m in word prefix; do $B sift d/$c/$b-$e $m $h 10 5 @mq.tsv > o/$c/$b-$e-$m-$h-$r.tsv; done
  SORT=key $B sift d/$c/$b-$e substring $h 10 3 @sub.tsv > o/$c/$b-$e-substring-$h-$r.tsv; done; done; done; echo "$c $r $(date -u +%T)"; done
 for b in old new; do B=$O; [ $b = new ] && B=$N; for m in word prefix; do $B sift d/$c/$b-sift1 $m keys 10 1 %mq.tsv | md5sum; done; SORT=key $B sift d/$c/$b-sift1 substring keys 10 1 %sub.tsv | md5sum; done; done
echo ALLDONE
