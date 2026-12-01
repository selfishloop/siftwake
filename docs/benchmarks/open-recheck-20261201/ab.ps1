param(
    # Seeds the FDB slot with this binary (the database format is the same for both).
    [Parameter(Mandatory)] [string] $Base,
    [Parameter(Mandatory)] [string] $New,
    [Parameter(Mandatory)] [string] $Tag,
    [int] $Rounds = 10
)

# Paired warm open, 1 Dec: one 50k FDB seed and one Tantivy seed, every file
# read once, then $Rounds rounds of base/new/tantivy opens (the order of base
# and new alternates). Each open is a fresh process: open, first prefix page,
# result checked against the oracle. Slots cleared afterwards, no copies kept.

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
    rounds = $Rounds
} | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $Report 'plan.json')

try {
    foreach ($arm in 'fdb', 'tantivy') {
        Clear-Slot $slots[$arm]
        [void][IO.Directory]::CreateDirectory($slots[$arm])
        Run-Step $bins.base $arm seed "$arm-seed"
        Warm-Files $slots[$arm]
    }
    for ($r = 0; $r -lt $Rounds; $r++) {
        $order = if ($r % 2 -eq 0) { @('base', 'new') } else { @('new', 'base') }
        foreach ($which in $order) { Run-Step $bins[$which] fdb open "$r-$which-open" }
        Run-Step $bins.base tantivy open "$r-tantivy-open"
    }
} finally {
    foreach ($arm in 'fdb', 'tantivy') { Clear-Slot $slots[$arm] }
}

$rows = foreach ($which in 'base', 'new', 'tantivy') {
    $values = 0..($Rounds - 1) | ForEach-Object { Get-Content -Raw (Join-Path $Report "$_-$which-open.jsonl") | ConvertFrom-Json }
    $open = $values.open_ms | Sort-Object
    $first = $values.first_ms | Sort-Object
    $peak = $values | ForEach-Object { $_.memory.os_lifetime_peak_private_commit_bytes / 1MB } | Sort-Object
    [pscustomobject]@{
        arm = $which
        open_p50 = [math]::Round($open[[int]($Rounds / 2)], 2)
        open_min = [math]::Round($open[0], 2)
        first_p50 = [math]::Round($first[[int]($Rounds / 2)], 2)
        first_min = [math]::Round($first[0], 2)
        peak_private_mib_p50 = [math]::Round($peak[[int]($Rounds / 2)], 1)
    }
}
$rows | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $Report 'summary.json')
$rows | Format-Table | Out-String
