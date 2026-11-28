param(
    [Parameter(Mandatory)] [string] $Binary,
    [Parameter(Mandatory)] [string] $Out,
    [int] $Reps = 20,
    [switch] $Seed,
    [string] $Match = "prefix"
)
$ErrorActionPreference = 'Stop'
$root = 'C:\Users\Serkan\Documents\ChatGPT\fdb'
$slot = Join-Path $root 'data\benchmark-work\fdb\large-comparison'
$env:FDB_BENCH_CORPUS_PATH = 'D:\frunner-corpus\trwiki-100k-cap200k\corpus.payload-bench'
$env:FDB_BENCH_CORPUS_INDEX = Join-Path $root 'docs/benchmarks/trwiki-cap200k-20261029-v3-catalog.json'
$env:FDB_SCALE_DOCUMENTS = '50000'
$env:FDB_BENCH_ORIGINAL_BODIES = '1'
$env:BENCH_MATCH = $Match
Remove-Item Env:BENCH_LARGE -ErrorAction SilentlyContinue
function Step($mode, [string[]] $extra, $stdout) {
    $p = Start-Process -FilePath $Binary -ArgumentList (@('fdb', $mode, ('"' + $slot + '"')) + $extra) `
        -WorkingDirectory $root -PassThru -WindowStyle Hidden `
        -RedirectStandardOutput $stdout -RedirectStandardError "$stdout.stderr"
    $p.WaitForExit()
    if ($p.ExitCode -ne 0) { throw "$mode exited $($p.ExitCode): $(Get-Content -Raw "$stdout.stderr")" }
}
if ($Seed) {
    if (Test-Path -LiteralPath $slot) {
        foreach ($f in Get-ChildItem -Force -LiteralPath $slot) {
            if ($f.PSIsContainer) { throw "Unexpected subdirectory $($f.FullName)" }
            Remove-Item -LiteralPath $f.FullName -Force
        }
    } else { [void][IO.Directory]::CreateDirectory($slot) }
    Step seed @() "$Out.seed.jsonl"
}
$buffer = [byte[]]::new(1MB)
foreach ($file in Get-ChildItem -File -Force -LiteralPath $slot) {
    $s = [IO.File]::Open($file.FullName, 'Open', 'Read', 'ReadWrite')
    try { while ($s.Read($buffer, 0, $buffer.Length) -gt 0) {} } finally { $s.Dispose() }
}
Step probe @("$Reps") $Out
