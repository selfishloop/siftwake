# mq5.sh OUT ARMS...: as mq.sh, without substring
cd ~/rr; o=$1; shift; mkdir -p $o
for r in 1 2 3; do for m in prefix word; do for h in keys docs; do for a in "$@"; do
 if [ $a = tan ]; then [ $m = word ] && ../prof2/target/release/prof tan d/p-tan both $h 10 15 @$HOME/mq.tsv > $o/tan-any-$h-$r.tsv
 else ../prof${a#s}/target/release/prof sift d/p-sift $m $h 10 15 @$HOME/mq.tsv > $o/$a-$m-$h-$r.tsv; fi
done; done; done; done
for m in prefix word; do for a in "$@"; do [ $a = tan ] || ../prof${a#s}/target/release/prof sift d/p-sift $m keys 10 1 %$HOME/mq.tsv > $o/hits-$a-$m.txt; done; done
