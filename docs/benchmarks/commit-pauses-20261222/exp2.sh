set -u
S=~/suite/20261222-0849-e5ad201-worktree; W=~/work/exp; N=$S/new; L=~/exp/limit400
rm -rf $W/big; cp -r $W/base $W/big
$N commit $W/big siftwake 10000 10000 5 0 >/dev/null; $N commit $W/big siftwake 10000 1 5 0 >/dev/null; $N commit $W/big siftwake 10000 10000 5 0 >/dev/null
ls $W/big/*.fdb | wc -l
for v in new limit400 new limit400; do b=$N; [ $v = new ] || b=$L
 rm -rf $W/db; cp -r $W/big $W/db; sync
 strace -f -ttt -T -e trace=futex,openat,fsync,fdatasync,unlink,rename,pwrite64 -o $W/st.txt $b commit $W/db siftwake 10000 1 7 0 | grep -o '"ms":{[^}]*}' | sed "s/^/$v /"
 awk -f cls.awk $W/st.txt
done
