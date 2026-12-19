# Process kills during deletes through the C ABI, 50k: seed, verify, then
# `delete-kill <rounds>`: a writer process deletes and inserts documents on
# one folder and is killed at random moments after a delete began; each round
# reopens the folder and checks the ID list and every query against the
# acknowledged calls, also after maintenance and another reopen. At the end
# all documents are written again and verified. Slot:
# data/benchmark-work/fdb/large-comparison, cleared before and after.
param(
    [Parameter(Mandatory)] [string] $CapiBench,
    [Parameter(Mandatory)] [string] $Dll,
    [Parameter(Mandatory)] [string] $Out,
    [int] $Rounds = 40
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
$Out = (Resolve-Path -LiteralPath $Out).Path
$env:BENCH_ORACLE = Join-Path $Out 'oracle-capi.json'
$env:BENCH_CAPI_DLL = (Resolve-Path -LiteralPath $Dll).Path
[ordered]@{
    utc_start = [DateTimeOffset]::UtcNow.ToString('o')
    capi_bench_sha256 = (Get-FileHash -LiteralPath $CapiBench).Hash
    dll_sha256 = (Get-FileHash -LiteralPath $Dll).Hash
    engine_head = (& git -C $root rev-parse HEAD)
    rounds = $Rounds
    logical_processors = [Environment]::ProcessorCount
} | ConvertTo-Json | Set-Content -Encoding UTF8 -LiteralPath (Join-Path $Out 'plan.json')

function Clear-Slot {
    if (-not (Test-Path -LiteralPath $slot)) { return }
    foreach ($f in Get-ChildItem -Force -LiteralPath $slot) {
        if ($f.PSIsContainer) { throw "Unexpected subdirectory $($f.FullName)" }
        Remove-Item -LiteralPath $f.FullName -Force
    }
}
function Run-Step([string[]] $arguments, $dir, $name) {
    [void][IO.Directory]::CreateDirectory($dir)
    $p = Start-Process -FilePath $CapiBench -ArgumentList $arguments -WorkingDirectory $root -PassThru -WindowStyle Hidden `
        -RedirectStandardOutput (Join-Path $dir "$name.jsonl") -RedirectStandardError (Join-Path $dir "$name.stderr")
    $p.WaitForExit()
    if ($p.ExitCode -ne 0) { throw "$name exited $($p.ExitCode): $(Get-Content -Raw -LiteralPath (Join-Path $dir "$name.stderr"))" }
}
$quoted = '"' + $slot + '"'
try {
    Clear-Slot; [void][IO.Directory]::CreateDirectory($slot)
    Run-Step @('seed', $quoted) $Out 'seed'
    Run-Step @('verify', $quoted) $Out 'verify'
    Run-Step @('delete-kill', $quoted, "$Rounds", ('"' + (Join-Path $Out 'journal') + '"')) $Out 'delete-kill'
    Run-Step @('verify', $quoted) $Out 'verify-after'
} finally { Clear-Slot }
Remove-Item -LiteralPath $env:BENCH_ORACLE, (Join-Path $Out 'journal') -ErrorAction SilentlyContinue
[ordered]@{ utc_end = [DateTimeOffset]::UtcNow.ToString('o'); complete = $true } |
    ConvertTo-Json | Set-Content -Encoding UTF8 -LiteralPath (Join-Path $Out 'complete.json')
