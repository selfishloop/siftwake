param([Parameter(Mandatory)] [string] $Safe, [Parameter(Mandatory)] [string] $Native, [int] $Rounds = 4)

# Tantivy matrix with lz4_flex safe-decode (feature unified on by the bench
# tool and engine) and without it (Tantivy's own setting). One Tantivy seed,
# then matrices in the order safe, native, native, safe, $Rounds times.
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '../../..')).Path
$slot = Join-Path $root 'data\benchmark-work\tantivy'
$Report = Join-Path $PSScriptRoot 'tantivy-decoder'
if (Test-Path -LiteralPath $Report) { throw "Report exists: $Report" }
[void][IO.Directory]::CreateDirectory($Report)
$bins = @{ safe = (Resolve-Path $Safe).Path; native = (Resolve-Path $Native).Path }
$env:FDB_BENCH_CORPUS_PATH = 'D:\frunner-corpus\trwiki-100k-cap200k\corpus.payload-bench'
$env:FDB_BENCH_CORPUS_INDEX = Join-Path $root 'docs/benchmarks/trwiki-cap200k-20261029-v3-catalog.json'
$env:FDB_SCALE_DOCUMENTS = '50000'
$env:FDB_BENCH_ORIGINAL_BODIES = '1'
$env:BENCH_MATCH = 'prefix'
$env:BENCH_ORACLE = Join-Path $Report 'oracle-prefix.json'
function Clear-Slot { if (Test-Path $slot) { Get-ChildItem -Force -File -LiteralPath $slot | Remove-Item -Force } }
function Run-Step($which, $mode, $name, [string[]] $extra = @()) {
    $p = Start-Process -FilePath $bins[$which] -ArgumentList (@('tantivy', $mode, ('"' + $slot + '"')) + $extra) -WorkingDirectory $root `
        -PassThru -WindowStyle Hidden -RedirectStandardOutput (Join-Path $Report "$name.jsonl") -RedirectStandardError (Join-Path $Report "$name.stderr")
    $p.WaitForExit()
    if ($p.ExitCode -ne 0) { throw "$name exited $($p.ExitCode)" }
}
try {
    Clear-Slot
    [void][IO.Directory]::CreateDirectory($slot)
    Run-Step safe seed 'seed'
    $b = 0
    for ($r = 0; $r -lt $Rounds; $r++) {
        foreach ($which in 'safe', 'native', 'native', 'safe') { Run-Step $which matrix "$b-$which-matrix" @("$b", '12'); $b++ }
    }
} finally { Clear-Slot }
