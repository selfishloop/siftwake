# SEG05 (base, build without the feature) vs SEG06 (fix, the new default),
# both at 27d26f8 code, 50k streamed ingest plus the
# 41 catalog queries on the database each arm just wrote. Each arm writes
# into an empty temporary folder under data/benchmark-work, which is removed
# after the arm (user decision, 20 Nov); fixed slots are not touched.
param(
    [Parameter(Mandatory)] [string] $BaseIngest,
    [Parameter(Mandatory)] [string] $FixIngest,
    [Parameter(Mandatory)] [string] $BaseQuery,
    [Parameter(Mandatory)] [string] $FixQuery,
    [int] $Samples = 8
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
$order = @('base', 'fix', 'fix', 'base', 'fix', 'base', 'base', 'fix')
$status = [ordered]@{
    started_utc = (Get-Date).ToUniversalTime().ToString('o')
    corpus_sha256 = (Get-FileHash -LiteralPath $env:FDB_BENCH_CORPUS_PATH).Hash
    catalog_sha256 = (Get-FileHash -LiteralPath $catalog).Hash
    base_ingest_sha256 = (Get-FileHash -LiteralPath $BaseIngest).Hash
    fix_ingest_sha256 = (Get-FileHash -LiteralPath $FixIngest).Hash
    base_query_sha256 = (Get-FileHash -LiteralPath $BaseQuery).Hash
    fix_query_sha256 = (Get-FileHash -LiteralPath $FixQuery).Hash
    engine_head = (& git -C $root rev-parse HEAD)
    order = $order
    samples = $Samples
}
Remove-Item -ErrorAction SilentlyContinue (Join-Path $out 'ingest.jsonl'), (Join-Path $out 'ingest.stderr'), (Join-Path $out 'queries.jsonl'), (Join-Path $out 'queries.stderr')
for ($block = 0; $block -lt $order.Count; $block++) {
    $arm = $order[$block]
    New-Item -ItemType Directory $work | Out-Null
    $ingest = if ($arm -eq 'base') { $BaseIngest } else { $FixIngest }
    $query = if ($arm -eq 'base') { $BaseQuery } else { $FixQuery }
    & $ingest $work >> (Join-Path $out 'ingest.jsonl') 2>> (Join-Path $out 'ingest.stderr')
    $code = $LASTEXITCODE
    if ($code -eq 0) {
        & $query measure $work $catalog $arm $Samples $block >> (Join-Path $out 'queries.jsonl') 2>> (Join-Path $out 'queries.stderr')
        $code = $LASTEXITCODE
    }
    Remove-Item -Recurse -Force -LiteralPath $work
    if ($code -ne 0) { throw "arm $arm block $block failed" }
}
$status.corpus_sha256_after = (Get-FileHash -LiteralPath $env:FDB_BENCH_CORPUS_PATH).Hash
$status.temporary_removed = -not (Test-Path $work)
$status.finished_utc = (Get-Date).ToUniversalTime().ToString('o')
$status | ConvertTo-Json -Depth 4 | Set-Content (Join-Path $out 'status.json')

