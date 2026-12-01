param(
    [Parameter(Mandatory)] [string] $Binary,
    [Parameter(Mandatory)] [string] $Tag,
    [string[]] $Arms = @('fdb', 'tantivy'),
    [int] $Opens = 6
)

# Warm open recheck, 1 Dec: per arm seed (50k, original bodies, includes
# maintenance) -> read every file once -> $Opens opens with the first prefix
# result. Same open mode as three-engine-20261128. Slots are the comparison
# slots only; cleared before each seed and after the run, no copies kept.

$ErrorActionPreference = 'Stop'
$root = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '../../..')).Path
$work = (Resolve-Path -LiteralPath (Join-Path $root 'data/benchmark-work')).Path
$binaryPath = (Resolve-Path -LiteralPath $Binary).Path
$fdbSlot = Join-Path $work 'fdb\large-comparison'
$tantivySlot = Join-Path $work 'tantivy'
$slots = @{ 'fdb' = $fdbSlot; 'tantivy' = $tantivySlot }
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

function Run-Step($arm, $mode, $name) {
    $stdout = Join-Path $Report "$name.jsonl"
    $stderr = Join-Path $Report "$name.stderr"
    $p = Start-Process -FilePath $binaryPath -ArgumentList @($arm, $mode, ('"' + $slots[$arm] + '"')) `
        -WorkingDirectory $root -PassThru -WindowStyle Hidden -RedirectStandardOutput $stdout -RedirectStandardError $stderr
    $p.WaitForExit()
    if ($p.ExitCode -ne 0) { throw "$name exited $($p.ExitCode): $(Get-Content -Raw -LiteralPath $stderr)" }
}

try {
    foreach ($arm in $Arms) {
        Clear-Slot $slots[$arm]
        [void][IO.Directory]::CreateDirectory($slots[$arm])
        Run-Step $arm seed "$arm-seed"
        Get-ChildItem -File -Force -LiteralPath $slots[$arm] |
            Select-Object Name, Length | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $Report "$arm-files.json")
        Warm-Files $slots[$arm]
        for ($i = 0; $i -lt $Opens; $i++) { Run-Step $arm open "$arm-open$i" }
    }
} finally {
    foreach ($arm in $Arms) { Clear-Slot $slots[$arm] }
}
