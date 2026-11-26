# Read-only comparison for one cleanup step: one 50k database ingested once by
# the old build, then 16 read arms (ABBA x4) of prefix+full, each in its own
# process. Finer than run.ps1 for read-path differences of a few percent.
param(
    [Parameter(Mandatory)] [string] $Step,
    [Parameter(Mandatory)] [string] $Old,
    [Parameter(Mandatory)] [string] $New,
    [int] $Samples = 8
)
$ErrorActionPreference = 'Stop'
$root = Resolve-Path (Join-Path $PSScriptRoot '..\..\..')
$out = Join-Path $PSScriptRoot $Step
$work = Join-Path $root 'data\benchmark-work\fdb-ingest-tmp'
if (Test-Path $work) { throw "temporary folder already exists: $work" }
New-Item -ItemType Directory -Force $out | Out-Null
$env:FDB_BENCH_CORPUS_PATH = 'D:\frunner-corpus\trwiki-100k-cap200k\corpus.payload-bench'
$env:FDB_BENCH_CORPUS_INDEX = Join-Path $root 'docs\benchmarks\trwiki-cap200k-20261029-v3-catalog.json'
$env:FDB_SCALE_DOCUMENTS = '50000'
$env:FDB_BENCH_ORIGINAL_BODIES = '1'
$order = @('old', 'new', 'new', 'old', 'new', 'old', 'old', 'new') * 2
Remove-Item -ErrorAction SilentlyContinue (Join-Path $out 'ingest.jsonl'), (Join-Path $out 'samples.jsonl'), (Join-Path $out 'stderr.log')
try {
    New-Item -ItemType Directory $work | Out-Null
    & $Old ingest $work 'shared' 0 >> (Join-Path $out 'ingest.jsonl') 2>> (Join-Path $out 'stderr.log')
    if ($LASTEXITCODE -ne 0) { throw 'ingest failed' }
    $env:FDB_MATCH = 'prefix'
    $env:FDB_HITS = 'full'
    for ($block = 0; $block -lt $order.Count; $block++) {
        $arm = $order[$block]
        $exe = if ($arm -eq 'old') { $Old } else { $New }
        & $exe read $work "$arm/prefix+full" $block $Samples >> (Join-Path $out 'samples.jsonl') 2>> (Join-Path $out 'stderr.log')
        if ($LASTEXITCODE -ne 0) { throw "read $arm block $block failed" }
    }
} finally {
    Remove-Item Env:FDB_MATCH, Env:FDB_HITS -ErrorAction SilentlyContinue
    if (Test-Path $work) { Remove-Item -Recurse -Force -LiteralPath $work }
}
