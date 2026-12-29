# 600 relevance queries, first 10, warm, one reader, the 0.4.1 code.
# full: 50,000 real Wikipedia documents; 1m: the same texts in passages of 300+ bytes.
# sift: as maintenance leaves it; sift1: after merge_all; tan: as Tantivy's own
# merges leave it; tan1: merged into one segment. One load per database.
. ~/.cargo/env; set -e; cd ~/s30
(cd relq && cargo build --release 2>&1 | tail -1); P=$PWD/relq/target/release/relq
own(){ m=0; while kill -0 $1 2>/dev/null; do r=$(awk '/RssAnon/{print $2}' /proc/$1/status 2>/dev/null); [ "${r:-0}" -gt $m ] && m=$r; sleep .1; done; echo "own memory peak $((m/1024)) MB"; }
echo "loading"; for c in full 1m; do mkdir -p d/$c o/$c
  n=50000; s=0; [ $c = 1m ] && n=1000000 && s=300
  for e in tan sift tan1 sift1; do echo "== $c $e"; $P load $e d/$c/$e $n ~/corpus.payload-bench $s & own $!; wait $! || exit 1; echo "disk $(du -sm d/$c/$e | cut -f1) MB, files $(ls d/$c/$e | wc -l)"; done
done
for c in full 1m; do for r in 1 2 3; do
  L="sift sift1 tan tan1"; [ $r = 2 ] && L="tan1 tan sift1 sift"
  for h in docs keys; do for e in $L; do
    case $e in sift*) k=sift; M="prefix word";; *) k=tan; M="both pfx";; esac
    for m in $M; do $P $k d/$c/$e $m $h 10 5 @$PWD/mq.tsv > o/$c/$e-$m-$h-$r.tsv; done
  done; done; echo "$c round $r $(date -u +%T)"
done; done
echo ALLDONE
