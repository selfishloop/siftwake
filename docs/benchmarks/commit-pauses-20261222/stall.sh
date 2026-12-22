set -u
B=~/suite/20261222-0849-e5ad201-worktree/new; O=~/out/stall; rm -rf $O ~/work/stall; mkdir -p $O ~/work/stall; W=~/work/stall/db
$B load $W siftwake 10000 1000 1000 >/dev/null
for r in 1 2; do
 $B commit $W siftwake 10000 10000 5 0 > $O/big$r.json
 (while :; do echo "$(date +%s.%N) $(grep ' sda ' /proc/diskstats | awk '{print $10,$11,$13}') $(awk '/Dirty|Writeback:/{print $2}' /proc/meminfo | tr '\n' ' ')"; sleep 0.1; done > $O/disk$r.txt) & D=$!
 strace -f -ttt -T -y -e trace=fsync,fdatasync,rename,unlink,futex,openat,pwrite64,write -o $O/st$r.txt $B commit $W siftwake 10000 1 10 0 > $O/one$r.json
 kill $D
done
$B commit $W siftwake 10000 10000 5 0 > $O/big3.json
$B commit $W siftwake 10000 1 10 0 > $O/plain.json
