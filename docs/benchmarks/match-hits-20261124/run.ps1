# Match modes and keys-only hits, 50k, default profile.
# 1. Regression, 8 arms (ABBA + BAAB), b73db2a vs new: each arm a fresh
#    temporary folder (user decision, 20 Nov): 50k documents in 100
#    commit(Vec) batches of 500, maintenance and derived caches; then, each in
#    a new process, first-page rounds of the 41 cases. The old build has
#    substring matching with full hits only; the new build reads with
#    substring+full (the old behaviour), prefix+full and prefix+keys.
# 2. Worst case, new only, 2 arms: the same 50k plus 2, 8 and 32 MiB
#    documents joined in memory from consecutive corpus bodies (no corpus
#    file is written), sorted first in key order; read with substring+full,
#    substring+keys, prefix+full and prefix+keys.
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
$order = @('old', 'new', 'new', 'old', 'new', 'old', 'old', 'new', 'large', 'large')
$normal = @(@('substring', 'full'), @('prefix', 'full'), @('prefix', 'keys'))
$worst = @(@('substring', 'full'), @('substring', 'keys'), @('prefix', 'full'), @('prefix', 'keys'))
$status = [ordered]@{
    started_utc = (Get-Date).ToUniversalTime().ToString('o')
    corpus_sha256 = (Get-FileHash -LiteralPath $env:FDB_BENCH_CORPUS_PATH).Hash
    catalog_sha256 = (Get-FileHash -LiteralPath $catalog).Hash
    old_sha256 = (Get-FileHash -LiteralPath $Old).Hash
    new_sha256 = (Get-FileHash -LiteralPath $New).Hash
    old_engine = 'b73db2a'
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
        if ($arm -eq 'large') {
            & $exe addlarge $work >> (Join-Path $out 'ingest.jsonl') 2>> (Join-Path $out 'stderr.log')
            if ($LASTEXITCODE -ne 0) { throw "addlarge block $block failed" }
        }
        # Assigned inside the branches: a pipeline would unroll the one pair.
        if ($arm -eq 'old') { $configs = @(, @('substring', 'full')) }
        elseif ($arm -eq 'new') { $configs = $normal }
        else { $configs = $worst }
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
