#!/usr/bin/env bash
# Measurements, one at a time on an otherwise idle machine.
# usage: bench.sh NEW_BINARY OLD_BINARY PHASE...   results: ~/out/perf/PHASE.jsonl
set -u
new=$1; old=$2; shift 2
out=~/out/perf; w=~/work/bench; mkdir -p "$out" "$w"
one() { # PHASE LABEL command...: a failure is recorded, not skipped
  local phase=$1 label=$2; shift 2
  local line; line=$("$@" 2>> "$out/$phase.err" | while read -r l; do echo "{\"label\":\"$label\",\"data\":$l}"; done)
  [ -n "$line" ] || line="{\"label\":\"$label\",\"data\":{\"status\":\"FAIL\",\"error\":\"no output\"}}"
  echo "$line" >> "$out/$phase.jsonl"
}
info() { { date -u +%FT%TZ; uname -r; nproc; lscpu | grep 'Model name'; free -m | grep Mem; "$1" x 2>&1 | head -1; sha256sum "$1"; } > "$out/machine-$(nproc).txt"; }
info "$new"
for phase in "$@"; do
  echo "$(date -u +%T) $phase" >> "$out/progress.log"
  case $phase in
  commit)
    for e in new old sqlite tantivy; do
      bin=$new; [ $e = old ] && bin=$old; name=siftwake; case $e in sqlite|tantivy) name=$e ;; esac
      $bin load "$w/c-$e" $name 10000 1000 1000 > /dev/null
    done
    cp -r "$w/c-new" "$w/c-light"
    for rep in 1 2 3 4; do
      order="new light old sqlite tantivy"; [ $((rep % 2)) = 0 ] && order="tantivy sqlite old light new"
      for batch in 1 10 100 1000 10000; do for e in $order; do
        bin=$new; [ $e = old ] && bin=$old; name=siftwake; case $e in sqlite|tantivy) name=$e ;; esac
        light=0; [ $e = light ] && light=1
        one commit "$e/$rep" "$bin" commit "$w/c-$e" $name 10000 $batch 6 $light
      done; done
    done
    # Syncs per commit, counted apart from the timing.
    for e in new light old sqlite tantivy; do
      bin=$new; [ $e = old ] && bin=$old; name=siftwake; case $e in sqlite|tantivy) name=$e ;; esac
      light=0; [ $e = light ] && light=1
      strace -f -c -e trace=fsync,fdatasync,sync_file_range,rename,openat,write,pwrite64,unlink \
        -o "$out/strace-$e.txt" "$bin" commit "$w/c-$e" $name 10000 10 5 $light > "$out/strace-$e.json" 2>&1
    done
    rm -rf "$w"/c-* ;;
  scale)
    for n in 10000 100000 500000 1000000; do
      order="siftwake tantivy sqlite"; [ $n = 100000 ] || [ $n = 1000000 ] && order="sqlite tantivy siftwake"
      for e in $order; do
        one scale $e "$new" load "$w/s" $e $n 1000 1000
        one scale $e "$new" search "$w/s" $e $n 200
      done
    done
    one scale mixed-siftwake "$new" load "$w/s" siftwake 100000 0 1000
    one scale mixed-siftwake "$new" search "$w/s" siftwake 100000 200
    one scale mixed-sqlite "$new" load "$w/s" sqlite 100000 0 1000
    one scale mixed-sqlite "$new" search "$w/s" sqlite 100000 200
    one scale mixed-tantivy "$new" load "$w/s" tantivy 100000 0 1000
    one scale mixed-tantivy "$new" search "$w/s" tantivy 100000 200
    one scale trigram "$new" load "$w/s" sqlite-trigram 100000 1000 1000
    one scale trigram "$new" search "$w/s" sqlite-trigram 100000 200
    rm -rf "$w/s" ;;
  concurrent)
    "$new" load "$w/r" siftwake 100000 1000 1000 > /dev/null
    for writer in 0 1; do for r in 1 2 4 8 16 32 64; do
      one concurrent "$(nproc)cpu" "$new" concurrent "$w/r" 100000 $r 10 $writer
    done; done
    rm -rf "$w/r" ;;
  churn) one churn churn "$new" churn "$w/ch" 1000000 3; rm -rf "$w/ch" ;;
  memory)
    for v in glibc MALLOC_ARENA_MAX=1 MALLOC_ARENA_MAX=2 MALLOC_ARENA_MAX=4 MALLOC_ARENA_MAX=8 \
      LD_PRELOAD=/usr/lib/x86_64-linux-gnu/libjemalloc.so.2 LD_PRELOAD=/usr/lib/x86_64-linux-gnu/libmimalloc.so.2; do
      e=$v; [ $v = glibc ] && e=NONE=1
      one memory "${v##*/}" env "$e" "$new" soak "$w/m" 100000 240 0 1
    done
    rm -rf "$w/m" ;;
  soak-fixed) one soak-fixed fixed "$new" soak "$w/so" 100000 1800 0 1 ;;
  soak-grow) one soak-grow grow "$new" soak "$w/so" 100000 1800 1 1 ;;
  soak-read) one soak-read read "$new" soak "$w/so" 100000 1800 0 0 ;;
  soak-2h) one soak-2h mixed "$new" soak "$w/so" 200000 7200 1 1 ;;
  soak-8h) one soak-8h mixed "$new" soak "$w/so" 200000 28800 0 1 ;;
  esac
done
echo "$(date -u +%T) finished" >> "$out/progress.log"
