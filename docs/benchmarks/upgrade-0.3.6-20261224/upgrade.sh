cd ~/suite/*1414*vm2; W=~/upg; mkdir -p $W; 
one(){ # light stop kill
 d=$W/$1-$2-$3; low=$2
 if [ $3 = 1 ]; then ./old writer $d 3000 40 $1 0 > $d.log & p=$!; sleep $2; kill -9 $p; wait $p 2>/dev/null; low=$(awk '$1=="a"{n=$2}END{print n}' $d.log); else ./old writer $d 3000 40 $1 $2 >/dev/null; fi
 local l; for l in 0 1; do rm -rf $d-c; cp -r $d $d-c
  a=$(./new verify $d-c 3000 40 $l $low 2>&1 | tail -1 | cut -c1-160)
  ./new writer $d-c 3000 40 $l $((low+60)) >/dev/null 2>$d.e || a="$a WRITERFAIL $(tail -1 $d.e)"
  b=$(./new verify $d-c 3000 40 $l $((low+60)) 2>&1 | tail -1 | cut -c1-160)
  echo "old_light=$1 stop=$2 kill=$3 new_light=$l | $a | $b"; done; rm -rf $d $d-c $d-c-backup $d-backup; }
{ for l in 0; do for s in 5 23 52 118 240; do one $l $s 0; done; for t in 1 2 3.3 4.7 6; do one $l $t 1; done; done; } > $W/out0.txt 2>&1
echo DONE >> $W/out0.txt
