param([string] $Exe, [string] $Out)
$ErrorActionPreference = 'Stop'
$root = 'C:\Users\Serkan\Documents\ChatGPT\fdb'
$slot = Join-Path $root 'data\benchmark-work\fdb\large-comparison'
[void][IO.Directory]::CreateDirectory($Out)
$env:FDB_BENCH_CORPUS_PATH = 'D:\frunner-corpus\trwiki-100k-cap200k\corpus.payload-bench'
$env:FDB_BENCH_CORPUS_INDEX = Join-Path $root 'docs/benchmarks/trwiki-cap200k-20261029-v3-catalog.json'
$env:FDB_SCALE_DOCUMENTS = '50000'
$env:FDB_BENCH_ORIGINAL_BODIES = '1'
$env:BENCH_MATCH = 'prefix'
$env:BENCH_ORACLE = Join-Path $Out 'oracle.json'
Remove-Item Env:BENCH_LARGE -ErrorAction SilentlyContinue
function Clear-Slot { if (Test-Path -LiteralPath $slot) { Get-ChildItem -Force -LiteralPath $slot | ForEach-Object { if ($_.PSIsContainer) { throw 'dir' }; Remove-Item -LiteralPath $_.FullName -Force } } }
function Run-Step($mode, $name, [string[]] $extra = @()) {
    $p = Start-Process -FilePath $Exe -ArgumentList (@('fdb', $mode, ('"' + $slot + '"')) + $extra) -WorkingDirectory $root -PassThru -WindowStyle Hidden `
        -RedirectStandardOutput (Join-Path $Out "$name.jsonl") -RedirectStandardError (Join-Path $Out "$name.stderr")
    $p.WaitForExit(); if ($p.ExitCode -ne 0) { throw "$name exited $($p.ExitCode)" }
}
try {
    Clear-Slot; [void][IO.Directory]::CreateDirectory($slot)
    Run-Step seed seed
    for ($i = 0; $i -lt 3; $i++) { Run-Step large "large$i" @("$i") }
    Run-Step large-maintain maintain
} finally { Clear-Slot }
