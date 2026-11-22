# search_sorted("size", Desc and Asc) with the SWSRT001 field cache ("cache")
# and without it ("none"), on one 50k database with the default profile. The
# corpus has no size; the bench gives each document a deterministic one.
# One ingest into the temporary folder (user decision, 20 Nov), then 8 arms:
# a "none" arm deletes the derived .sort-*.idx files first, a "cache" arm
# registers the field and lets maintenance build them. The folder is removed
# after.
param(
    [Parameter(Mandatory)] [string] $Bench,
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
$order = @('none', 'cache', 'cache', 'none', 'cache', 'none', 'none', 'cache')
$status = [ordered]@{
    started_utc = (Get-Date).ToUniversalTime().ToString('o')
    corpus_sha256 = (Get-FileHash -LiteralPath $env:FDB_BENCH_CORPUS_PATH).Hash
    catalog_sha256 = (Get-FileHash -LiteralPath $catalog).Hash
    bench_sha256 = (Get-FileHash -LiteralPath $Bench).Hash
    engine_head = (& git -C $root rev-parse HEAD)
    engine_dirty = [bool](& git -C $root status --porcelain -- src Cargo.toml)
    order = $order
    samples = $Samples
}
Remove-Item -ErrorAction SilentlyContinue (Join-Path $out 'ingest.jsonl'), (Join-Path $out 'samples.jsonl'), (Join-Path $out 'stderr.log')
New-Item -ItemType Directory $work | Out-Null
try {
    & $Bench ingest $work >> (Join-Path $out 'ingest.jsonl') 2>> (Join-Path $out 'stderr.log')
    if ($LASTEXITCODE -ne 0) { throw 'ingest failed' }
    for ($block = 0; $block -lt $order.Count; $block++) {
        $arm = $order[$block]
        if ($arm -eq 'none') {
            Get-ChildItem -LiteralPath $work -Filter '*.sort-*.idx' | Remove-Item -Force
        }
        & $Bench sorted $work $arm $Samples $block >> (Join-Path $out 'samples.jsonl') 2>> (Join-Path $out 'stderr.log')
        if ($LASTEXITCODE -ne 0) { throw "arm $arm block $block failed" }
    }
} finally {
    Remove-Item -Recurse -Force -LiteralPath $work
}
$status.corpus_sha256_after = (Get-FileHash -LiteralPath $env:FDB_BENCH_CORPUS_PATH).Hash
$status.temporary_removed = -not (Test-Path $work)
$status.finished_utc = (Get-Date).ToUniversalTime().ToString('o')
$status | ConvertTo-Json -Depth 4 | Set-Content (Join-Path $out 'status.json')
