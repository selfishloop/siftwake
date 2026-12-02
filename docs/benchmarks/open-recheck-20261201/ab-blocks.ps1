param(
    [Parameter(Mandatory)] [string] $Base,
    [Parameter(Mandatory)] [string] $New,
    [Parameter(Mandatory)] [string] $Tag,
    [int] $Opens = 6
)

# Paired warm open for builds whose derived files differ (seal format): each
# binary opens only a database it seeded itself. Blocks base, new, new, base;
# each block seeds the FDB slot (50k, original bodies, includes maintenance),
# reads every file once, then $Opens opens, each followed by a Tantivy open
# of one Tantivy seed. Slots cleared afterwards, no copies kept.

$ErrorActionPreference = 'Stop'
$root = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '../../..')).Path
$work = (Resolve-Path -LiteralPath (Join-Path $root 'data/benchmark-work')).Path
$fdbSlot = Join-Path $work 'fdb\large-comparison'
$tantivySlot = Join-Path $work 'tantivy'
$slots = @{ 'fdb' = $fdbSlot; 'tantivy' = $tantivySlot }
$bins = @{ 'base' = (Resolve-Path -LiteralPath $Base).Path; 'new' = (Resolve-Path -LiteralPath $New).Path }
$Report = Join-Path $PSScriptRoot $Tag
if (Test-Path -LiteralPath $Report) { throw "Report exists: $Report" }
[void][IO.Directory]::CreateDirectory($Report)

$env:FDB_BENCH_CORPUS_PATH = 'D:\frunner-corpus\trwiki-100k-cap200k\corpus.payload-bench'
$env:FDB_BENCH_CORPUS_INDEX = Join-Path $root 'docs/benchmarks/trwiki-cap200k-20261029-v3-catalog.json'
$env:FDB_SCALE_DOCUMENTS = '50000'
$env:FDB_BENCH_ORIGINAL_BODIES = '1'
$env:BENCH_MATCH = 'prefix'
$env:BENCH_ORACLE = Join-Path $Report 'oracle-prefix.json'
Remove-Item Env:BENCH_LARGE -ErrorAction SilentlyContinue

function Clear-Slot($path) {
    if (-not (Test-Path -LiteralPath $path)) { return }
    $resolved = (Resolve-Path -LiteralPath $path).Path
    if ($resolved -notin @($fdbSlot, $tantivySlot)) { throw "Unexpected slot $resolved" }
    foreach ($file in Get-ChildItem -Force -LiteralPath $resolved) {
        if ($file.PSIsContainer) { throw "Unexpected subdirectory $($file.FullName)" }
        Remove-Item -LiteralPath $file.FullName -Force
    }
}
function Warm-Files($path) {
    $buffer = [byte[]]::new(1MB)
    foreach ($file in Get-ChildItem -File -Force -LiteralPath $path) {
        $stream = [IO.File]::Open($file.FullName, 'Open', 'Read', 'ReadWrite')
        try { while ($stream.Read($buffer, 0, $buffer.Length) -gt 0) {} } finally { $stream.Dispose() }
    }
}
function Run-Step($binary, $arm, $mode, $name) {
    $stdout = Join-Path $Report "$name.jsonl"
    $stderr = Join-Path $Report "$name.stderr"
    $p = Start-Process -FilePath $binary -ArgumentList @($arm, $mode, ('"' + $slots[$arm] + '"')) `
        -WorkingDirectory $root -PassThru -WindowStyle Hidden -RedirectStandardOutput $stdout -RedirectStandardError $stderr
    $p.WaitForExit()
    if ($p.ExitCode -ne 0) { throw "$name exited $($p.ExitCode): $(Get-Content -Raw -LiteralPath $stderr)" }
}

[ordered]@{
    base_sha256 = (Get-FileHash -LiteralPath $bins.base).Hash
    new_sha256 = (Get-FileHash -LiteralPath $bins.new).Hash
    engine_head = (& git -C $root rev-parse HEAD)
    opens_per_block = $Opens
    blocks = @('base', 'new', 'new', 'base')
} | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $Report 'plan.json')

try {
    Clear-Slot $tantivySlot
    [void][IO.Directory]::CreateDirectory($tantivySlot)
    # Tantivy on Windows sometimes fails a file open with 'Access is denied'
    # (16, 21 Nov, 1 and 2 Dec). Retry from an empty slot; each retry is logged.
    for ($attempt = 0; ; $attempt++) {
        try { Run-Step $bins.base tantivy seed "tantivy-seed$attempt"; break }
        catch {
            if ($attempt -ge 3 -or $_.Exception.Message -notmatch 'Access is denied') { throw }
            Add-Content -LiteralPath (Join-Path $Report 'retries.log') "tantivy-seed$attempt $($_.Exception.Message)"
            Clear-Slot $tantivySlot
        }
    }
    Warm-Files $tantivySlot
    $b = 0
    foreach ($which in 'base', 'new', 'new', 'base') {
        Clear-Slot $fdbSlot
        [void][IO.Directory]::CreateDirectory($fdbSlot)
        Run-Step $bins[$which] fdb seed "$b-$which-seed"
        # The first sealed open after a seed writes nothing when maintenance
        # sealed every run; one open first, discarded, to be sure.
        Run-Step $bins[$which] fdb open "$b-$which-open-first"
        Warm-Files $fdbSlot
        for ($i = 0; $i -lt $Opens; $i++) {
            Run-Step $bins[$which] fdb open "$b-$which-open$i"
            Run-Step $bins.base tantivy open "$b-tantivy-open$i"
        }
        $b++
    }
} finally {
    foreach ($arm in 'fdb', 'tantivy') { Clear-Slot $slots[$arm] }
}

$rows = foreach ($which in 'base', 'new', 'tantivy') {
    $files = Get-ChildItem -LiteralPath $Report -Filter "*-$which-open*.jsonl" | Where-Object { $_.Name -notmatch 'open-first' }
    $values = $files | ForEach-Object { Get-Content -Raw $_.FullName | ConvertFrom-Json }
    $open = $values.open_ms | Sort-Object
    $first = $values.first_ms | Sort-Object
    $n = $open.Count
    [pscustomobject]@{
        arm = $which
        n = $n
        open_p50 = [math]::Round($open[[int]($n / 2)], 2)
        open_min = [math]::Round($open[0], 2)
        first_p50 = [math]::Round($first[[int]($n / 2)], 2)
        first_min = [math]::Round($first[0], 2)
    }
}
$rows | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $Report 'summary.json')
$rows | Format-Table | Out-String
