#!/usr/bin/env bash
# Forced VM resets during writes. Runs outside the VM: the acknowledged list
# is received and kept here. usage: reset.sh OUT_DIR ROUNDS FIRST LIGHT
# Needs: PROJECT ZONE VM VM_ID IP O, function vssh (from the sourced ENV file);
# BIN is the harness on the VM.
set -u
. "$ENV"
out=$1; rounds=$2; first=$3; light=$4
mkdir -p "$out"
dir="reset/db$light"; bin=${BIN:-'~/v2'}
for ((i = first; i < first + rounds; i++)); do
  id=$(gcloud compute instances describe "$VM" --project="$PROJECT" --zone="$ZONE" --format='value(id)' | tr -d '\r')
  [ "$id" = "$VM_ID" ] || { echo "not the test VM: $id"; exit 1; }
  # A new database every five rounds, so young and old ones are both cut.
  [ $((i % 5)) = 0 ] && vssh "rm -rf ~/$dir ~/$dir-backup; mkdir -p ~/reset; sync"
  acks="$out/acks-$light-$i.log"
  vssh "$bin writer ~/$dir 3000 40 $light" > "$acks" 2> "$out/writer-$light-$i.err" &
  writer=$!
  sleep $((6 + (i * 7) % 23)).$((i * 37 % 10))
  boot=$(vssh 'cat /proc/sys/kernel/random/boot_id')
  date -u +%FT%TZ > "$out/reset-$light-$i.time"
  gcloud compute instances reset "$VM" --project="$PROJECT" --zone="$ZONE" --quiet > /dev/null 2>&1 || exit 1
  # Until the machine is another boot the old writer may go on.
  for _ in $(seq 60); do
    now=$(timeout 15 ssh $O "bench@$IP" 'cat /proc/sys/kernel/random/boot_id' 2> /dev/null)
    [ -n "$now" ] && [ "$now" != "$boot" ] && break
    sleep 2
  done
  [ -n "$now" ] && [ "$now" != "$boot" ] || { echo "no new boot"; exit 1; }
  kill $writer 2> /dev/null; wait $writer 2> /dev/null
  low=$(grep '^a ' "$acks" | tail -1 | cut -d' ' -f2)
  last=$(tail -1 "$acks")
  vssh "sudo dmesg | grep -iE 'ext4|recovery|orphan' | head -5" > "$out/dmesg-$light-$i.log"
  result=$(vssh "cp -r ~/$dir ~/reset/before 2>/dev/null; $bin verify ~/$dir 3000 40 $light ${low:-0}; r=\$?; if [ \$r = 0 ]; then rm -rf ~/reset/before; else mv ~/reset/before ~/reset/failed-$light-$i; fi")
  echo "{\"round\":$i,\"light\":$light,\"last_line\":\"$last\",\"result\":$result}" | tee -a "$out/resets.jsonl"
  case "$result" in *PASS*) ;; *) exit 1 ;; esac
done
