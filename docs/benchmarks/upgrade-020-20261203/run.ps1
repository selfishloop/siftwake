# A 0.2.0 database opened by the current engine. The 0.2.0 bench tool seeds
# the first $Documents documents (load + maintenance); the current bench tool
# then runs verify (every document against the corpus), open and a matrix,
# maintenance, and the open and matrix again.
# Slot: data/benchmark-work/fdb/large-comparison, cleared before and after.
param(
    [Parameter(Mandatory)] [string] $Old,
    [Parameter(Mandatory)] [string] $New,
    [int] $Documents = 50000
)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '../../..')).Path
$slot = Join-Path $root 'data\benchmark-work\fdb\large-comparison'
$Report = $PSScriptRoot
$bins = @{ old = (Resolve-Path -LiteralPath $Old).Path; new = (Resolve-Path -LiteralPath $New).Path }

$env:FDB_BENCH_CORPUS_PATH = 'D:\frunner-corpus\trwiki-100k-cap200k\corpus.payload-bench'
$env:FDB_BENCH_CORPUS_INDEX = Join-Path $root 'docs/benchmarks/trwiki-cap200k-20261029-v3-catalog.json'
$env:FDB_SCALE_DOCUMENTS = "$Documents"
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
function Run-Step($which, $mode, $name, [string[]] $extra = @()) {
    Write-Host "$(Get-Date -Format o) $name"
    $stdout = Join-Path $Report "$name.jsonl"
    $stderr = Join-Path $Report "$name.stderr"
    $p = Start-Process -FilePath $bins[$which] -ArgumentList (@('fdb', $mode, ('"' + $slot + '"')) + $extra) `
        -WorkingDirectory $root -PassThru -WindowStyle Hidden -RedirectStandardOutput $stdout -RedirectStandardError $stderr
    $p.WaitForExit()
    Write-Host "  exit $($p.ExitCode)"
    return $p.ExitCode
}
function List-Files($name) {
    Get-ChildItem -File -Force -LiteralPath $slot | Sort-Object Name | ForEach-Object {
        [ordered]@{ name = $_.Name; bytes = $_.Length }
    } | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $Report "$name.files.json")
}

[ordered]@{
    documents = $Documents
    old_sha256 = (Get-FileHash -LiteralPath $bins.old).Hash
    new_sha256 = (Get-FileHash -LiteralPath $bins.new).Hash
    engine_head = (& git -C $root rev-parse HEAD)
    utc_start = [DateTimeOffset]::UtcNow.ToString('o')
} | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $Report 'plan.json')

try {
    Clear-Slot
    [void][IO.Directory]::CreateDirectory($slot)
    if ((Run-Step old seed 'old-seed') -ne 0) { throw 'old seed failed' }
    List-Files 'after-old-seed'
    [void](Run-Step new verify 'new-verify')
    [void](Run-Step new open 'new-open')
    [void](Run-Step new matrix 'new-matrix' @('0', '2'))
    List-Files 'after-new'
    # Maintenance (maintain_idle + wait for derived indexes), then search again.
    [void](Run-Step new large-maintain 'new-maintain')
    List-Files 'after-maintain'
    [void](Run-Step new matrix 'new-matrix-after-maintain' @('1', '2'))
    [void](Run-Step new open 'new-open-after-maintain')
} finally {
    Clear-Slot
}
