$ErrorActionPreference = 'Stop'
$s = 'C:\Users\Serkan\AppData\Local\Temp\claude\s\382260785246\scratchpad'
$root = 'D:\Vibeprojects\siftwake'
$slot = Join-Path $root 'data\benchmark-work\fdb\large-comparison'
$env:FDB_BENCH_CORPUS_PATH = 'D:\frunner-corpus\trwiki-100k-cap200k\corpus.payload-bench'
$env:FDB_BENCH_CORPUS_INDEX = Join-Path $root 'docs/benchmarks/trwiki-cap200k-20261029-v3-catalog.json'
$env:FDB_SCALE_DOCUMENTS = '50000'
$env:FDB_BENCH_ORIGINAL_BODIES = '1'
$env:BENCH_ORACLE = Join-Path $env:TEMP 'siftwake-ramexp-oracle.json'
function Clear-Slot { foreach ($f in Get-ChildItem -Force -LiteralPath $slot) { Remove-Item -LiteralPath $f.FullName -Force } }
foreach ($round in 1..2) {
  foreach ($b in @('base', 'grams', 'nograms')) {
    Clear-Slot
    Remove-Item Env:SW_EXP_NOGRAMS -ErrorAction SilentlyContinue
    if ($b -eq 'base') { $env:BENCH_CAPI_DLL = "$s\base032.dll" } else { $env:BENCH_CAPI_DLL = "$s\exp4.dll"; if ($b -eq 'nograms') { $env:SW_EXP_NOGRAMS = '1' } }
    $j = (& "$s\capi-bench6.exe" 'seed' $slot) | ConvertFrom-Json
    if ($LASTEXITCODE -ne 0) { throw "$b failed" }
    "{0,-10} written {1,5:N1} peak {2,5:N1} end {3,5:N1} write {4,6:N0} maint {5,6:N0} bytes {6}" -f $b, ($j.memory_written.private_bytes/1MB), ($j.memory.os_lifetime_peak_private_commit_bytes/1MB), ($j.memory.private_bytes/1MB), $j.write_ms, $j.maintain_ms, $j.bytes
  }
}
Remove-Item Env:SW_EXP_NOGRAMS -ErrorAction SilentlyContinue
Clear-Slot
Remove-Item -LiteralPath $env:BENCH_ORACLE -ErrorAction SilentlyContinue
