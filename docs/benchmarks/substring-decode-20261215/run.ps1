# C ABI search A/B on one database, 50k. The database is seeded once with
# -SeedDll (sw_tick until IDLE) and verified; then the C ABI search matrix
# runs on it with each DLL in ABBA order, every run its own process. Only
# read code may differ between the DLLs. Slot:
# data/benchmark-work/fdb/large-comparison, cleared before and after. No
# database copies are kept. Output: <Out>/<label>/capi-matrix.jsonl, for
# word-blocks-20261214/ratio.mjs.
param(
    [Parameter(Mandatory)] [string] $CapiBench,
    [Parameter(Mandatory)] [string] $A,
    [Parameter(Mandatory)] [string] $B,
    [Parameter(Mandatory)] [string] $Out,
    [int] $Rounds = 2,
    [int] $Samples = 12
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
[ordered]@{
    utc_start = [DateTimeOffset]::UtcNow.ToString('o')
    capi_bench_sha256 = (Get-FileHash -LiteralPath $CapiBench).Hash
    a_sha256 = (Get-FileHash -LiteralPath $A).Hash
    b_sha256 = (Get-FileHash -LiteralPath $B).Hash
    engine_head = (& git -C $root rev-parse HEAD)
    rounds = $Rounds
    samples = $Samples
} | ConvertTo-Json | Set-Content -Encoding UTF8 -LiteralPath (Join-Path $Out 'plan.json')

function Clear-Slot {
    if (-not (Test-Path -LiteralPath $slot)) { return }
    foreach ($f in Get-ChildItem -Force -LiteralPath $slot) {
        if ($f.PSIsContainer) { throw "Unexpected subdirectory $($f.FullName)" }
        Remove-Item -LiteralPath $f.FullName -Force
    }
}
function Run-Step($dll, [string[]] $arguments, $dir, $name) {
    $env:BENCH_CAPI_DLL = (Resolve-Path -LiteralPath $dll).Path
    [void][IO.Directory]::CreateDirectory($dir)
    $p = Start-Process -FilePath $CapiBench -ArgumentList $arguments -WorkingDirectory $root -PassThru -WindowStyle Hidden `
        -RedirectStandardOutput (Join-Path $dir "$name.jsonl") -RedirectStandardError (Join-Path $dir "$name.stderr")
    $p.WaitForExit()
    if ($p.ExitCode -ne 0) { throw "$name exited $($p.ExitCode): $(Get-Content -Raw -LiteralPath (Join-Path $dir "$name.stderr"))" }
}
$quoted = '"' + $slot + '"'
try {
    Clear-Slot; [void][IO.Directory]::CreateDirectory($slot)
    Run-Step $A @('seed', $quoted) $Out 'capi-seed'
    Run-Step $A @('verify', $quoted) $Out 'capi-verify'
    $n = 0
    foreach ($r in 1..$Rounds) {
        foreach ($arm in @('a', 'b', 'b', 'a')) {
            $n++
            $dll = if ($arm -eq 'a') { $A } else { $B }
            Run-Step $dll @('matrix', $quoted, '0', "$Samples") (Join-Path $Out "$arm$n") 'capi-matrix'
        }
    }
} finally { Clear-Slot }
Remove-Item -LiteralPath $env:BENCH_ORACLE -ErrorAction SilentlyContinue
[ordered]@{ utc_end = [DateTimeOffset]::UtcNow.ToString('o'); complete = $true } |
    ConvertTo-Json | Set-Content -Encoding UTF8 -LiteralPath (Join-Path $Out 'complete.json')
