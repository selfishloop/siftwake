#!/usr/bin/env bash
# Measurements, one at a time on an otherwise idle machine.
# usage: bench.sh NEW_BINARY OLD_BINARY PHASE...   results: $OUT/PHASE.jsonl
# OLD_BINARY "-" leaves the earlier version out. SMOKE=1 runs every step small,
# to try the scripts, not to measure. SIFTWAKE_LIGHT=1: the light WAL layer.
set -u
new=$1; old=$2; shift 2
out=${OUT:-$HOME/out/perf}; w=${WORK:-$HOME/work}/bench; mkdir -p "$out" "$w"
if [ "${SMOKE:-0}" = 1 ]; then
  base=2000 reps="1 2" batches="1 100" secs=1 sizes="2000" mid=2000 readers="1 4" read_s=2
  churn_n=2000 rounds=1 mem_s=15 soak_n=2000 half=20 two=20 eight=20 two_n=2000
else
  base=10000 reps="1 2 3 4" batches="1 10 100 1000 10000" secs=6 sizes="10000 100000 500000 1000000"
  mid=100000 readers="1 2 4 8 16 32 64" read_s=10 churn_n=1000000 rounds=3 mem_s=240
  soak_n=100000 half=1800 two=7200 eight=28800 two_n=200000
fi
one() { # PHASE LABEL command...: a failure is recorded, not skipped
  local phase=$1 label=$2; shift 2
  local line; line=$("$@" 2>> "$out/$phase.err" | while read -r l; do echo "{\"label\":\"$label\",\"data\":$l}"; done)
  [ -n "$line" ] || line="{\"label\":\"$label\",\"data\":{\"status\":\"FAIL\",\"error\":\"no output\"}}"
  echo "$line" >> "$out/$phase.jsonl"
}
arm() { # ENGINE: sets bin, name, light
  bin=$new name=siftwake light=0
  case $1 in old) bin=$old ;; light) light=1 ;; sqlite|tantivy) name=$1 ;; esac
}
{ date -u +%FT%TZ; uname -r; nproc; lscpu | grep 'Model name'; free -m | grep Mem; "$new" x 2>&1 | head -1; sha256sum "$new"; [ "$old" = - ] || sha256sum "$old"; } > "$out/machine-$(nproc).txt"
for phase in "$@"; do
  echo "$(date -u +%T) $phase" >> "$out/progress.log"
  case $phase in
  commit)
    engines="new light old sqlite tantivy"; [ "$old" = - ] && engines="new light sqlite tantivy"
    back=$(echo "$engines" | tr ' ' '\n' | tac | tr '\n' ' ')
    for e in $engines; do
      [ $e = light ] && continue
      arm $e; $bin load "$w/c-$e" $name $base 1000 1000 > /dev/null
    done
    cp -r "$w/c-new" "$w/c-light"
    for rep in $reps; do
      order=$engines; [ $((rep % 2)) = 0 ] && order=$back
      for batch in $batches; do for e in $order; do
        arm $e; one commit "$e/$rep" "$bin" commit "$w/c-$e" $name $base $batch $secs $light
      done; done
    done
    # Syncs per commit, counted apart from the timing.
    command -v strace > /dev/null && for e in $engines; do
      arm $e; strace -f -c -e trace=fsync,fdatasync,sync_file_range,rename,openat,write,pwrite64,unlink \
        -o "$out/strace-$e.txt" "$bin" commit "$w/c-$e" $name $base 10 5 $light > "$out/strace-$e.json" 2>&1
    done
    rm -rf "$w"/c-* ;;
  scale)
    for n in $sizes; do
      order="siftwake tantivy sqlite"; [ $n = 100000 ] || [ $n = 1000000 ] && order="sqlite tantivy siftwake"
      # The earlier version beside it once, for a before/after of one session.
      [ $n = $mid ] && [ "$old" != - ] && order="$order old"
      for e in $order; do
        arm $e
        one scale $e "$bin" load "$w/s" $name $n 1000 1000
        one scale $e "$bin" search "$w/s" $name $n 200
      done
    done
    for e in siftwake sqlite tantivy; do
      one scale mixed-$e "$new" load "$w/s" $e $mid 0 1000
      one scale mixed-$e "$new" search "$w/s" $e $mid 200
    done
    one scale trigram "$new" load "$w/s" sqlite-trigram $mid 1000 1000
    one scale trigram "$new" search "$w/s" sqlite-trigram $mid 200
    rm -rf "$w/s" ;;
  concurrent)
    "$new" load "$w/r" siftwake $mid 1000 1000 > /dev/null
    for writer in 0 1; do for r in $readers; do
      one concurrent "$(nproc)cpu" "$new" concurrent "$w/r" $mid $r $read_s $writer
    done; done
    rm -rf "$w/r" ;;
  churn) one churn churn "$new" churn "$w/ch" $churn_n $rounds; rm -rf "$w/ch" ;;
  memory)
    for v in glibc MALLOC_ARENA_MAX=1 MALLOC_ARENA_MAX=2 MALLOC_ARENA_MAX=4 MALLOC_ARENA_MAX=8 \
      LD_PRELOAD=/usr/lib/x86_64-linux-gnu/libjemalloc.so.2 LD_PRELOAD=/usr/lib/x86_64-linux-gnu/libmimalloc.so.2; do
      e=$v; [ $v = glibc ] && e=NONE=1
      # The loader only warns about a missing library, and glibc would run.
      case $v in LD_PRELOAD=*) [ -e "${v#*=}" ] || { echo "{\"label\":\"${v##*/}\",\"data\":{\"status\":\"NOT RUN\",\"error\":\"not installed\"}}" >> "$out/memory.jsonl"; continue; } ;; esac
      one memory "${v##*/}" env "$e" "$new" soak "$w/m" $soak_n $mem_s 0 1
    done
    rm -rf "$w/m" ;;
  soak-fixed) one soak-fixed fixed "$new" soak "$w/so" $soak_n $half 0 1 ;;
  soak-grow) one soak-grow grow "$new" soak "$w/so" $soak_n $half 1 1 ;;
  soak-read) one soak-read read "$new" soak "$w/so" $soak_n $half 0 0 ;;
  soak-2h) one soak-2h mixed "$new" soak "$w/so" $two_n $two 1 1 ;;
  soak-8h) one soak-8h mixed "$new" soak "$w/so" $two_n $eight 0 1 ;;
  *) echo "unknown phase $phase" >&2; exit 2 ;;
  esac
done
echo "$(date -u +%T) finished" >> "$out/progress.log"
