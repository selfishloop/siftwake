# As run-1m.sh with the changed engine; Tantivy also as its own merges left it.
cd ~/s27; P=relq/target/release/relq; mkdir -p o2; ls d/tan | wc -l
for r in 1 2 3; do for h in docs keys; do
  for e in sift sift1; do for m in prefix word; do $P sift d/$e $m $h 10 5 @$HOME/mq.tsv > o2/$e-$m-$h-$r.tsv; done; done
  for e in tan tan1; do for m in both pfx; do $P tan d/$e $m $h 10 5 @$HOME/mq.tsv > o2/$e-$m-$h-$r.tsv; done; done
done; done; date > done2
