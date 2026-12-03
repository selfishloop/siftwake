# Engine peak while committing the 2, 8 and 32 MiB documents, per binary.
# For each label=path: seed 50k (load + maintenance), then `large 0`,
# `large 1`, `large 2`. Slot: data/benchmark-work/fdb/large-comparison,
# cleared before each binary and at the end. No database copies are kept.
param(
    [Parameter(Mandatory)] [string[]] $Bins,
    [Parameter(Mandatory)] [string] $Tag
)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '../../..')).Path
$slot = Join-Path $root 'data\benchmark-work\fdb\large-comparison'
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

function Clear-Slot {
    if (-not (Test-Path -LiteralPath $slot)) { return }
    foreach ($file in Get-ChildItem -Force -LiteralPath $slot) {
        if ($file.PSIsContainer) { throw "Unexpected subdirectory $($file.FullName)" }
        Remove-Item -LiteralPath $file.FullName -Force
    }
}
function Run-Step($exe, $mode, $name, [string[]] $extra = @()) {
    Write-Host "$(Get-Date -Format o) $name"
    $p = Start-Process -FilePath $exe -ArgumentList (@('fdb', $mode, ('"' + $slot + '"')) + $extra) `
        -WorkingDirectory $root -PassThru -WindowStyle Hidden `
        -RedirectStandardOutput (Join-Path $Report "$name.jsonl") -RedirectStandardError (Join-Path $Report "$name.stderr")
    $p.WaitForExit()
    if ($p.ExitCode -ne 0) { throw "$name exited $($p.ExitCode)" }
}

$plan = @()
try {
    foreach ($pair in $Bins) {
        $label, $path = $pair -split '=', 2
        $exe = (Resolve-Path -LiteralPath $path).Path
        $plan += [ordered]@{ label = $label; sha256 = (Get-FileHash -LiteralPath $exe).Hash }
        Clear-Slot
        [void][IO.Directory]::CreateDirectory($slot)
        Run-Step $exe seed "$label-seed"
        for ($i = 0; $i -lt 3; $i++) { Run-Step $exe large "$label-large$i" @("$i") }
    }
} finally {
    Clear-Slot
    $plan | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $Report 'plan.json')
}
