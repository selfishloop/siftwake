# C ABI v2 at 50k through the DLL (tools/native_capi). Per block: seed (writes,
# substring before maintenance, tick until idle, substring after), verify,
# open x6, idle, matrix (3 matching modes x ID/mtime order). Slot:
# data/benchmark-work/fdb/large-comparison, cleared before each block and at
# the end. No database copies are kept.
param(
    [Parameter(Mandatory)] [string] $Bench,
    [Parameter(Mandatory)] [string] $Dll,
    [Parameter(Mandatory)] [string] $Report,
    [int] $Blocks = 2,
    [int] $Samples = 12
)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '../../..')).Path
$slot = Join-Path $root 'data\benchmark-work\fdb\large-comparison'
if (Test-Path -LiteralPath $Report) { throw "Report exists: $Report" }
[void][IO.Directory]::CreateDirectory($Report)
$Bench = (Resolve-Path -LiteralPath $Bench).Path
$Dll = (Resolve-Path -LiteralPath $Dll).Path
$env:FDB_BENCH_CORPUS_PATH = 'D:\frunner-corpus\trwiki-100k-cap200k\corpus.payload-bench'
$env:FDB_BENCH_CORPUS_INDEX = Join-Path $root 'docs/benchmarks/trwiki-cap200k-20261029-v3-catalog.json'
$env:FDB_SCALE_DOCUMENTS = '50000'
$env:FDB_BENCH_ORIGINAL_BODIES = '1'
$env:BENCH_CAPI_DLL = $Dll
$env:BENCH_ORACLE = Join-Path $Report 'oracle-capi.json'
[ordered]@{
    utc_start = [DateTimeOffset]::UtcNow.ToString('o')
    blocks = $Blocks; samples = $Samples
    source_sha256 = (Get-FileHash -LiteralPath $env:FDB_BENCH_CORPUS_PATH).Hash
    dll_sha256 = (Get-FileHash -LiteralPath $Dll).Hash
    bench_sha256 = (Get-FileHash -LiteralPath $Bench).Hash
    engine_head = (& git -C $root rev-parse HEAD)
} | ConvertTo-Json | Set-Content -Encoding UTF8 -LiteralPath (Join-Path $Report 'plan.json')

function Clear-Slot {
    if (-not (Test-Path -LiteralPath $slot)) { return }
    foreach ($file in Get-ChildItem -Force -LiteralPath $slot) {
        if ($file.PSIsContainer) { throw "Unexpected subdirectory $($file.FullName)" }
        Remove-Item -LiteralPath $file.FullName -Force
    }
}
function Run-Step($mode, $name, [string[]] $extra = @()) {
    Write-Host "$(Get-Date -Format o) $name"
    $p = Start-Process -FilePath $Bench -ArgumentList (@($mode, ('"' + $slot + '"')) + $extra) `
        -WorkingDirectory $root -PassThru -WindowStyle Hidden `
        -RedirectStandardOutput (Join-Path $Report "$name.jsonl") -RedirectStandardError (Join-Path $Report "$name.stderr")
    $p.WaitForExit()
    if ($p.ExitCode -ne 0) { throw "$name exited $($p.ExitCode): $(Get-Content -Raw -LiteralPath (Join-Path $Report "$name.stderr"))" }
}
try {
    for ($block = 0; $block -lt $Blocks; $block++) {
        Clear-Slot
        [void][IO.Directory]::CreateDirectory($slot)
        Run-Step seed "$block-seed"
        Run-Step verify "$block-verify"
        for ($i = 0; $i -lt 6; $i++) { Run-Step open "$block-open$i" }
        Run-Step idle "$block-idle"
        Run-Step matrix "$block-matrix" @("$block", "$Samples")
    }
} finally {
    Clear-Slot
    [ordered]@{ utc_end = [DateTimeOffset]::UtcNow.ToString('o') } | ConvertTo-Json |
        Set-Content -Encoding UTF8 -LiteralPath (Join-Path $Report 'complete.json')
}
