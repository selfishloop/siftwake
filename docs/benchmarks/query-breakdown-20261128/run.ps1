param(
    [Parameter(Mandatory)] [string] $Binary,
    [int] $Reps = 40
)

# Prefix query breakdown, 28 Nov: the same 50k seed as the large-document
# comparison, probe variants (first page / exact, full / keys, limit 1 / 50).
# Order: Siftwake, Tantivy, Siftwake again, then Siftwake after merging runs.
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '../../..')).Path
$work = (Resolve-Path -LiteralPath (Join-Path $root 'data/benchmark-work')).Path
$binaryPath = (Resolve-Path -LiteralPath $Binary).Path
$fdbSlot = Join-Path $work 'fdb\large-comparison'
$tantivySlot = Join-Path $work 'tantivy'
$report = $PSScriptRoot

$env:FDB_BENCH_CORPUS_PATH = 'D:\frunner-corpus\trwiki-100k-cap200k\corpus.payload-bench'
$env:FDB_BENCH_CORPUS_INDEX = Join-Path $root 'docs/benchmarks/trwiki-cap200k-20261029-v3-catalog.json'
$env:FDB_SCALE_DOCUMENTS = '50000'
$env:FDB_BENCH_ORIGINAL_BODIES = '1'
$env:BENCH_MATCH = 'prefix'
Remove-Item Env:BENCH_LARGE -ErrorAction SilentlyContinue
if ((Get-FileHash -LiteralPath $env:FDB_BENCH_CORPUS_PATH).Hash -ne '881756DA400952500BA871F6C7BA8FF8D17E5348E5975420BC5CD90952A7CF12') {
    throw 'Unexpected corpus hash'
}
[ordered]@{
    utc_start = [DateTimeOffset]::UtcNow.ToString('o')
    reps = $Reps
    binary_sha256 = (Get-FileHash -LiteralPath $binaryPath).Hash
    engine_head = (& git -C $root rev-parse HEAD)
} | ConvertTo-Json | Set-Content -Encoding UTF8 -LiteralPath (Join-Path $report 'plan.json')

function Clear-Slot($path) {
    if (-not (Test-Path -LiteralPath $path)) { return }
    foreach ($file in Get-ChildItem -Force -LiteralPath $path) {
        if ($file.PSIsContainer) { throw "Unexpected subdirectory $($file.FullName)" }
        Remove-Item -LiteralPath $file.FullName -Force
    }
    if ($path -eq $fdbSlot) { Remove-Item -LiteralPath $path }
}
function Warm($path) {
    $buffer = [byte[]]::new(1MB)
    foreach ($file in Get-ChildItem -File -Force -LiteralPath $path) {
        $s = [IO.File]::Open($file.FullName, 'Open', 'Read', 'ReadWrite')
        try { while ($s.Read($buffer, 0, $buffer.Length) -gt 0) {} } finally { $s.Dispose() }
    }
}
function Step($arm, $mode, $slot, $tag, [string[]] $extra = @()) {
    Write-Output "$(Get-Date -Format o) $tag"
    $p = Start-Process -FilePath $binaryPath -ArgumentList (@($arm, $mode, ('"' + $slot + '"')) + $extra) `
        -WorkingDirectory $root -PassThru -WindowStyle Hidden `
        -RedirectStandardOutput (Join-Path $report "$tag.jsonl") -RedirectStandardError (Join-Path $report "$tag.stderr")
    $p.WaitForExit()
    if ($p.ExitCode -ne 0) { throw "$tag exited $($p.ExitCode): $(Get-Content -Raw (Join-Path $report "$tag.stderr"))" }
}
function Seed($arm, $slot) {
    Clear-Slot $slot
    [void][IO.Directory]::CreateDirectory($slot)
    for ($a = 0; ; $a++) {
        try { Step $arm seed $slot "$arm-seed$a"; break }
        catch {
            if ($arm -ne 'tantivy' -or $a -ge 3 -or $_.Exception.Message -notmatch 'Access is denied') { throw }
            Clear-Slot $slot; [void][IO.Directory]::CreateDirectory($slot)
        }
    }
    Warm $slot
}

Seed fdb $fdbSlot
Step fdb probe $fdbSlot 'probe-fdb-a' @("$Reps")
Seed tantivy $tantivySlot
Step tantivy probe $tantivySlot 'probe-tantivy' @("$Reps")
Warm $fdbSlot
Step fdb probe $fdbSlot 'probe-fdb-b' @("$Reps")
Step fdb merge-all $fdbSlot 'merge-all'
Warm $fdbSlot
Step fdb probe $fdbSlot 'probe-fdb-merged' @("$Reps")
Clear-Slot $fdbSlot
Clear-Slot $tantivySlot
