# Maintenance peak after large documents, 50k, before/after reading large
# payloads in pieces. Per label: engine arm (Rust API, maintain_idle +
# wait_for_derived_indexes) and C ABI arm (DLL, sw_tick until IDLE), each
# seed, large 0/1/2 (2/8/32 MiB), large-maintain, every step its own process.
# Slot: data/benchmark-work/fdb/large-comparison, cleared before each arm and
# at the end. No database copies are kept.
param(
    [Parameter(Mandatory)] [string] $Bench,
    [Parameter(Mandatory)] [string] $CapiBench,
    [Parameter(Mandatory)] [string] $Dll,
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
$env:BENCH_MATCH = 'prefix'
$env:BENCH_CAPI_DLL = (Resolve-Path -LiteralPath $Dll).Path
Remove-Item Env:BENCH_LARGE -ErrorAction SilentlyContinue
[ordered]@{
    utc_start = [DateTimeOffset]::UtcNow.ToString('o')
    bench_sha256 = (Get-FileHash -LiteralPath $Bench).Hash
    capi_bench_sha256 = (Get-FileHash -LiteralPath $CapiBench).Hash
    dll_sha256 = (Get-FileHash -LiteralPath $Dll).Hash
    engine_head = (& git -C $root rev-parse HEAD)
} | ConvertTo-Json | Set-Content -Encoding UTF8 -LiteralPath (Join-Path $Out 'plan.json')

function Clear-Slot {
    if (-not (Test-Path -LiteralPath $slot)) { return }
    foreach ($f in Get-ChildItem -Force -LiteralPath $slot) {
        if ($f.PSIsContainer) { throw "Unexpected subdirectory $($f.FullName)" }
        Remove-Item -LiteralPath $f.FullName -Force
    }
}
function Run-Step($exe, [string[]] $arguments, $name) {
    $p = Start-Process -FilePath $exe -ArgumentList $arguments -WorkingDirectory $root -PassThru -WindowStyle Hidden `
        -RedirectStandardOutput (Join-Path $Out "$name.jsonl") -RedirectStandardError (Join-Path $Out "$name.stderr")
    $p.WaitForExit()
    if ($p.ExitCode -ne 0) { throw "$name exited $($p.ExitCode)" }
}
$quoted = '"' + $slot + '"'
try {
    # Engine arm.
    $env:BENCH_ORACLE = Join-Path $Out 'oracle-engine.json'
    Clear-Slot; [void][IO.Directory]::CreateDirectory($slot)
    Run-Step $Bench @('fdb', 'seed', $quoted) 'engine-seed'
    for ($i = 0; $i -lt 3; $i++) { Run-Step $Bench @('fdb', 'large', $quoted, "$i") "engine-large$i" }
    Run-Step $Bench @('fdb', 'large-maintain', $quoted) 'engine-maintain'
    # C ABI arm.
    $env:BENCH_ORACLE = Join-Path $Out 'oracle-capi.json'
    Clear-Slot
    Run-Step $CapiBench @('seed', $quoted) 'capi-seed'
    for ($i = 0; $i -lt 3; $i++) { Run-Step $CapiBench @('large', $quoted, "$i") "capi-large$i" }
    Run-Step $CapiBench @('large-maintain', $quoted) 'capi-maintain'
} finally { Clear-Slot }
Remove-Item -LiteralPath (Join-Path $Out 'oracle-engine.json'), (Join-Path $Out 'oracle-capi.json') -ErrorAction SilentlyContinue
[ordered]@{ utc_end = [DateTimeOffset]::UtcNow.ToString('o'); complete = $true } |
    ConvertTo-Json | Set-Content -Encoding UTF8 -LiteralPath (Join-Path $Out 'complete.json')
