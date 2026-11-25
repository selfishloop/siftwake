# Word and prefix terms from the dictionary, 50k, default profile.
# The change only touches reads, so one database is ingested once and reused
# by every arm (AGENTS.md: read tests reuse the existing database).
# 1. Normal 50k, 8 arms (ABBA + BAAB), 895c08e vs new, each read mode in its
#    own process: substring+full, prefix+full, prefix+keys, word+full.
# 2. Worst case: the same database plus 2, 8 and 32 MiB documents joined in
#    memory from consecutive corpus bodies (no corpus file is written), sorted
#    first in key order; 4 arms (ABBA), prefix+full, prefix+keys,
#    substring+keys.
# The temporary folder is removed at the end.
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
$normal = @(@('substring', 'full'), @('prefix', 'full'), @('prefix', 'keys'), @('word', 'full'))
$worst = @(@('prefix', 'full'), @('prefix', 'keys'), @('substring', 'keys'))
$status = [ordered]@{
    started_utc = (Get-Date).ToUniversalTime().ToString('o')
    corpus_sha256 = (Get-FileHash -LiteralPath $env:FDB_BENCH_CORPUS_PATH).Hash
    catalog_sha256 = (Get-FileHash -LiteralPath $catalog).Hash
    old_sha256 = (Get-FileHash -LiteralPath $Old).Hash
    new_sha256 = (Get-FileHash -LiteralPath $New).Hash
    old_engine = '895c08e'
    new_engine_head = (& git -C $root rev-parse HEAD)
    new_engine_dirty = [bool](& git -C $root status --porcelain -- src Cargo.toml)
    samples = $Samples
}
Remove-Item -ErrorAction SilentlyContinue (Join-Path $out 'ingest.jsonl'), (Join-Path $out 'samples.jsonl'), (Join-Path $out 'stderr.log')
function Read-Arms($arms, $configs, $prefix) {
    for ($block = 0; $block -lt $arms.Count; $block++) {
        $arm = $arms[$block]
        $exe = if ($arm -eq 'old') { $Old } else { $New }
        foreach ($c in $configs) {
            $env:FDB_MATCH = $c[0]
            $env:FDB_HITS = $c[1]
            $label = "$prefix$arm/$($c[0])+$($c[1])"
            & $exe read $work $label $block $Samples >> (Join-Path $out 'samples.jsonl') 2>> (Join-Path $out 'stderr.log')
            if ($LASTEXITCODE -ne 0) { throw "read $label block $block failed" }
        }
    }
}
try {
    New-Item -ItemType Directory $work | Out-Null
    & $Old ingest $work 'shared' 0 >> (Join-Path $out 'ingest.jsonl') 2>> (Join-Path $out 'stderr.log')
    if ($LASTEXITCODE -ne 0) { throw 'ingest failed' }
    Read-Arms @('old', 'new', 'new', 'old', 'new', 'old', 'old', 'new') $normal ''
    & $Old addlarge $work >> (Join-Path $out 'ingest.jsonl') 2>> (Join-Path $out 'stderr.log')
    if ($LASTEXITCODE -ne 0) { throw 'addlarge failed' }
    Read-Arms @('old', 'new', 'new', 'old') $worst 'large-'
} finally {
    Remove-Item Env:FDB_MATCH, Env:FDB_HITS -ErrorAction SilentlyContinue
    if (Test-Path $work) { Remove-Item -Recurse -Force -LiteralPath $work }
}
$status.corpus_sha256_after = (Get-FileHash -LiteralPath $env:FDB_BENCH_CORPUS_PATH).Hash
$status.temporary_removed = -not (Test-Path $work)
$status.finished_utc = (Get-Date).ToUniversalTime().ToString('o')
$status | ConvertTo-Json -Depth 4 | Set-Content (Join-Path $out 'status.json')
