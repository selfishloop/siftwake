# From the PC: azure.sh ENGINE_NAME. Starts the Windows VM, sends the working
# tree, builds, runs a short round and then the comparison, fetches both and
# turns the VM off. The binaries and databases stay on the VM.
set -euo pipefail; export MSYS_NO_PATHCONV=1
root=$(cd "$(dirname "$0")/../../.." && pwd); cd "$root"; D=${0%/*}; . tools/validation/local-azure.env; name=$1
[ "$(az vm show -g "$GROUP" -n "$VM" --query vmId -o tsv | tr -d '\r')" = "$VM_ID" ] || { echo "not the test VM"; exit 1; }
az vm start -g "$GROUP" -n "$VM" --only-show-errors
trap 'az vm deallocate -g "$GROUP" -n "$VM" --only-show-errors && echo "Windows VM off"' EXIT
for _ in $(seq 40); do wssh 'echo up' > /dev/null 2>&1 && break; sleep 5; done
wssh 'if exist C:\te rmdir /s /q C:\te & mkdir C:\te\src & mkdir C:\te\tan'
index=$(cygpath -m "$(mktemp)"); cp "$(git rev-parse --git-path index)" "$index"
GIT_INDEX_FILE=$index git add -u -- . ':!docs/benchmarks' 2> /dev/null
GIT_INDEX_FILE=$index git add -- src 2> /dev/null
tree=$(GIT_INDEX_FILE=$index git write-tree); rm -f "$index"; echo "tree $tree"
for d in src tan; do git -c core.autocrlf=false archive "$tree" -- . ':!docs/benchmarks' | wssh "tar xmf - -C C:/te/$d"; done
tar cf - -C "$D" run.ps1 azure.ps1 | wssh 'tar xf - -C C:/te'
on() { wssh "powershell -NoProfile -ExecutionPolicy Bypass -File C:\\te\\azure.ps1 $* -Engine $name" 2>&1 | tr -d '\r'; }
get() { mkdir -p "$D/$2"; wssh "tar cf - -C C:/te/$1 ." 2> /dev/null | tar xf - -C "$D/$2"; }
s=$(on -Smoke) || true; echo "$s"; get smoke smoke; echo "$s" | grep -q TEDONE || { echo "SMOKE FAILED"; exit 1; }
[ "${SMOKE_ONLY:-0}" = 1 ] && exit 0
s=$(on) || true; echo "$s"; get r .; echo "$s" | grep -q TEDONE || { echo "RUN FAILED"; exit 1; }
for m in prefix word; do node "$D/analyze.mjs" "$D/$m" > "$D/$m-summary.txt"; echo "== $m"; node "$D/table.mjs" "$D/$m-summary.txt"; done
