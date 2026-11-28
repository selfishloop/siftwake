param([Parameter(Mandatory)] [string[]] $Arms, [Parameter(Mandatory)] [string] $Out, [int] $Rounds = 3)
# Arms: name=path.exe ; seed-only A/B, alternating, one slot reset per seed.
$ErrorActionPreference = 'Stop'
$root = 'C:\Users\Serkan\Documents\ChatGPT\fdb'
$slot = Join-Path $root 'data\benchmark-work\fdb\large-comparison'
$env:FDB_BENCH_CORPUS_PATH = 'D:\frunner-corpus\trwiki-100k-cap200k\corpus.payload-bench'
$env:FDB_BENCH_CORPUS_INDEX = Join-Path $root 'docs/benchmarks/trwiki-cap200k-20261029-v3-catalog.json'
$env:FDB_SCALE_DOCUMENTS = '50000'; $env:FDB_BENCH_ORIGINAL_BODIES = '1'; $env:BENCH_MATCH = 'prefix'
Remove-Item Env:BENCH_LARGE -ErrorAction SilentlyContinue
[void][IO.Directory]::CreateDirectory($Out)
function Clear-Slot { if (Test-Path -LiteralPath $slot) { foreach ($f in Get-ChildItem -Force -LiteralPath $slot) { if ($f.PSIsContainer) { throw "subdir $($f.FullName)" }; Remove-Item -LiteralPath $f.FullName -Force } } else { [void][IO.Directory]::CreateDirectory($slot) } }
for ($r = 0; $r -lt $Rounds; $r++) {
  $order = if ($r % 2 -eq 0) { $Arms } else { $Arms[($Arms.Count - 1)..0] }
  foreach ($a in $order) {
    $name, $exe = $a -split '=', 2
    Clear-Slot
    $o = Join-Path $Out "$r-$name.jsonl"
    $p = Start-Process -FilePath $exe -ArgumentList @('fdb', 'seed', ('"' + $slot + '"')) -WorkingDirectory $root -PassThru -WindowStyle Hidden -RedirectStandardOutput $o -RedirectStandardError "$o.stderr"
    $p.WaitForExit(); if ($p.ExitCode -ne 0) { throw "$name exit $($p.ExitCode)" }
    Write-Output "$(Get-Date -Format o) $r $name done"
  }
}
Clear-Slot; Remove-Item -LiteralPath $slot
