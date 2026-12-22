#!/usr/bin/env bash
# As reset.sh, for the Windows VM on Azure: the power is cut without a guest
# shutdown and turned on again. usage: reset-azure.sh OUT_DIR ROUNDS FIRST LIGHT
# Needs: GROUP VM VM_ID W WIP, function wssh (from the sourced ENV file).
set -u
. "$ENV"
out=$1; rounds=$2; first=$3; light=$4; exe=${EXE:-'C:\work\siftwake-validation.exe'}
mkdir -p "$out"; dir="C:\\work\\reset\\db$light"
boot() { timeout 25 ssh $W "bench@$WIP" 'powershell -NoProfile -Command "(Get-CimInstance Win32_OperatingSystem).LastBootUpTime.Ticks"' 2> /dev/null | tr -d '\r\n '; }
for ((i = first; i < first + rounds; i++)); do
  id=$(az vm show -g "$GROUP" -n "$VM" --query vmId -o tsv | tr -d '\r')
  [ "$id" = "$VM_ID" ] || { echo "not the test VM: $id"; exit 1; }
  [ $((i % 5)) = 0 ] && wssh "rmdir /s /q $dir $dir-backup & mkdir C:\\work\\reset" > /dev/null 2>&1
  acks="$out/acks-$light-$i.log"
  before=$(boot); [ -n "$before" ] || { echo "no boot time"; exit 1; }
  wssh "$exe writer $dir 3000 40 $light" > "$acks" 2> "$out/writer-$light-$i.err" &
  writer=$!
  sleep $((8 + (i * 7) % 23)).$((i * 37 % 10))
  date -u +%FT%TZ > "$out/reset-$light-$i.time"
  az vm stop -g "$GROUP" -n "$VM" --skip-shutdown --only-show-errors || exit 1
  kill $writer 2> /dev/null; wait $writer 2> /dev/null
  az vm start -g "$GROUP" -n "$VM" --only-show-errors || exit 1
  now=
  for _ in $(seq 40); do now=$(boot); [ -n "$now" ] && [ "$now" != "$before" ] && break; sleep 3; done
  [ -n "$now" ] && [ "$now" != "$before" ] || { echo "no new boot"; exit 1; }
  # 41 is Kernel-Power: the system came up without a clean shutdown.
  wssh 'powershell -NoProfile -Command "Get-WinEvent -FilterHashtable @{LogName=\"System\";Id=41} -MaxEvents 1 | Format-List TimeCreated,Id"' 2> /dev/null | tr -d '\r' > "$out/dirty-$light-$i.log"
  low=$(tr -d '\r' < "$acks" | grep '^a ' | tail -1 | cut -d' ' -f2)
  last=$(tail -1 "$acks" | tr -d '\r')
  wssh "rmdir /s /q C:\\work\\before" > /dev/null 2>&1
  wssh "robocopy $dir C:\\work\\before /e /njh /njs /nfl /ndl" > /dev/null 2>&1
  result=$(wssh "$exe verify $dir 3000 40 $light ${low:-0}" 2> /dev/null | tr -d '\r')
  echo "{\"round\":$i,\"light\":$light,\"last_line\":\"$last\",\"result\":${result:-null}}" | tee -a "$out/resets.jsonl"
  # On a failure the folder as found after the boot stays in C:\work\before.
  case "$result" in *PASS*) ;; *) exit 1 ;; esac
done
