# Large-document support, 50k, default profile.
# 1. Regression: 8 arms (ABBA + BAAB), 14a8b5a vs new, each a fresh
#    temporary folder (user decision, 20 Nov): 50k documents in 100
#    commit(Vec) batches of 500, maintain_idle and derived caches; then in a
#    new process sealed and strict open and first-page rounds of the 41 cases.
# 2. New only, 2 arms: the same 50k plus 2, 8 and 32 MiB documents joined in
#    memory from consecutive corpus bodies (no corpus file is written), sorted
#    first in key order so first pages verify them first; then the same read.
# The folder is removed after every arm.
param(
    [Parameter(Mandatory)] [string] $Old,
    [Parameter(Mandatory)] [string] $New,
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
$order = @('old', 'new', 'new', 'old', 'new', 'old', 'old', 'new', 'new+large', 'new+large')
$status = [ordered]@{
    started_utc = (Get-Date).ToUniversalTime().ToString('o')
    corpus_sha256 = (Get-FileHash -LiteralPath $env:FDB_BENCH_CORPUS_PATH).Hash
    catalog_sha256 = (Get-FileHash -LiteralPath $catalog).Hash
    old_sha256 = (Get-FileHash -LiteralPath $Old).Hash
    new_sha256 = (Get-FileHash -LiteralPath $New).Hash
    old_engine = '14a8b5a'
    new_engine_head = (& git -C $root rev-parse HEAD)
    new_engine_dirty = [bool](& git -C $root status --porcelain -- src Cargo.toml)
    order = $order
    samples = $Samples
}
Remove-Item -ErrorAction SilentlyContinue (Join-Path $out 'ingest.jsonl'), (Join-Path $out 'samples.jsonl'), (Join-Path $out 'stderr.log')
try {
    for ($block = 0; $block -lt $order.Count; $block++) {
        $arm = $order[$block]
        $exe = if ($arm -eq 'old') { $Old } else { $New }
        New-Item -ItemType Directory $work | Out-Null
        & $exe ingest $work $arm $block >> (Join-Path $out 'ingest.jsonl') 2>> (Join-Path $out 'stderr.log')
        if ($LASTEXITCODE -ne 0) { throw "ingest $arm block $block failed" }
        if ($arm -eq 'new+large') {
            & $exe addlarge $work >> (Join-Path $out 'ingest.jsonl') 2>> (Join-Path $out 'stderr.log')
            if ($LASTEXITCODE -ne 0) { throw "addlarge block $block failed" }
        }
        & $exe read $work $arm $block $Samples >> (Join-Path $out 'samples.jsonl') 2>> (Join-Path $out 'stderr.log')
        if ($LASTEXITCODE -ne 0) { throw "read $arm block $block failed" }
        Remove-Item -Recurse -Force -LiteralPath $work
    }
} finally {
    if (Test-Path $work) { Remove-Item -Recurse -Force -LiteralPath $work }
}
$status.corpus_sha256_after = (Get-FileHash -LiteralPath $env:FDB_BENCH_CORPUS_PATH).Hash
$status.temporary_removed = -not (Test-Path $work)
$status.finished_utc = (Get-Date).ToUniversalTime().ToString('o')
$status | ConvertTo-Json -Depth 4 | Set-Content (Join-Path $out 'status.json')
