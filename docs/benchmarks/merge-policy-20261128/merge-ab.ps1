param([string] $Out, [int] $Rounds = 2, [string] $Configs = 'f4c64,f8c64,f4c128,f8c128')
$ErrorActionPreference = 'Stop'
$sp = Split-Path -Parent $MyInvocation.MyCommand.Path
$list = @($Configs -split ",")
[void][IO.Directory]::CreateDirectory($Out)
for ($r = 0; $r -lt $Rounds; $r++) {
  $order = if ($r % 2 -eq 0) { $list } else { $list[($list.Count - 1)..0] }
  foreach ($c in $order) {
    if ($c -notmatch '^f(\d+)c(\d+)$') { throw $c }
    $env:FDB_MERGE_FANOUT = $Matches[1]; $env:FDB_MERGE_CAP_MB = $Matches[2]
    & "$sp\probe.ps1" -Binary "$sp\knob.exe" -Out (Join-Path $Out "$r-$c.jsonl") -Reps 20 -Seed
    Write-Output "$(Get-Date -Format o) $r $c"
  }
}
Remove-Item Env:FDB_MERGE_FANOUT, Env:FDB_MERGE_CAP_MB
$slot = 'C:\Users\Serkan\Documents\ChatGPT\fdb\data\benchmark-work\fdb\large-comparison'
Get-ChildItem -Force -LiteralPath $slot | Remove-Item -Force; Remove-Item -LiteralPath $slot
