cd ~/t; mkdir -p ab
one() { ./$1-target/release/siftwake-validation load ab/db siftwake $2 1000 $3 > ab/$1-$2-$3-$4.json 2> ab/$1-$2-$3-$4.err; rm -r ab/db; sync; }
for r in 1 2 3; do o="old new"; [ $r = 2 ] && o="new old"; for v in $o; do one $v 100000 1000 $r; one $v 100000 100 $r; one $v 300000 1000 $r; done; done; echo DONE
