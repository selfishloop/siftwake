#!/usr/bin/env bash
# Controls the standard validation from the PC; see README.md.
#   run.sh start REF BASE LEVEL...   uploads two versions and starts suite.sh
#   run.sh status RUN                its verdicts so far
#   run.sh resets RUN ROUNDS         forced VM resets, both WAL modes, from here
#   run.sh windows REF BASE          everything for Windows, on the Azure VM
#   run.sh fetch RUN                 results to docs/benchmarks/suite/RUN, checked
# REF is a commit, or WORKTREE for the files as they are; BASE may be "-".
# The machine is described in $ENV (default local.env beside this file).
set -eu
here=$(cd "$(dirname "$0")" && pwd); root=$(cd "$here/../.." && pwd)
export ENV=${ENV:-$here/local.env}; . "$ENV"
pack() { # REF
  cd "$root"
  if [ "$1" = WORKTREE ]; then
    # Through a temporary index, so that line endings are those of a commit.
    local index; index=$(mktemp); cp "$(git rev-parse --git-path index)" "$index"
    GIT_INDEX_FILE=$index git add -u -- . ':!docs/benchmarks' 2> /dev/null
    GIT_INDEX_FILE=$index git add -- src tests capi examples tools/validation 2> /dev/null
    git -c core.autocrlf=false archive "$(GIT_INDEX_FILE=$index git write-tree)" -- . ':!docs/benchmarks'; rm -f "$index"
  else git -c core.autocrlf=false archive "$1" -- . ':!docs/benchmarks'; fi
}
name() { [ "$1" = WORKTREE ] && echo "$(git -C "$root" rev-parse --short HEAD)-worktree" || git -C "$root" rev-parse --short "$1"; }
cmd=$1; shift
case $cmd in
start)
  ref=$1 base=$2; shift 2
  busy=$(vssh "pgrep -af '[b]ench[0-9]*\.sh|[s]uite\.sh|[n]ight[0-9]*\.sh' || true")
  [ -z "$busy" ] || { echo "the machine is measuring:"; echo "$busy"; exit 1; }
  run=$(date -u +%Y%m%d-%H%M)-$(name "$ref"); d="suite/$run"
  vssh "mkdir -p $d/src $d/results"
  pack "$ref" | vssh "tar x -C $d/src"
  [ "$base" = - ] || { vssh "mkdir $d/base"; pack "$base" | vssh "tar x -C $d/base"; }
  printf 'engine %s\nbase %s\nlevels %s\nsmoke %s\n' "$(name "$ref")" "$([ "$base" = - ] && echo none || name "$base")" "$*" "${SMOKE:-0}" | vssh "cat > $d/results/what.txt"
  # New files must be newer than anything built before.
  vssh "find $d -type f -exec touch {} +; cd ~; SMOKE=${SMOKE:-0} nohup setsid bash $d/src/tools/validation/suite.sh ~/$d $* > $d/results/suite.log 2>&1 < /dev/null &"
  echo "$run" ;;
status) vssh "cat suite/$1/results/what.txt suite/$1/results/status.txt; tail -qn1 suite/$1/results/*/progress.log 2>/dev/null || true" ;;
resets)
  out=$root/docs/benchmarks/suite/$1/resets; from=0
  for light in 0 1; do BIN="~/suite/$1/new" bash "$here/reset.sh" "$out" "$2" $from $light; done
  echo "resets $(grep -c '"status":"PASS"' "$out/resets.jsonl") of $((2 * $2)) PASS" ;;
windows)
  export ENV=$here/local-azure.env; . "$ENV"; ref=$1 base=$2
  run=$(date -u +%Y%m%d-%H%M)-$(name "$ref")-windows; out=$root/docs/benchmarks/suite/$run; mkdir -p "$out"
  [ "$(az vm show -g "$GROUP" -n "$VM" --query vmId -o tsv | tr -d '\r')" = "$VM_ID" ] || { echo "not the test VM"; exit 1; }
  az vm start -g "$GROUP" -n "$VM" --only-show-errors
  printf 'engine %s\nbase %s\nsmoke %s\n' "$(name "$ref")" "$(name "$base")" "${SMOKE:-0}" > "$out/what.txt"
  # Whatever happens, the machine does not stay on.
  trap 'az vm deallocate -g "$GROUP" -n "$VM" --only-show-errors && echo "Windows VM off"' EXIT
  for _ in $(seq 30); do wssh 'echo up' > /dev/null 2>&1 && break; sleep 5; done
  for side in "src $ref" "base $base"; do set -- $side
    wssh "rmdir /s /q C:\\suite\\$1 2>nul & mkdir C:\\suite\\$1"
    pack "$2" | wssh "tar xf - -C C:/suite/$1"
  done
  wssh "powershell -NoProfile -ExecutionPolicy Bypass -File C:\\suite\\src\\tools\\validation\\windows.ps1 -Smoke ${SMOKE:-0}" 2>&1 | tr -d '\r' | tee "$out/status.txt"
  wssh 'tar cf - -C C:/suite results' 2> /dev/null | tar x -C "$out" --strip-components=1
  grep -q '^FINISHED PASS' "$out/status.txt" || exit 1
  n=5; [ "${SMOKE:-0}" = 1 ] && n=1
  export EXE='C:\suite\new.exe'
  bash "$here/reset-azure.sh" "$out/resets" $n 0 0; bash "$here/reset-azure.sh" "$out/resets" $n 0 1
  echo "resets $(grep -c '"status":"PASS"' "$out/resets/resets.jsonl") of $((2 * n)) PASS" | tee -a "$out/status.txt" ;;
fetch)
  out=$root/docs/benchmarks/suite/$1; mkdir -p "$out"
  vssh "cd suite/$1/results && find . -type f ! -name SHA256SUMS -exec sha256sum {} + > SHA256SUMS && tar cz ." | tar xz -C "$out"
  (cd "$out" && sha256sum -c --quiet SHA256SUMS) && echo "$out: complete, checksums match"
  if [ -n "${BUCKET:-}" ]; then gcloud storage cp -r "$out" "$BUCKET/suite/" --project="$PROJECT" --quiet > /dev/null && echo "copied to the bucket"; fi
  tail -n1 "$out/status.txt" ;;
*) echo "unknown command $cmd"; exit 2 ;;
esac
