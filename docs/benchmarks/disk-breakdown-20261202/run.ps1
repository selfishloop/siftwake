# Disk breakdown at 50k: seed Siftwake once and Tantivy in word and substring
# mode, list every file with its size, clear the slots. Slots:
# data/benchmark-work/fdb/large-comparison and data/benchmark-work/tantivy.
param([Parameter(Mandatory)] [string] $Binary)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '../../..')).Path
$work = (Resolve-Path -LiteralPath (Join-Path $root 'data/benchmark-work')).Path
$fdbSlot = Join-Path $work 'fdb\large-comparison'
$tantivySlot = Join-Path $work 'tantivy'
$Binary = (Resolve-Path -LiteralPath $Binary).Path
$Report = $PSScriptRoot

$env:FDB_BENCH_CORPUS_PATH = 'D:\frunner-corpus\trwiki-100k-cap200k\corpus.payload-bench'
$env:FDB_BENCH_CORPUS_INDEX = Join-Path $root 'docs/benchmarks/trwiki-cap200k-20261029-v3-catalog.json'
$env:FDB_SCALE_DOCUMENTS = '50000'
$env:FDB_BENCH_ORIGINAL_BODIES = '1'
Remove-Item Env:BENCH_LARGE -ErrorAction SilentlyContinue
Remove-Item Env:BENCH_ORACLE -ErrorAction SilentlyContinue

function Clear-Slot($path) {
    if (-not (Test-Path -LiteralPath $path)) { return }
    $resolved = (Resolve-Path -LiteralPath $path).Path
    if ($resolved -notin @($fdbSlot, $tantivySlot)) { throw "Unexpected slot $resolved" }
    foreach ($file in Get-ChildItem -Force -LiteralPath $resolved) {
        if ($file.PSIsContainer) { throw "Unexpected subdirectory $($file.FullName)" }
        Remove-Item -LiteralPath $file.FullName -Force
    }
}
function Run-Seed($arm, $match, $name) {
    $slot = if ($arm -eq 'tantivy') { $tantivySlot } else { $fdbSlot }
    $env:BENCH_MATCH = $match
    for ($attempt = 1; ; $attempt++) {
        Clear-Slot $slot
        [void][IO.Directory]::CreateDirectory($slot)
        $stdout = Join-Path $Report "$name.jsonl"
        $stderr = Join-Path $Report "$name.stderr"
        Write-Output "$(Get-Date -Format o) $name attempt $attempt"
        $p = Start-Process -FilePath $Binary -ArgumentList @($arm, 'seed', ('"' + $slot + '"')) `
            -WorkingDirectory $root -PassThru -WindowStyle Hidden -RedirectStandardOutput $stdout -RedirectStandardError $stderr
        $p.WaitForExit()
        if ($p.ExitCode -eq 0) { break }
        Add-Content -LiteralPath (Join-Path $Report 'retries.log') "$name$attempt exit $($p.ExitCode): $(Get-Content -Raw -LiteralPath $stderr)"
        if ($attempt -ge 3) { throw "$name failed" }
    }
    Get-ChildItem -File -Force -LiteralPath $slot | Sort-Object Name | ForEach-Object {
        [ordered]@{ name = $_.Name; bytes = $_.Length }
    } | ConvertTo-Json -Depth 3 | Set-Content -LiteralPath (Join-Path $Report "$name.files.json")
    Clear-Slot $slot
}

[ordered]@{
    binary_sha256 = (Get-FileHash -LiteralPath $Binary).Hash
    engine_head = (& git -C $root rev-parse HEAD)
    utc_start = [DateTimeOffset]::UtcNow.ToString('o')
} | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $Report 'plan.json')

Run-Seed fdb word fdb-seed
Run-Seed tantivy word tantivy-word-seed
Run-Seed tantivy substring tantivy-substring-seed
