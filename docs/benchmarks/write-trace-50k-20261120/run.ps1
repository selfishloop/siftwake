# One traced 50k streamed ingest (default build) into a temporary folder that
# is removed afterwards; the fixed slots are not touched.
param([Parameter(Mandatory)] [string] $Exe, [string] $Label = 'base')
$ErrorActionPreference = 'Stop'
$root = Resolve-Path (Join-Path $PSScriptRoot '..\..\..')
$work = Join-Path $root 'data\benchmark-work\fdb-ingest-tmp'
if (Test-Path $work) { throw "temporary folder already exists: $work" }
$env:FDB_BENCH_CORPUS_PATH = 'D:\frunner-corpus\trwiki-100k-cap200k\corpus.payload-bench'
$env:FDB_BENCH_CORPUS_INDEX = Join-Path $root 'docs/benchmarks/trwiki-cap200k-20261029-v3-catalog.json'
$env:FDB_SCALE_DOCUMENTS = '50000'
$env:FDB_BENCH_ORIGINAL_BODIES = '1'
$env:INGEST_WRITE_TRACE = '1'
New-Item -ItemType Directory $work | Out-Null
& $Exe $work > (Join-Path $PSScriptRoot "$Label.jsonl") 2> (Join-Path $PSScriptRoot "$Label.stderr")
$code = $LASTEXITCODE
Remove-Item -Recurse -Force -LiteralPath $work
if ($code -ne 0) { throw 'traced ingest failed' }
