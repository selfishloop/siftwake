# mi.sh ORDER...: fixed load, default mode, 10 minutes each, allocator figures beside
export SIFTWAKE_LIGHT=0; R=~/suite/20261226-0024-30272079; mkdir -p mi; rm -rf mi/*; n=0
gcc -O2 -shared -fPIC -o mi/mi.so mi.c -lpthread || exit 1
for v in $*; do rm -rf mi/db; sync; sleep 5
  MI_OUT=mi/$n-$v.heap LD_PRELOAD=$PWD/mi/mi.so $R/$v soak mi/db 100000 600 0 1 > mi/$n-$v.jsonl 2> mi/$n-$v.err; n=$((n+1)); done
rm -rf mi/db; echo done > mi/done
