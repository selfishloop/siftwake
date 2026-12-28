# 1,000,000 synthetic documents: this engine and beta 3 in turn, base new new base base new.
$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"
$s = 'C:\suite'; $r = "$s\load"; if (Test-Path $r) { Remove-Item $r -Recurse -Force }; [void][IO.Directory]::CreateDirectory($r)
# Not beside an update or its work after a start: 3 quiet minutes in a row first.
$quiet = 0; $waited = 0
while ($quiet -lt 6 -and $waited -lt 60) {
  $io = (Get-Counter '\PhysicalDisk(_Total)\Disk Write Bytes/sec' -SampleInterval 5 -MaxSamples 6 | ForEach-Object { $_.CounterSamples[0].CookedValue } | Measure-Object -Average).Average
  $busy = @(Get-Process TiWorker, TrustedInstaller, MsMpEng -ErrorAction SilentlyContinue | ForEach-Object { "$($_.Name) $([int]$_.CPU)" }) -join ', '
  if ($io -lt 1MB -and $busy -notmatch 'TiWorker') { $quiet++ } else { $quiet = 0 }; $waited++
  "$((Get-Date).ToUniversalTime().ToString('HH:mm:ss')) wrote $([int]($io / 1KB)) KB/s; $busy"
}
"quiet after $waited half minutes: $($quiet -ge 6)"; $from = Get-Date
$env:SIFTWAKE_LIGHT = '0'; $i = 0
foreach ($k in 'base', 'new', 'new', 'base', 'base', 'new') {
  & "$s\$k.exe" load "$s\work\m" siftwake 1000000 2> "$r\$k-$i.err" | Out-File "$r\$k-$i.jsonl" -Encoding ascii
  "$((Get-Date).ToUniversalTime().ToString('HH:mm:ss')) $k-$i"; Get-Content "$r\$k-$i.jsonl"; $i++
}
Remove-Item "$s\work" -Recurse -Force -ErrorAction SilentlyContinue
"--- update events during the runs"
Get-WinEvent -FilterHashtable @{LogName = 'System'; StartTime = $from} -ErrorAction SilentlyContinue | Sort-Object TimeCreated | ForEach-Object { $m = ($_.Message -split "`n")[0]; "$($_.TimeCreated.ToUniversalTime().ToString('HH:mm:ss')) $($_.Id) $($m.Substring(0, [Math]::Min(120, $m.Length)))" }
