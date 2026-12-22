#!/usr/bin/env bash
# The standard validation on the Linux VM; run.sh starts it from the PC.
# usage: suite.sh RUN_DIR LEVEL...   levels: safety speed soak long
# RUN_DIR/src is the engine under test, RUN_DIR/base the earlier version (may
# be missing). Results: RUN_DIR/results; status.txt has one verdict per step.
set -u
run=$1; shift
here=$(cd "$(dirname "$0")" && pwd); r=$run/results; mkdir -p "$r" "$run/work"
[ -f ~/.cargo/env ] && . ~/.cargo/env
smoke=${SMOKE:-0}; failed=0
say() { echo "$(date -u +%T) $*" | tee -a "$r/status.txt"; }
verdict() { # NAME FILE: PASS needs a passing line and no failing one
  if [ -s "$2" ] && grep -q '"status":"PASS"' "$2" && ! grep -q '"status":"FAIL"' "$2"; then say "$1 PASS$(grep -q "\"NOT RUN\"" "$2" && echo " (a part NOT RUN)")"; else say "$1 FAIL"; return 1; fi
}
step() { # NAME harness arguments...
  local n=$1; shift
  "$new" "$@" > "$r/$n.jsonl" 2> "$r/$n.err"; verdict "$n" "$r/$n.jsonl"
}
stop() { say "FINISHED FAIL ($1)"; exit 1; }
build() { # SOURCE NAME: the harness of the version under test, on either engine
  [ "$1" = "$run/src" ] || { rm -rf "$1/tools/validation"; cp -r "$run/src/tools/validation" "$1/tools/"; }
  (cd "$1/tools/validation" && cargo build --release) > "$r/build-$2.log" 2>&1 &&
    cp "$1/tools/validation/target/release/siftwake-validation" "$run/$2" || return 1
  cp "$1/tools/validation/Cargo.lock" "$r/harness-$2.lock"
}
new=$run/new; old=-
if [ -z "${STUB:-}" ]; then
  build "$run/src" new || stop "build"
  if [ -d "$run/base" ]; then build "$run/base" old || stop "the base does not build with this harness"; old=$run/old; fi
else cp "$STUB" "$new"; fi
kills=104 fulls=135 small=10000 large=100000
[ $smoke = 1 ] && kills=8 fulls=10 small=1000 large=2000 && say "SMOKE: sizes too small to measure or to accept a change"
for level in "$@"; do
  say "== $level"
  case $level in
  safety)
    if [ -z "${STUB:-}" ]; then
      (cd "$run/src" && cargo clippy --workspace --all-targets -- -D warnings) > "$r/clippy.log" 2>&1 && say "clippy PASS" || { say "clippy FAIL"; failed=1; }
      (cd "$run/src" && cargo test --workspace --no-fail-fast) > "$r/tests.log" 2>&1; code=$?
      say "tests $([ $code = 0 ] && echo PASS || echo FAIL) $(grep -E '^test result' "$r/tests.log" | awk '{p+=$4;f+=$6}END{print p+0" passed "f+0" failed"}')"
      [ $code = 0 ] || failed=1
    fi
    # Only ever a disk that carries the marker is filled.
    full=${FULL_DISK:-/mnt/full}
    if [ ! -e "$full/SIFTWAKE-FULL-TEST" ] && [ -e /dev/disk/by-id/google-siftwake-full ]; then sudo mount /dev/disk/by-id/google-siftwake-full "$full"; fi
    ( bad=0
      if [ -e "$full/SIFTWAKE-FULL-TEST" ]; then
        step full-default full "$full" $fulls 0 || bad=1; step full-light full "$full" $fulls 1 || bad=1
      else say "full-disk NOT RUN (no marked disk at $full)"; bad=1; fi
      exit $bad ) & a=$!
    ( bad=0; step kill-default kill "$run/work/kd" $kills 0 || bad=1; step kill-light kill "$run/work/kl" $kills 1 || bad=1; exit $bad ) & b=$!
    ( bad=0; step correct-default correct "$run/work/c0" $small || bad=1
      SIFTWAKE_LIGHT=1 step correct-light correct "$run/work/c1" $small || bad=1; exit $bad ) & c=$!
    for p in $a $b $c; do wait $p || failed=1; done
    # Hours of measuring say nothing about an engine that fails here.
    [ $failed = 0 ] || stop safety ;;
  speed|soak|long)
    case $level in
      speed) phases="commit scale concurrent memory churn"; also="concurrent" ;;
      soak) phases="soak-fixed soak-grow"; also=$phases ;;
      long) phases="soak-2h soak-8h"; also="soak-2h" ;;
    esac
    OUT=$r/default WORK=$run/work bash "$here/bench.sh" "$new" "$old" $phases
    SIFTWAKE_LIGHT=1 OUT=$r/light WORK=$run/work bash "$here/bench.sh" "$new" - $also
    for p in $phases; do verdict "$p-default" "$r/default/$p.jsonl" || failed=1; done
    for p in $also; do verdict "$p-light" "$r/light/$p.jsonl" || failed=1; done
    if [ $level = speed ]; then
      step correct-large-default correct "$run/work/c2" $large || failed=1
      SIFTWAKE_LIGHT=1 step correct-large-light correct "$run/work/c3" $large || failed=1
    fi ;;
  *) stop "unknown level $level" ;;
  esac
done
rm -rf "$run/work"
[ $failed = 0 ] && say "FINISHED PASS" || stop "see above"
