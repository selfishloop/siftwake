param(
    [Parameter(Mandatory)] [string] $Binary,
    [Parameter(Mandatory)] [ValidateSet('prefix', 'word', 'substring')] [string] $Match,
    # Log folder; must not exist yet.
    [Parameter(Mandatory)] [string] $Report,
    [int] $Samples = 12,
    [int] $Blocks = 2,
    # Prefix round adds the light WAL layer arm (decision 4).
    [switch] $NoLayer,
    # Binary for the Tantivy arm: built without lz4_flex safe-encode and
    # safe-decode, so Tantivy runs with its own lz4_flex setting.
    [Parameter(Mandatory)] [string] $TantivyBinary
)

# Substring comparison, 5 Dec: the 3 Dec three-engine script; substring runs
# measure Siftwake (gram file) against Tantivy (all-trigram field). 3 Dec header:
# Three-engine comparison, 3 Dec: the 28 Nov script; the Tantivy arm runs
# from its own binary (see $TantivyBinary). 28 Nov header:
# Three-engine comparison (Siftwake, Tantivy, SQLite FTS5), 28 Nov; the
# large-comparison-20261128 script with a SQLite arm. Per arm and block:
# seed -> verify -> open x6 -> idle -> matrix -> large 0,1,2 -> maintain
# -> matrix with large documents -> visibility (24 single-document commits).
# Slots: data/benchmark-work/fdb/large-comparison, data/benchmark-work/tantivy and
# data/benchmark-work/sqlite/large-comparison (the shared read databases in
# fdb/ and sqlite/ are not touched), cleared before each seed and after the
# run. No database copies are kept.

$ErrorActionPreference = 'Stop'
$root = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '../../..')).Path
$work = (Resolve-Path -LiteralPath (Join-Path $root 'data/benchmark-work')).Path
$binaryPath = (Resolve-Path -LiteralPath $Binary).Path
$tantivyPath = (Resolve-Path -LiteralPath $TantivyBinary).Path
$fdbSlot = Join-Path $work 'fdb\large-comparison'
$sqliteSlot = Join-Path $work 'sqlite\large-comparison'
$slots = @{ 'fdb' = $fdbSlot; 'fdb-layer' = $fdbSlot; 'tantivy' = (Join-Path $work 'tantivy'); 'sqlite' = $sqliteSlot }
if (Test-Path -LiteralPath $Report) { throw "Report exists: $Report" }
[void][IO.Directory]::CreateDirectory($Report)
$Report = (Resolve-Path -LiteralPath $Report).Path
if ([IO.DriveInfo]::new([IO.Path]::GetPathRoot($work)).AvailableFreeSpace -lt 8GB) {
    throw 'At least 8 GiB workspace headroom required'
}

$env:FDB_BENCH_CORPUS_PATH = 'D:\frunner-corpus\trwiki-100k-cap200k\corpus.payload-bench'
$env:FDB_BENCH_CORPUS_INDEX = Join-Path $root 'docs/benchmarks/trwiki-cap200k-20261029-v3-catalog.json'
$env:FDB_SCALE_DOCUMENTS = '50000'
$env:FDB_BENCH_ORIGINAL_BODIES = '1'
$env:BENCH_MATCH = $Match
$env:BENCH_ORACLE = Join-Path $Report "oracle-$Match.json"
Remove-Item Env:BENCH_LARGE -ErrorAction SilentlyContinue

$sourceHash = (Get-FileHash -LiteralPath $env:FDB_BENCH_CORPUS_PATH).Hash
if ($sourceHash -ne '881756DA400952500BA871F6C7BA8FF8D17E5348E5975420BC5CD90952A7CF12') {
    throw "Unexpected corpus hash $sourceHash"
}
# SQLite's FTS5 arm has no substring index; substring runs compare two engines.
$arms = if ($Match -eq 'substring') { @('fdb', 'tantivy') } else { @('fdb', 'tantivy', 'sqlite') }
if ($Match -eq 'prefix' -and -not $NoLayer) { $arms += 'fdb-layer' }
[ordered]@{
    utc_start = [DateTimeOffset]::UtcNow.ToString('o')
    match = $Match
    arms = $arms
    blocks = $Blocks
    samples = $Samples
    source_sha256 = $sourceHash
    catalog_sha256 = (Get-FileHash -LiteralPath $env:FDB_BENCH_CORPUS_INDEX).Hash
    binary_sha256 = (Get-FileHash -LiteralPath $binaryPath).Hash
    tantivy_binary_sha256 = (Get-FileHash -LiteralPath $tantivyPath).Hash
    engine_head = (& git -C $root rev-parse HEAD)
    logical_processors = [Environment]::ProcessorCount
    slots = $slots
} | ConvertTo-Json -Depth 5 | Set-Content -Encoding UTF8 -LiteralPath (Join-Path $Report 'plan.json')

function Clear-Slot($path) {
    if (-not (Test-Path -LiteralPath $path)) { return }
    $resolved = (Resolve-Path -LiteralPath $path).Path
    if ($resolved -notin @($fdbSlot, $sqliteSlot, (Join-Path $work 'tantivy'))) { throw "Unexpected slot $resolved" }
    foreach ($file in Get-ChildItem -Force -LiteralPath $resolved) {
        if ($file.PSIsContainer) { throw "Unexpected subdirectory $($file.FullName)" }
        Remove-Item -LiteralPath $file.FullName -Force
    }
    if ($resolved -in @($fdbSlot, $sqliteSlot)) { Remove-Item -LiteralPath $resolved }
}

function Warm-Files($path) {
    $buffer = [byte[]]::new(1MB)
    foreach ($file in Get-ChildItem -File -Force -LiteralPath $path) {
        $stream = [IO.File]::Open($file.FullName, 'Open', 'Read', 'ReadWrite')
        try { while ($stream.Read($buffer, 0, $buffer.Length) -gt 0) {} } finally { $stream.Dispose() }
    }
}

function Run-Step($arm, $mode, $block, $tag, [string[]] $extra = @()) {
    $name = "$block-$arm-$tag"
    $argsLine = @($arm, $mode, ('"' + $slots[$arm] + '"')) + $extra
    $stdout = Join-Path $Report "$name.jsonl"
    $stderr = Join-Path $Report "$name.stderr"
    Write-Output "$(Get-Date -Format o) $name"
    $exe = if ($arm -eq 'tantivy') { $tantivyPath } else { $binaryPath }
    $p = Start-Process -FilePath $exe -ArgumentList $argsLine -WorkingDirectory $root -PassThru `
        -WindowStyle Hidden -RedirectStandardOutput $stdout -RedirectStandardError $stderr
    try {
        while (-not $p.WaitForExit(1000)) {
            if ([IO.DriveInfo]::new([IO.Path]::GetPathRoot($work)).AvailableFreeSpace -lt 5GB) {
                throw "Free disk below 5 GiB while $name"
            }
        }
        $p.WaitForExit()
        if ($p.ExitCode -ne 0) { throw "$name exited $($p.ExitCode): $(Get-Content -Raw -LiteralPath $stderr)" }
    } finally {
        if (-not $p.HasExited) { $p.Kill(); $p.WaitForExit() }
        $p.Dispose()
    }
}

function Measure-Arm($arm, $block) {
    $slot = $slots[$arm]
    Clear-Slot $slot
    [void][IO.Directory]::CreateDirectory($slot)
    Remove-Item Env:BENCH_LARGE -ErrorAction SilentlyContinue
    # Tantivy on Windows sometimes fails a file open with "Access is denied"
    # (seen on 16 and 21 Nov too). Retry the seed from an empty slot, and
    # resume visibility at the first incomplete sample; every retry is logged.
    for ($attempt = 0; ; $attempt++) {
        $tag = if ($attempt -eq 0) { 'seed' } else { "seed-retry$attempt" }
        try { Run-Step $arm seed $block $tag; break }
        catch {
            if ($arm -ne 'tantivy' -or $attempt -ge 3 -or $_.Exception.Message -notmatch 'Access is denied') { throw }
            Add-Content -LiteralPath (Join-Path $Report 'retries.log') "$block $arm $tag $($_.Exception.Message)"
            Clear-Slot $slot
            [void][IO.Directory]::CreateDirectory($slot)
        }
    }
    Run-Step $arm verify $block verify
    Warm-Files $slot
    for ($i = 0; $i -lt 6; $i++) { Run-Step $arm open $block "open$i" }
    Run-Step $arm idle $block idle
    Run-Step $arm matrix $block matrix @("$block", "$Samples")
    for ($i = 0; $i -lt 3; $i++) { Run-Step $arm large $block "large$i" @("$i") }
    Run-Step $arm large-maintain $block large-maintain
    $env:BENCH_LARGE = '1'
    Warm-Files $slot
    Run-Step $arm matrix $block matrix-large @("$block", "$Samples")
    $done = 0
    for ($attempt = 0; ; $attempt++) {
        $tag = if ($attempt -eq 0) { 'visibility' } else { "visibility-retry$attempt" }
        $extra = if ($done -gt 0) { @("$done") } else { @() }
        try { Run-Step $arm visibility $block $tag $extra; break }
        catch {
            if ($arm -ne 'tantivy' -or $attempt -ge 3 -or $_.Exception.Message -notmatch 'Access is denied') { throw }
            Add-Content -LiteralPath (Join-Path $Report 'retries.log') "$block $arm $tag $($_.Exception.Message)"
            $done += @(Get-Content -LiteralPath (Join-Path $Report "$block-$arm-$tag.jsonl")).Count
        }
    }
    Remove-Item Env:BENCH_LARGE
    Clear-Slot $slot
}

for ($block = 0; $block -lt $Blocks; $block++) {
    $order = if ($block % 2 -eq 0) { $arms } else { $arms[($arms.Count - 1)..0] }
    foreach ($arm in $order) { Measure-Arm $arm $block }
}
[ordered]@{ utc_end = [DateTimeOffset]::UtcNow.ToString('o'); complete = $true } |
    ConvertTo-Json | Set-Content -Encoding UTF8 -LiteralPath (Join-Path $Report 'complete.json')
