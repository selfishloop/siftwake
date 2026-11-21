# 50k streamed ingest with word dictionary and mtime order: memory and CPU of derived caches: in maintain_idle (base) vs background build awaited with wait_for_derived_indexes (fix). Each arm writes into
# an empty temporary folder under data/benchmark-work, which is removed after
# the arm (user decision, 20 Nov); the fixed fdb and sqlite slots are not touched.
param(
    [Parameter(Mandatory)] [string] $BaseExe,
    [Parameter(Mandatory)] [string] $FixExe
)
$ErrorActionPreference = 'Stop'
$root = Resolve-Path (Join-Path $PSScriptRoot '..\..\..')
$out = $PSScriptRoot
$work = Join-Path $root 'data\benchmark-work\fdb-ingest-tmp'
if (Test-Path $work) { throw "temporary folder already exists: $work" }
$env:FDB_BENCH_CORPUS_PATH = 'D:\frunner-corpus\trwiki-100k-cap200k\corpus.payload-bench'
$env:FDB_BENCH_CORPUS_INDEX = Join-Path $root 'docs/benchmarks/trwiki-cap200k-20261029-v3-catalog.json'
$env:FDB_SCALE_DOCUMENTS = '50000'
$env:FDB_BENCH_ORIGINAL_BODIES = '1'
$status = [ordered]@{
    started_utc = (Get-Date).ToUniversalTime().ToString('o')
    corpus_sha256 = (Get-FileHash -LiteralPath $env:FDB_BENCH_CORPUS_PATH).Hash
    catalog_sha256 = (Get-FileHash -LiteralPath $env:FDB_BENCH_CORPUS_INDEX).Hash
    base_exe_sha256 = (Get-FileHash -LiteralPath $BaseExe).Hash
    fix_exe_sha256 = (Get-FileHash -LiteralPath $FixExe).Hash
    engine_head = (& git -C $root rev-parse HEAD)
    order = @('base', 'fix', 'fix', 'base', 'fix', 'base', 'base', 'fix')
}
Remove-Item -ErrorAction SilentlyContinue (Join-Path $out 'ingest.jsonl'), (Join-Path $out 'ingest.stderr')
foreach ($arm in $status.order) {
    New-Item -ItemType Directory $work | Out-Null
    $exe = if ($arm -eq 'base') { $BaseExe } else { $FixExe }
    & $exe $work >> (Join-Path $out 'ingest.jsonl') 2>> (Join-Path $out 'ingest.stderr')
    $code = $LASTEXITCODE
    Remove-Item -Recurse -Force -LiteralPath $work
    if ($code -ne 0) { throw "arm $arm failed" }
}
$status.corpus_sha256_after = (Get-FileHash -LiteralPath $env:FDB_BENCH_CORPUS_PATH).Hash
$status.temporary_removed = -not (Test-Path $work)
$status.finished_utc = (Get-Date).ToUniversalTime().ToString('o')
$status | ConvertTo-Json -Depth 4 | Set-Content (Join-Path $out 'status.json')
