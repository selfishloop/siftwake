# Where the longest commits of a load of 1,000,000 synthetic documents wait. -Order names the
# programs in turn; disk counters of every second lie beside each result.
param([string]$Order = 'new,base,new', [string]$Out = 'long')
$s = 'C:\suite'; $r = "$s\$Out"; if (Test-Path $r) { Remove-Item $r -Recurse -Force }; [void][IO.Directory]::CreateDirectory($r)
$quiet = 0; $waited = 0
while ($quiet -lt 6 -and $waited -lt 60) {
  $io = (Get-Counter '\PhysicalDisk(_Total)\Disk Write Bytes/sec' -SampleInterval 5 -MaxSamples 6 | ForEach-Object { $_.CounterSamples[0].CookedValue } | Measure-Object -Average).Average
  $update = @(Get-Process TiWorker -ErrorAction SilentlyContinue).Count
  if ($io -lt 1MB -and $update -eq 0) { $quiet++ } else { $quiet = 0 }; $waited++
}
"quiet after $waited half minutes: $($quiet -ge 6)"
$env:SIFTWAKE_LIGHT = '0'; $i = 0
foreach ($k in $Order -split ',') {
  $c = Start-Process typeperf -ArgumentList '"\PhysicalDisk(_Total)\Disk Write Bytes/sec" "\PhysicalDisk(_Total)\Current Disk Queue Length" "\PhysicalDisk(_Total)\Avg. Disk sec/Write" "\Memory\Modified Page List Bytes" "\Cache\Lazy Write Pages/sec" "\Processor(_Total)\% Processor Time" "\Process(MsMpEng)\% Processor Time" "\Process(prio)\IO Write Bytes/sec" "\Memory\Available MBytes" -si 1' -PassThru -WindowStyle Hidden -RedirectStandardOutput "$r\$k-$i.disk.txt"
  "$((Get-Date).ToUniversalTime().ToString('HH:mm:ss')) $k-$i"
  cmd /c "$s\$k.exe load $s\work\m siftwake 1000000 2> $r\$k-$i.steps.txt > $r\$k-$i.jsonl"
  Stop-Process -Id $c.Id -Force; Get-Content "$r\$k-$i.jsonl"; $i++
}
Remove-Item "$s\work" -Recurse -Force -ErrorAction SilentlyContinue
