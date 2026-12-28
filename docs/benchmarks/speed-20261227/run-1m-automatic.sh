cd ~/s27; P=relq/target/release/relq; mkdir -p d o3
own(){ m=0; while kill -0 $1 2>/dev/null; do r=$(awk '/RssAnon/{print $2}' /proc/$1/status 2>/dev/null); [ "${r:-0}" -gt $m ] && m=$r; sleep .1; done; echo "own memory peak $((m/1024)) MB"; }
for i in 1 2; do for e in sift0 sift; do rm -rf d/$e; $P load $e d/$e 1000000 ~/tr.payload 300 & own $!; done; done > o3/load.txt 2>&1
rm -rf d/sift1; $P load sift1 d/sift1 1000000 ~/tr.payload 300 >> o3/load.txt 2>&1
for r in 1 2 3; do for h in docs keys; do for e in sift0 sift sift1; do for m in prefix word; do $P sift d/$e $m $h 10 5 @$HOME/mq.tsv > o3/$e-$m-$h-$r.tsv; done; done; done; done
date > done3
