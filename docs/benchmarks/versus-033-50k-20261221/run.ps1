# 0.3.3 DLL against the current DLL through the C ABI, 50k trwiki. Per block:
# seed (load + maintenance), open (new process), versus (opens, commits of 1
# and 100 documents, removes, opens after commits), open, verify. Blocks old,
# new, new, old, ... Slot data/benchmark-work/fdb/large-comparison, cleared
# before every block and at the end. -Oracle is only read.
param(
    [Parameter(Mandatory)] [string] $CapiBench,
    [Parameter(Mandatory)] [string] $Old,
    [Parameter(Mandatory)] [string] $New,
    [Parameter(Mandatory)] [string] $Out,
    [Parameter(Mandatory)] [string] $Oracle,
    [int] $Pairs = 2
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
$env:BENCH_ORACLE = (Resolve-Path -LiteralPath $Oracle).Path
[ordered]@{
    utc_start = [DateTimeOffset]::UtcNow.ToString('o')
    capi_bench_sha256 = (Get-FileHash -LiteralPath $CapiBench).Hash
    old_dll_sha256 = (Get-FileHash -LiteralPath $Old).Hash
    new_dll_sha256 = (Get-FileHash -LiteralPath $New).Hash
    engine_head = (& git -C $root rev-parse HEAD)
    logical_processors = [Environment]::ProcessorCount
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
    Add-Content -LiteralPath (Join-Path $Out 'steps.txt') -Value "$name exit $($p.ExitCode) $([DateTimeOffset]::UtcNow.ToString('o'))"
    if ($p.ExitCode -ne 0) { throw "$name exited $($p.ExitCode)" }
}
try {
    foreach ($i in 1..($Pairs * 2)) {
        $isNew = ($i % 4) -in 2, 3
        $dll = if ($isNew) { $New } else { $Old }
        $n = "$i-" + $(if ($isNew) { 'new' } else { 'old' })
        Clear-Slot; [void][IO.Directory]::CreateDirectory($slot)
        Step $dll "$n-seed" @('seed')
        Step $dll "$n-open" @('open')
        Step $dll "$n-versus" @('versus')
        Step $dll "$n-reopen" @('open')
        Step $dll "$n-verify" @('verify')
    }
} finally { Clear-Slot }
