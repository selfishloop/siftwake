param(
    # label=path pairs, e.g. 'base=C:\..\a.exe','new=C:\..\b.exe'
    [Parameter(Mandatory)] [string[]] $Bins,
    [Parameter(Mandatory)] [ValidateSet('prefix', 'word')] [string] $Match,
    [Parameter(Mandatory)] [string] $Tag,
    [int] $Samples = 12,
    [int] $Rounds = 2
)

# Search-matrix-only comparison of several builds in one session (2 Dec).
# Derived files differ between builds, so every block seeds its own database
# (50k, original bodies, maintenance included), verifies it, reads its files
# once and runs the 41-query matrix. Block order: the labels, then reversed,
# $Rounds times. Tantivy is seeded once and its matrix runs after every FDB
# block as the machine-speed reference. Slots: data/benchmark-work/fdb/
# large-comparison and data/benchmark-work/tantivy, cleared afterwards; no
# database copies are kept.

$ErrorActionPreference = 'Stop'
$root = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '../../..')).Path
$work = (Resolve-Path -LiteralPath (Join-Path $root 'data/benchmark-work')).Path
$fdbSlot = Join-Path $work 'fdb\large-comparison'
$tantivySlot = Join-Path $work 'tantivy'
$labels = @()
$paths = @{}
foreach ($pair in $Bins) {
    $label, $path = $pair -split '=', 2
    $labels += $label
    $paths[$label] = (Resolve-Path -LiteralPath $path).Path
}
$Report = Join-Path $PSScriptRoot $Tag
if (Test-Path -LiteralPath $Report) { throw "Report exists: $Report" }
[void][IO.Directory]::CreateDirectory($Report)

$env:FDB_BENCH_CORPUS_PATH = 'D:\frunner-corpus\trwiki-100k-cap200k\corpus.payload-bench'
$env:FDB_BENCH_CORPUS_INDEX = Join-Path $root 'docs/benchmarks/trwiki-cap200k-20261029-v3-catalog.json'
$env:FDB_SCALE_DOCUMENTS = '50000'
$env:FDB_BENCH_ORIGINAL_BODIES = '1'
$env:BENCH_MATCH = $Match
$env:BENCH_ORACLE = Join-Path $Report "oracle-$Match.json"
Remove-Item Env:BENCH_LARGE -ErrorAction SilentlyContinue

$order = @()
for ($r = 0; $r -lt $Rounds; $r++) { $order += $labels; $order += $labels[($labels.Count - 1)..0] }
[ordered]@{
    match = $Match
    samples = $Samples
    order = $order
    binaries = $labels | ForEach-Object { [ordered]@{ label = $_; sha256 = (Get-FileHash -LiteralPath $paths[$_]).Hash } }
    engine_head = (& git -C $root rev-parse HEAD)
    utc_start = [DateTimeOffset]::UtcNow.ToString('o')
} | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath (Join-Path $Report 'plan.json')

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
function Run-Step($binary, $arm, $mode, $name, [string[]] $extra = @()) {
    $slot = if ($arm -eq 'tantivy') { $tantivySlot } else { $fdbSlot }
    $stdout = Join-Path $Report "$name.jsonl"
    $stderr = Join-Path $Report "$name.stderr"
    Write-Output "$(Get-Date -Format o) $name"
    $p = Start-Process -FilePath $binary -ArgumentList (@($arm, $mode, ('"' + $slot + '"')) + $extra) `
        -WorkingDirectory $root -PassThru -WindowStyle Hidden -RedirectStandardOutput $stdout -RedirectStandardError $stderr
    $p.WaitForExit()
    if ($p.ExitCode -ne 0) { throw "$name exited $($p.ExitCode): $(Get-Content -Raw -LiteralPath $stderr)" }
}

try {
    Clear-Slot $tantivySlot
    [void][IO.Directory]::CreateDirectory($tantivySlot)
    # Tantivy on Windows sometimes fails a file open with 'Access is denied'.
    # Retry from an empty slot; each retry is logged.
    for ($attempt = 0; ; $attempt++) {
        try { Run-Step $paths[$labels[0]] tantivy seed "tantivy-seed$attempt"; break }
        catch {
            if ($attempt -ge 3 -or $_.Exception.Message -notmatch 'Access is denied') { throw }
            Add-Content -LiteralPath (Join-Path $Report 'retries.log') "tantivy-seed$attempt $($_.Exception.Message)"
            Clear-Slot $tantivySlot
        }
    }
    $b = 0
    foreach ($label in $order) {
        Clear-Slot $fdbSlot
        [void][IO.Directory]::CreateDirectory($fdbSlot)
        Run-Step $paths[$label] fdb seed "$b-$label-seed"
        Run-Step $paths[$label] fdb verify "$b-$label-verify"
        Warm-Files $fdbSlot
        Run-Step $paths[$label] fdb matrix "$b-$label-matrix" @("$b", "$Samples")
        Warm-Files $tantivySlot
        Run-Step $paths[$labels[0]] tantivy matrix "$b-tantivy-matrix" @("$b", "$Samples")
        $b++
    }
} finally {
    Clear-Slot $fdbSlot
    Clear-Slot $tantivySlot
}
[ordered]@{ utc_end = [DateTimeOffset]::UtcNow.ToString('o'); complete = $true } |
    ConvertTo-Json | Set-Content -LiteralPath (Join-Path $Report 'complete.json')
