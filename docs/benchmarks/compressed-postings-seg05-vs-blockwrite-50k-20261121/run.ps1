# SEG05 (base) vs SEG06 with block-buffered writes (fix), both at d659c62,
# 50k streamed ingest. Query results and timings were measured in the earlier
# 8-arm run; reading code is unchanged since. Each arm records a digest of its
# .idx files. Each arm writes into an empty temporary folder under
# data/benchmark-work, removed after the arm (user decision, 20 Nov).
param(
    [Parameter(Mandatory)] [string] $BaseIngest,
    [Parameter(Mandatory)] [string] $FixIngest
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
    engine_head = (& git -C $root rev-parse HEAD)
    order = $order
}
Remove-Item -ErrorAction SilentlyContinue (Join-Path $out 'ingest.jsonl'), (Join-Path $out 'ingest.stderr'), (Join-Path $out 'idx-digests.jsonl')
for ($block = 0; $block -lt $order.Count; $block++) {
    $arm = $order[$block]
    New-Item -ItemType Directory $work | Out-Null
    $ingest = if ($arm -eq 'base') { $BaseIngest } else { $FixIngest }
    & $ingest $work >> (Join-Path $out 'ingest.jsonl') 2>> (Join-Path $out 'ingest.stderr')
    $code = $LASTEXITCODE
    if ($code -eq 0) {
        $idx = Get-ChildItem -LiteralPath $work -Filter 'run-*.idx' | Where-Object { $_.Name -notmatch '\.(seal|records04|words|order)\.idx$' } | Sort-Object Name
        $digest = [ordered]@{
            arm = $arm; block = $block
            files = $idx.Count
            bytes = ($idx | Measure-Object Length -Sum).Sum
            sha256 = ($idx | ForEach-Object { (Get-FileHash -LiteralPath $_.FullName).Hash }) -join ','
        }
        $digest | ConvertTo-Json -Compress >> (Join-Path $out 'idx-digests.jsonl')
    }
    Remove-Item -Recurse -Force -LiteralPath $work
    if ($code -ne 0) { throw "arm $arm block $block failed" }
}
$status.corpus_sha256_after = (Get-FileHash -LiteralPath $env:FDB_BENCH_CORPUS_PATH).Hash
$status.temporary_removed = -not (Test-Path $work)
$status.finished_utc = (Get-Date).ToUniversalTime().ToString('o')
$status | ConvertTo-Json -Depth 4 | Set-Content (Join-Path $out 'status.json')
