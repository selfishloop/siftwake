# Regression check for one cleanup step, 50k, default profile.
# 4 arms (ABBA), old (the commit before the step) vs new (the step's tree):
# each arm ingests 50k documents in 100 commit(Vec) batches of 500 into a
# fresh temporary folder, runs maintenance and the derived caches, then reads
# the 41 first-page cases in separate processes with prefix+full (default)
# and substring+full. The folder is removed after every arm.
param(
    [Parameter(Mandatory)] [string] $Step,
    [Parameter(Mandatory)] [string] $Old,
    [Parameter(Mandatory)] [string] $OldEngine,
    [Parameter(Mandatory)] [string] $New,
    [int] $Samples = 8
)
$ErrorActionPreference = 'Stop'
$root = Resolve-Path (Join-Path $PSScriptRoot '..\..\..')
$out = Join-Path $PSScriptRoot $Step
$work = Join-Path $root 'data\benchmark-work\fdb-ingest-tmp'
$catalog = Join-Path $root 'docs\benchmarks\trwiki-cap200k-20261029-v3-catalog.json'
if (Test-Path $work) { throw "temporary folder already exists: $work" }
New-Item -ItemType Directory -Force $out | Out-Null
$env:FDB_BENCH_CORPUS_PATH = 'D:\frunner-corpus\trwiki-100k-cap200k\corpus.payload-bench'
$env:FDB_BENCH_CORPUS_INDEX = $catalog
$env:FDB_SCALE_DOCUMENTS = '50000'
$env:FDB_BENCH_ORIGINAL_BODIES = '1'
$order = @('old', 'new', 'new', 'old')
$configs = @(@('prefix', 'full'), @('substring', 'full'))
$status = [ordered]@{
    step = $Step
    started_utc = (Get-Date).ToUniversalTime().ToString('o')
    corpus_sha256 = (Get-FileHash -LiteralPath $env:FDB_BENCH_CORPUS_PATH).Hash
    catalog_sha256 = (Get-FileHash -LiteralPath $catalog).Hash
    old_sha256 = (Get-FileHash -LiteralPath $Old).Hash
    new_sha256 = (Get-FileHash -LiteralPath $New).Hash
    old_engine = $OldEngine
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
        foreach ($c in $configs) {
            $env:FDB_MATCH = $c[0]
            $env:FDB_HITS = $c[1]
            $label = "$arm/$($c[0])+$($c[1])"
            & $exe read $work $label $block $Samples >> (Join-Path $out 'samples.jsonl') 2>> (Join-Path $out 'stderr.log')
            if ($LASTEXITCODE -ne 0) { throw "read $label block $block failed" }
        }
        Remove-Item -Recurse -Force -LiteralPath $work
    }
} finally {
    Remove-Item Env:FDB_MATCH, Env:FDB_HITS -ErrorAction SilentlyContinue
    if (Test-Path $work) { Remove-Item -Recurse -Force -LiteralPath $work }
}
$status.corpus_sha256_after = (Get-FileHash -LiteralPath $env:FDB_BENCH_CORPUS_PATH).Hash
$status.temporary_removed = -not (Test-Path $work)
$status.finished_utc = (Get-Date).ToUniversalTime().ToString('o')
$status | ConvertTo-Json -Depth 4 | Set-Content (Join-Path $out 'status.json')
