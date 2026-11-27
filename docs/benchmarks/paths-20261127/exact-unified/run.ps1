# Exact search before (4121b0f, path a = search) and after unification
# (path a = search, path b = search_cancellable, now the same code): one 50k
# database ingested once, 12 arms in the order below, each its own process,
# 4 rounds of 41 cases x offsets 0/2000/4046 with Count::Exact. Samples go to
# <binary>-<arm>.jsonl. The folder is removed at the end.
param(
    [Parameter(Mandatory)] [string] $Ingest,
    [Parameter(Mandatory)] [string] $Old,
    [Parameter(Mandatory)] [string] $New,
    [int] $Samples = 4
)
$ErrorActionPreference = 'Stop'
$root = Resolve-Path (Join-Path $PSScriptRoot '..\..\..\..')
$out = $PSScriptRoot
$work = Join-Path $root 'data\benchmark-work\fdb-ingest-tmp'
if (Test-Path $work) { throw "temporary folder already exists: $work" }
$env:FDB_BENCH_CORPUS_PATH = 'D:\frunner-corpus\trwiki-100k-cap200k\corpus.payload-bench'
$env:FDB_BENCH_CORPUS_INDEX = Join-Path $root 'docs\benchmarks\trwiki-cap200k-20261029-v3-catalog.json'
$env:FDB_SCALE_DOCUMENTS = '50000'
$env:FDB_BENCH_ORIGINAL_BODIES = '1'
$order = @(@('old', 'a'), @('new', 'a'), @('new', 'b'), @('new', 'b'), @('new', 'a'), @('old', 'a')) * 2
Get-ChildItem $out -Filter '*.jsonl' | Remove-Item
Remove-Item -ErrorAction SilentlyContinue (Join-Path $out 'stderr.log')
try {
    New-Item -ItemType Directory $work | Out-Null
    & $Ingest ingest $work 'shared' 0 >> (Join-Path $out 'ingest.jsonl') 2>> (Join-Path $out 'stderr.log')
    if ($LASTEXITCODE -ne 0) { throw 'ingest failed' }
    for ($block = 0; $block -lt $order.Count; $block++) {
        $bin, $arm = $order[$block]
        $exe = if ($bin -eq 'old') { $Old } else { $New }
        & $exe exact $work $arm $block $Samples >> (Join-Path $out "$bin-$arm.jsonl") 2>> (Join-Path $out 'stderr.log')
        if ($LASTEXITCODE -ne 0) { throw "$bin $arm block $block failed" }
    }
} finally {
    if (Test-Path $work) { Remove-Item -Recurse -Force -LiteralPath $work }
}
