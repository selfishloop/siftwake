# Cross-open between the 0.3.2 DLL and the current DLL, 50k trwiki, slot
# data/benchmark-work/fdb/large-comparison (cleared before and after; no
# copies kept). Each direction: seed with one DLL (load + maintenance to
# IDLE), then with the other: verify (every document's mtime/size), matrix
# (every oracle query, all match modes, id and mtime order), dirty writes
# with no tick, then matrix again with the first DLL.
param(
    [Parameter(Mandatory)] [string] $CapiBench,
    [Parameter(Mandatory)] [string] $Old,
    [Parameter(Mandatory)] [string] $New,
    [Parameter(Mandatory)] [string] $Out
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
$env:BENCH_ORACLE = Join-Path $env:TEMP 'siftwake-cross-open-oracle.json'
[ordered]@{
    utc_start = [DateTimeOffset]::UtcNow.ToString('o')
    capi_bench_sha256 = (Get-FileHash -LiteralPath $CapiBench).Hash
    old_dll_sha256 = (Get-FileHash -LiteralPath $Old).Hash
    new_dll_sha256 = (Get-FileHash -LiteralPath $New).Hash
    engine_head = (& git -C $root rev-parse HEAD)
} | ConvertTo-Json | Set-Content -Encoding UTF8 -LiteralPath (Join-Path $Out 'plan.json')
function Clear-Slot {
    if (-not (Test-Path -LiteralPath $slot)) { return }
    foreach ($f in Get-ChildItem -Force -LiteralPath $slot) {
        if ($f.PSIsContainer) { throw "Unexpected subdirectory $($f.FullName)" }
        Remove-Item -LiteralPath $f.FullName -Force
    }
}
function Step([string] $dll, [string] $name, [string[]] $more) {
    $env:BENCH_CAPI_DLL = (Resolve-Path -LiteralPath $dll).Path
    $arguments = @($more[0], ('"' + $slot + '"'))
    if ($more.Length -gt 1) { $arguments += $more[1..($more.Length - 1)] }
    $p = Start-Process -FilePath $CapiBench -ArgumentList $arguments -WorkingDirectory $root -PassThru -WindowStyle Hidden `
        -RedirectStandardOutput (Join-Path $Out "$name.jsonl") -RedirectStandardError (Join-Path $Out "$name.stderr")
    $p.WaitForExit()
    Add-Content -LiteralPath (Join-Path $Out 'steps.txt') -Value "$name exit $($p.ExitCode)"
    if ($p.ExitCode -ne 0) { throw "$name exited $($p.ExitCode)" }
}
try {
    foreach ($d in @(@('new-to-old', $New, $Old), @('old-to-new', $Old, $New))) {
        Clear-Slot; [void][IO.Directory]::CreateDirectory($slot)
        $n = $d[0]
        Step $d[1] "$n-1-seed" @('seed')
        Step $d[2] "$n-2-verify" @('verify')
        Step $d[2] "$n-3-matrix" @('matrix', '0', '1')
        Step $d[2] "$n-4-dirty" @('dirty', '20')
        Step $d[1] "$n-5-matrix" @('matrix', '0', '1')
        Step $d[2] "$n-6-matrix" @('matrix', '0', '1')
    }
} finally {
    Clear-Slot
    Remove-Item -LiteralPath $env:BENCH_ORACLE -ErrorAction SilentlyContinue
    Add-Content -LiteralPath (Join-Path $Out 'steps.txt') -Value ("end " + [DateTimeOffset]::UtcNow.ToString('o'))
}
