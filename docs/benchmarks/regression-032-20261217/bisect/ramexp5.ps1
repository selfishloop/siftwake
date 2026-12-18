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
$cases = @(@('base',$null,$null), @('now',$null,$null), @('l0-b256k','0','262144'), @('l20k-b512k','20000','524288'))
foreach ($round in 1..2) {
  foreach ($c in $cases) {
    Clear-Slot
    Remove-Item Env:SW_EXP_LIMIT, Env:SW_EXP_BUDGET -ErrorAction SilentlyContinue
    if ($c[0] -eq 'base') { $env:BENCH_CAPI_DLL = "$s\base032.dll" } else { $env:BENCH_CAPI_DLL = "$s\exp5.dll" }
    if ($c[1]) { $env:SW_EXP_LIMIT = $c[1]; $env:SW_EXP_BUDGET = $c[2] }
    $j = (& "$s\capi-bench6.exe" 'seed' $slot) | ConvertFrom-Json
    if ($LASTEXITCODE -ne 0) { throw "$($c[0]) failed" }
    "{0,-11} written {1,5:N1} peak {2,5:N1} end {3,5:N1} write {4,6:N0} maint {5,6:N0}" -f $c[0], ($j.memory_written.private_bytes/1MB), ($j.memory.os_lifetime_peak_private_commit_bytes/1MB), ($j.memory.private_bytes/1MB), $j.write_ms, $j.maintain_ms
  }
}
Remove-Item Env:SW_EXP_LIMIT, Env:SW_EXP_BUDGET -ErrorAction SilentlyContinue
Clear-Slot
Remove-Item -LiteralPath $env:BENCH_ORACLE -ErrorAction SilentlyContinue
