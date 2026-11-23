# Search speed before (e7df2f8) and after the single-search API change, on
# one 50k database with the default profile: key order fast (first page) and
# exact, newest first (mtime) and smallest first (size). The corpus has no
# mtime or size; the bench gives each document deterministic ones.
# One ingest with the new build into the temporary folder (user decision,
# 20 Nov), which lists mtime and size and builds their order caches; then 8
# read-only arms (ABBA + BAAB). The folder is removed after.
param(
    [Parameter(Mandatory)] [string] $Old,
    [Parameter(Mandatory)] [string] $New,
    [int] $Samples = 12
)
$ErrorActionPreference = 'Stop'
$root = Resolve-Path (Join-Path $PSScriptRoot '..\..\..')
$out = $PSScriptRoot
$work = Join-Path $root 'data\benchmark-work\fdb-ingest-tmp'
$catalog = Join-Path $root 'docs\benchmarks\trwiki-cap200k-20261029-v3-catalog.json'
if (Test-Path $work) { throw "temporary folder already exists: $work" }
$env:FDB_BENCH_CORPUS_PATH = 'D:\frunner-corpus\trwiki-100k-cap200k\corpus.payload-bench'
$env:FDB_BENCH_CORPUS_INDEX = $catalog
$env:FDB_SCALE_DOCUMENTS = '50000'
$env:FDB_BENCH_ORIGINAL_BODIES = '1'
$order = @('old', 'new', 'new', 'old', 'new', 'old', 'old', 'new')
$status = [ordered]@{
    started_utc = (Get-Date).ToUniversalTime().ToString('o')
    corpus_sha256 = (Get-FileHash -LiteralPath $env:FDB_BENCH_CORPUS_PATH).Hash
    catalog_sha256 = (Get-FileHash -LiteralPath $catalog).Hash
    old_sha256 = (Get-FileHash -LiteralPath $Old).Hash
    new_sha256 = (Get-FileHash -LiteralPath $New).Hash
    old_engine = 'e7df2f8'
    new_engine_head = (& git -C $root rev-parse HEAD)
    new_engine_dirty = [bool](& git -C $root status --porcelain -- src Cargo.toml)
    order = $order
    samples = $Samples
}
Remove-Item -ErrorAction SilentlyContinue (Join-Path $out 'ingest.jsonl'), (Join-Path $out 'samples.jsonl'), (Join-Path $out 'stderr.log')
New-Item -ItemType Directory $work | Out-Null
try {
    & $New ingest $work >> (Join-Path $out 'ingest.jsonl') 2>> (Join-Path $out 'stderr.log')
    if ($LASTEXITCODE -ne 0) { throw 'ingest failed' }
    for ($block = 0; $block -lt $order.Count; $block++) {
        $arm = $order[$block]
        $exe = if ($arm -eq 'old') { $Old } else { $New }
        & $exe measure $work $arm $Samples $block >> (Join-Path $out 'samples.jsonl') 2>> (Join-Path $out 'stderr.log')
        if ($LASTEXITCODE -ne 0) { throw "arm $arm block $block failed" }
    }
} finally {
    Remove-Item -Recurse -Force -LiteralPath $work
}
$status.corpus_sha256_after = (Get-FileHash -LiteralPath $env:FDB_BENCH_CORPUS_PATH).Hash
$status.temporary_removed = -not (Test-Path $work)
$status.finished_utc = (Get-Date).ToUniversalTime().ToString('o')
$status | ConvertTo-Json -Depth 4 | Set-Content (Join-Path $out 'status.json')
