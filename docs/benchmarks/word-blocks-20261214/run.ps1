# Payload dictionary (FDBLOG05/OFZ2), 50k, before/after. Per label: engine
# arm (Rust API: seed = commits + maintain_idle + derived indexes, file list,
# verify against the oracle, search matrix) and C ABI arm (DLL: seed with
# sw_tick until IDLE, file list, verify, matrix). Every step its own process.
# -EngineOnly skips the C ABI arm. Slot: data/benchmark-work/fdb/large-comparison, cleared before each arm and
# at the end. No database copies are kept.
param(
    [Parameter(Mandatory)] [string] $Bench,
    [Parameter(Mandatory)] [string] $CapiBench,
    [Parameter(Mandatory)] [string] $Dll,
    [Parameter(Mandatory)] [string] $Out,
    [int] $Samples = 12,
    [switch] $EngineOnly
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
$env:BENCH_CAPI_DLL = (Resolve-Path -LiteralPath $Dll).Path
Remove-Item Env:BENCH_LARGE, Env:BENCH_MATCH, Env:FDB_BENCH_NO_LINKS -ErrorAction SilentlyContinue
[ordered]@{
    utc_start = [DateTimeOffset]::UtcNow.ToString('o')
    bench_sha256 = (Get-FileHash -LiteralPath $Bench).Hash
    capi_bench_sha256 = (Get-FileHash -LiteralPath $CapiBench).Hash
    dll_sha256 = (Get-FileHash -LiteralPath $Dll).Hash
    engine_head = (& git -C $root rev-parse HEAD)
    samples = $Samples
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
    if ($p.ExitCode -ne 0) { throw "$name exited $($p.ExitCode): $(Get-Content -Raw -LiteralPath (Join-Path $Out "$name.stderr"))" }
}
function Save-Files($name) {
    Get-ChildItem -LiteralPath $slot | Sort-Object Name |
        ForEach-Object { [ordered]@{ name = $_.Name; bytes = $_.Length } } |
        ConvertTo-Json | Set-Content -Encoding UTF8 -LiteralPath (Join-Path $Out "$name.files.json")
}
$quoted = '"' + $slot + '"'
try {
    $env:BENCH_ORACLE = Join-Path $Out 'oracle-engine.json'
    Clear-Slot; [void][IO.Directory]::CreateDirectory($slot)
    Run-Step $Bench @('fdb', 'seed', $quoted) 'engine-seed'
    Save-Files 'engine'
    Run-Step $Bench @('fdb', 'verify', $quoted) 'engine-verify'
    Run-Step $Bench @('fdb', 'matrix', $quoted, '0', "$Samples") 'engine-matrix'
    if (-not $EngineOnly) {
    $env:BENCH_ORACLE = Join-Path $Out 'oracle-capi.json'
    Clear-Slot
    Run-Step $CapiBench @('seed', $quoted) 'capi-seed'
    Save-Files 'capi'
    Run-Step $CapiBench @('verify', $quoted) 'capi-verify'
    Run-Step $CapiBench @('matrix', $quoted, '0', "$Samples") 'capi-matrix'
    }
} finally { Clear-Slot }
Remove-Item -LiteralPath (Join-Path $Out 'oracle-engine.json'), (Join-Path $Out 'oracle-capi.json') -ErrorAction SilentlyContinue
[ordered]@{ utc_end = [DateTimeOffset]::UtcNow.ToString('o'); complete = $true } |
    ConvertTo-Json | Set-Content -Encoding UTF8 -LiteralPath (Join-Path $Out 'complete.json')
