# 1 million passages of real Wikipedia text, relevance, first 10, warm cache.
. ~/.cargo/env; set -e; cd ~/s27; P=~/s27/relq/target/release/relq
for e in sift sift1 tan; do [ -d d/$e ] || $P load $e d/$e 1000000 ~/tr.payload 300; done | tee load.txt
for r in 1 2 3; do for h in docs keys; do
  for e in sift sift1; do for m in prefix word; do $P sift d/$e $m $h 10 5 @$HOME/mq.tsv > o/$e-$m-$h-$r.tsv; done; done
  for m in both pfx; do $P tan d/tan $m $h 10 5 @$HOME/mq.tsv > o/tan-$m-$h-$r.tsv; done
done; done
date > done
