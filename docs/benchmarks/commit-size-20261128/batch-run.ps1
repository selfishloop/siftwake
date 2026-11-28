param([Parameter(Mandatory)] [string] $Out, [Parameter(Mandatory)] [string[]] $Cases, [int] $Rounds = 1, [switch] $Probe)
# Case: arm:batch:allowanceMiB, e.g. fdb:2000:16 or tantivy:2000:0
$ErrorActionPreference = 'Stop'
$root = 'C:\Users\Serkan\Documents\ChatGPT\fdb'
$exe = Join-Path (Split-Path -Parent $MyInvocation.MyCommand.Path) 'batch.exe'
$slots = @{ fdb = Join-Path $root 'data\benchmark-work\fdb\large-comparison'; tantivy = Join-Path $root 'data\benchmark-work\tantivy' }
$env:FDB_BENCH_CORPUS_PATH = 'D:\frunner-corpus\trwiki-100k-cap200k\corpus.payload-bench'
$env:FDB_BENCH_CORPUS_INDEX = Join-Path $root 'docs/benchmarks/trwiki-cap200k-20261029-v3-catalog.json'
$env:FDB_SCALE_DOCUMENTS = '50000'; $env:FDB_BENCH_ORIGINAL_BODIES = '1'; $env:BENCH_MATCH = 'prefix'
Remove-Item Env:BENCH_LARGE -ErrorAction SilentlyContinue
[void][IO.Directory]::CreateDirectory($Out)
function Clear-Slot($s) { if (Test-Path -LiteralPath $s) { foreach ($f in Get-ChildItem -Force -LiteralPath $s) { if ($f.PSIsContainer) { throw "subdir $($f.FullName)" }; Remove-Item -LiteralPath $f.FullName -Force } } else { [void][IO.Directory]::CreateDirectory($s) } }
function Step($arm, $mode, [string[]] $extra, $out) {
  $p = Start-Process -FilePath $exe -ArgumentList (@($arm, $mode, ('"' + $slots[$arm] + '"')) + $extra) -WorkingDirectory $root -PassThru -WindowStyle Hidden -RedirectStandardOutput $out -RedirectStandardError "$out.stderr"
  $p.WaitForExit(); return $p.ExitCode
}
for ($r = 0; $r -lt $Rounds; $r++) {
  $order = if ($r % 2 -eq 0) { $Cases } else { $Cases[($Cases.Count - 1)..0] }
  foreach ($c in $order) {
    $arm, $batch, $allow = $c -split ':'
    $env:BENCH_BATCH = $batch
    if ([int]$allow -gt 0) { $env:FDB_INDEX_ALLOWANCE_MB = $allow } else { Remove-Item Env:FDB_INDEX_ALLOWANCE_MB -ErrorAction SilentlyContinue }
    $name = "$r-$arm-b$batch-a$allow"
    Clear-Slot $slots[$arm]
    $code = Step $arm seed @() (Join-Path $Out "$name.seed.jsonl")
    Write-Output "$(Get-Date -Format o) $name seed exit $code"
    if ($code -eq 0 -and $Probe) {
      $buffer = [byte[]]::new(1MB)
      foreach ($f in Get-ChildItem -File -Force -LiteralPath $slots[$arm]) { $s = [IO.File]::Open($f.FullName, 'Open', 'Read', 'ReadWrite'); try { while ($s.Read($buffer, 0, $buffer.Length) -gt 0) {} } finally { $s.Dispose() } }
      $code = Step $arm probe @('20') (Join-Path $Out "$name.probe.jsonl")
      Write-Output "$(Get-Date -Format o) $name probe exit $code"
    }
  }
}
Remove-Item Env:BENCH_BATCH, Env:FDB_INDEX_ALLOWANCE_MB -ErrorAction SilentlyContinue
foreach ($s in $slots.Values) { Clear-Slot $s }
Remove-Item -LiteralPath $slots.fdb
