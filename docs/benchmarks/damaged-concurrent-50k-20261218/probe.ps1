# Diagnosis: per cache kind (1 words, 2 grams, 4 order), seed 50k through the
# DLL, close, invert one byte in -Files random caches of that kind, then open
# and time every query group twice, maintain until IDLE, time them again
# (`damage-probe`). -TickFirst: tick until IDLE right after the open, before
# any search (BENCH_PROBE_TICK_FIRST). Slot cleared before and after; no
# database copies kept.
param(
    [Parameter(Mandatory)] [string] $CapiBench,
    [Parameter(Mandatory)] [string] $Dll,
    [Parameter(Mandatory)] [string] $Out,
    [int[]] $Masks = @(1, 2, 4),
    [int] $Files = 20,
    [switch] $TickFirst
)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '../../..')).Path
$slot = Join-Path $root 'data\benchmark-work\fdb\large-comparison'
if (Test-Path -LiteralPath $Out) { throw "Out exists: $Out" }
[void][IO.Directory]::CreateDirectory($Out)
$env:FDB_BENCH_CORPUS_PATH = 'D:\frunner-corpus\trwiki-100k-cap200k\corpus.payload-bench'
$env:FDB_BENCH_CORPUS_INDEX = Join-Path $root 'docs/benchmarks/trwiki-cap200k-20261029-v3-catalog.json'
$env:FDB_SCALE_DOCUMENTS = '50000'
$env:FDB_BENCH_ORIGINAL_BODIES = '1'
$env:BENCH_ORACLE = Join-Path $Out 'oracle-capi.json'
$env:BENCH_CAPI_DLL = (Resolve-Path -LiteralPath $Dll).Path
if ($TickFirst) { $env:BENCH_PROBE_TICK_FIRST = '1' } else { Remove-Item Env:BENCH_PROBE_TICK_FIRST -ErrorAction SilentlyContinue }
[ordered]@{
    utc_start = [DateTimeOffset]::UtcNow.ToString('o')
    capi_bench_sha256 = (Get-FileHash -LiteralPath $CapiBench).Hash
    dll_sha256 = (Get-FileHash -LiteralPath $Dll).Hash
    engine_head = (& git -C $root rev-parse HEAD)
    masks = $Masks
    files = $Files
    tick_first = [bool]$TickFirst
} | ConvertTo-Json | Set-Content -Encoding UTF8 -LiteralPath (Join-Path $Out 'plan.json')
function Clear-Slot {
    if (-not (Test-Path -LiteralPath $slot)) { return }
    foreach ($f in Get-ChildItem -Force -LiteralPath $slot) {
        if ($f.PSIsContainer) { throw "Unexpected subdirectory $($f.FullName)" }
        Remove-Item -LiteralPath $f.FullName -Force
    }
}
function Run-Step([string[]] $arguments, $name) {
    $p = Start-Process -FilePath $CapiBench -ArgumentList $arguments -WorkingDirectory $root -PassThru -WindowStyle Hidden `
        -RedirectStandardOutput (Join-Path $Out "$name.jsonl") -RedirectStandardError (Join-Path $Out "$name.stderr")
    $p.WaitForExit()
    if ($p.ExitCode -ne 0) { throw "$name exited $($p.ExitCode): $(Get-Content -Raw -LiteralPath (Join-Path $Out "$name.stderr"))" }
}
$quoted = '"' + $slot + '"'
try {
    foreach ($m in $Masks) {
        Clear-Slot; [void][IO.Directory]::CreateDirectory($slot)
        Run-Step @('seed', $quoted) "seed-$m"
        Run-Step @('damage-probe', $quoted, "$m", "$Files") "probe-$m"
    }
} finally { Clear-Slot }
Remove-Item -LiteralPath $env:BENCH_ORACLE -ErrorAction SilentlyContinue
[ordered]@{ utc_end = [DateTimeOffset]::UtcNow.ToString('o'); complete = $true } |
    ConvertTo-Json | Set-Content -Encoding UTF8 -LiteralPath (Join-Path $Out 'complete.json')
