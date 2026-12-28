# A merge of everything beside a writer and 8 threads that search without a pause, on 4 cores.
# One that does not end within 5 minutes is stopped ("exit stopped").
param([string]$Order = 'turn,normal,turn,normal,turn', [string]$Out = 'starve5')
$s = 'C:\suite'; $r = "$s\$Out"; if (Test-Path $r) { Remove-Item $r -Recurse -Force }; [void][IO.Directory]::CreateDirectory($r)
$env:SIFTWAKE_LIGHT = '0'; $i = 0
foreach ($k in $Order.Split(',')) {
  cmd /c "$s\$k.exe load $s\work\m siftwake 300000 > $r\load-$k-$i.txt 2>nul"
  $p = Start-Process "$s\$k.exe" -ArgumentList "merge $s\work\m 300000 8" -RedirectStandardOutput "$r\$k-$i.jsonl" -RedirectStandardError "$r\$k-$i.err" -PassThru -NoNewWindow
  $null = $p.Handle
  if ($p.WaitForExit(300000)) { $e = $p.ExitCode } else { $p.Kill(); $e = 'stopped' }
  "$((Get-Date).ToUniversalTime().ToString('HH:mm:ss')) $k-$i exit $e"; Get-Content "$r\$k-$i.jsonl" -Tail 1; $i++
}
