# mq.sh OUT ARMS...: every arm in turn, 3 times; ARM = sN (prof N) or tan
cd ~/rr; o=$1; shift; mkdir -p $o
for r in 1 2 3; do for m in prefix word substring; do for h in keys docs; do for a in "$@"; do
 if [ $a = tan ]; then [ $m = word ] && ../prof2/target/release/prof tan d/p-tan both $h 10 7 @$HOME/mq.tsv > $o/tan-any-$h-$r.tsv
 else n=7; [ $m = substring ] && n=3; ../prof${a#s}/target/release/prof sift d/p-sift $m $h 10 $n @$HOME/mq.tsv > $o/$a-$m-$h-$r.tsv; fi
done; done; done; done
for m in prefix word substring; do for a in "$@"; do [ $a = tan ] || ../prof${a#s}/target/release/prof sift d/p-sift $m keys 10 1 %$HOME/mq.tsv > $o/hits-$a-$m.txt; done; done
