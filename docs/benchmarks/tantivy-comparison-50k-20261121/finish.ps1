# Finishes block 1 after run.ps1 -ResumeSecondSeed stopped: the first Tantivy
# visibility sample of block 1 hit Windows OS 5 (access denied) and the
# script's recovery needs at least one completed sample. Same binary and the
# same steps as run.ps1 Measure-Ready: Tantivy visibility (retried, failures
# kept), then the whole FDB block 1 in its temporary slot, removed after.
param(
    [Parameter(Mandatory)] [string] $Binary,
    [int] $VisibilityAttempts = 5
)
$ErrorActionPreference = 'Stop'
$report = $PSScriptRoot
$root = (Resolve-Path (Join-Path $report '..\..\..')).Path
$work = Join-Path $root 'data\benchmark-work'
$slots = @{ fdb = Join-Path $work 'fdb\tantivy-comparison'; tantivy = Join-Path $work 'tantivy' }
$env:FDB_BENCH_CORPUS_PATH = 'D:\frunner-corpus\trwiki-100k-cap200k\corpus.payload-bench'
$env:FDB_BENCH_CORPUS_INDEX = Join-Path $root 'docs\benchmarks\trwiki-cap200k-20261029-v3-catalog.json'
$env:FDB_SCALE_DOCUMENTS = '50000'
$env:FDB_BENCH_ORIGINAL_BODIES = '1'
$plan = Get-Content -Raw (Join-Path $report 'plan.json') | ConvertFrom-Json
if ((Get-FileHash -LiteralPath $Binary).Hash -ne $plan.binary_sha256) { throw 'binary differs from plan' }
if ((Get-FileHash -LiteralPath $env:FDB_BENCH_CORPUS_PATH).Hash -ne $plan.source_sha256) { throw 'corpus hash' }

function Step($arm, $mode, $tag, $extra = @()) {
    $out = Join-Path $report "$tag.jsonl"; $err = Join-Path $report "$tag.stderr"
    Write-Output "$(Get-Date -Format o) $tag"
    $argsLine = @($arm, $mode, ('"' + $slots[$arm] + '"')) + $extra
    $p = Start-Process -FilePath $Binary -ArgumentList $argsLine -WorkingDirectory $root -PassThru -WindowStyle Hidden -RedirectStandardOutput $out -RedirectStandardError $err
    $p.WaitForExit()
    if ($p.ExitCode -ne 0) { throw "$tag exited $($p.ExitCode): $(Get-Content -Raw $err)" }
}

# Tantivy block 1 visibility; the failed first attempt stays as is.
Move-Item (Join-Path $report '1-tantivy-visibility.stderr') (Join-Path $report '1-tantivy-visibility-failure-0.stderr')
Remove-Item (Join-Path $report '1-tantivy-visibility.jsonl')
for ($a = 1; ; $a++) {
    try { Step tantivy visibility '1-tantivy-visibility'; break }
    catch {
        if ($_.Exception.Message -notmatch 'Access is denied' -or $a -ge $VisibilityAttempts) { throw }
        $partial = Join-Path $report '1-tantivy-visibility.jsonl'
        if ((Get-Item $partial).Length -gt 0) { throw 'partial visibility samples; resume by hand' }
        Move-Item (Join-Path $report '1-tantivy-visibility.stderr') (Join-Path $report "1-tantivy-visibility-failure-$a.stderr")
        Remove-Item $partial
    }
}

# FDB block 1.
if (Test-Path $slots.fdb) { throw 'FDB slot exists' }
[void][IO.Directory]::CreateDirectory($slots.fdb)
Step fdb seed '1-fdb-seed'
Step fdb verify '1-fdb-verify'
$buffer = [byte[]]::new(1MB)
foreach ($file in Get-ChildItem -File -Force -LiteralPath $slots.fdb) {
    $s = [IO.File]::Open($file.FullName, 'Open', 'Read', 'ReadWrite')
    try { while ($s.Read($buffer, 0, $buffer.Length) -gt 0) {} } finally { $s.Dispose() }
}
for ($i = 0; $i -lt 6; $i++) { Step fdb open "1-fdb-open$i" }
Step fdb idle '1-fdb-idle'
Step fdb matrix '1-fdb-matrix' @(1, 12)
Step fdb visibility '1-fdb-visibility'
$files = @(Get-ChildItem -Force -LiteralPath $slots.fdb)
if ($files | Where-Object { $_.PSIsContainer }) { throw 'unexpected directory in FDB slot' }
$files | Remove-Item -Force
Remove-Item -LiteralPath $slots.fdb
[ordered]@{
    utc_end = [DateTimeOffset]::UtcNow.ToString('o')
    finished_by = 'finish.ps1'
    source_unchanged = ((Get-FileHash -LiteralPath $env:FDB_BENCH_CORPUS_PATH).Hash -eq $plan.source_sha256)
    fdb_scratch_removed = -not (Test-Path -LiteralPath $slots.fdb)
    retained_tantivy_bytes = (Get-ChildItem -Force -File -LiteralPath $slots.tantivy | Measure-Object Length -Sum).Sum
} | ConvertTo-Json | Set-Content -Encoding UTF8 -LiteralPath (Join-Path $report 'complete.json')
