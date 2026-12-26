# 600 real queries: two runs, one run, Tantivy's one segment; then memory and scale queries with one run of 1,000,000
cd ~/rr; P=~/prof4/target/release/prof; o=~/one/q; mkdir -p $o
for r in 1 2 3; do for m in prefix word; do for h in keys docs; do for a in two one tan; do case $a in
 tan) [ $m = word ] && ~/prof2/target/release/prof tan d/p-tan both $h 10 15 @$HOME/mq.tsv > $o/tan-any-$h-$r.tsv;;
 two) $P sift d/p-sift $m $h 10 15 @$HOME/mq.tsv > $o/two-$m-$h-$r.tsv;;
 one) $P sift ~/one/p1 $m $h 10 15 @$HOME/mq.tsv > $o/one-$m-$h-$r.tsv;; esac; done; done; done; done
for m in prefix word; do $P sift d/p-sift $m keys 10 1 %$HOME/mq.tsv > $o/hits-two-$m.txt; $P sift ~/one/p1 $m keys 10 1 %$HOME/mq.tsv > $o/hits-one-$m.txt; done
python3 ~/ana5.py $o two one tan
B=~/ram1m/src/tools/validation/target/release/siftwake-validation; for i in 1 2 3; do $B ram ~/one/m1 siftwake 1000000 > $o/ram-one-$i.json; done; ls -la ~/one/m1 | awk '{print $5,$9}' > $o/files.txt
