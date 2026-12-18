# Concurrent load through the C ABI, 50k, with damaged derived caches: a
# damager thread inverts one byte of a random words/grams/order cache every
# -DamageMs during the idle, writing and dirty phases (BENCH_DAMAGE_MS);
# readers still check every page. After maintenance the handle is closed,
# reopened, every query checked, maintained again and checked again.
# Every run: clear the slot, seed
# with the DLL (sw_tick until IDLE), verify, then `concurrent <readers>
# <seconds> <writer>` in its own process: readers alone, readers while a
# writer rewrites existing documents and deletes and inserts others (the
# mixed writers; readers check each page against the original documents with
# the churned ones present, absent or in flight)
# and ticks, maintenance until IDLE, readers alone again. Slot:
# data/benchmark-work/fdb/large-comparison, cleared before and after; no
# database copies kept. Output: <Out>/<label>/concurrent.jsonl.
param(
    [Parameter(Mandatory)] [string] $CapiBench,
    [Parameter(Mandatory)] [string] $Dll,
    [Parameter(Mandatory)] [string] $Out,
    [int] $Seconds = 20,
    [int] $Repeats = 2,
    [int[]] $Readers = @(1, 4),
    [string[]] $Writers = @('mixed-paced', 'mixed'),
    [int] $DamageMs = 200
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
$env:BENCH_DAMAGE_MS = "$DamageMs"
[ordered]@{
    utc_start = [DateTimeOffset]::UtcNow.ToString('o')
    capi_bench_sha256 = (Get-FileHash -LiteralPath $CapiBench).Hash
    dll_sha256 = (Get-FileHash -LiteralPath $Dll).Hash
    engine_head = (& git -C $root rev-parse HEAD)
    seconds = $Seconds
    repeats = $Repeats
    readers = $Readers
    writers = $Writers
    damage_ms = $DamageMs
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
    foreach ($repeat in 1..$Repeats) {
        foreach ($writer in $Writers) {
            foreach ($r in $Readers) {
                $dir = Join-Path $Out "r$r-$writer-$repeat"
                Clear-Slot; [void][IO.Directory]::CreateDirectory($slot)
                Run-Step @('seed', $quoted) $dir 'capi-seed'
                Run-Step @('verify', $quoted) $dir 'capi-verify'
                Run-Step @('concurrent', $quoted, "$r", "$Seconds", $writer) $dir 'concurrent'
                # Every deleted document is back: the originals again.
                Run-Step @('verify', $quoted) $dir 'capi-verify-after'
            }
        }
    }
} finally { Clear-Slot }
Remove-Item -LiteralPath $env:BENCH_ORACLE -ErrorAction SilentlyContinue
[ordered]@{ utc_end = [DateTimeOffset]::UtcNow.ToString('o'); complete = $true } |
    ConvertTo-Json | Set-Content -Encoding UTF8 -LiteralPath (Join-Path $Out 'complete.json')
