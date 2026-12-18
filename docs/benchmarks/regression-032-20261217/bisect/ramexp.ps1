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
$cases = @(
  @('base032.dll', $null, $null),
  @('exp2.dll', $null, $null),
  @('exp2.dll', 'SW_EXP_AFTER', $null),
  @('exp2.dll', 'SW_EXP_AFTER', $null)
)
foreach ($round in 1..2) {
  foreach ($c in $cases) {
    Clear-Slot
    Remove-Item Env:SW_EXP_AFTER -ErrorAction SilentlyContinue
    if ($c[1]) { Set-Item "Env:$($c[1])" '1' }
    $env:BENCH_CAPI_DLL = "$s\$($c[0])"
    $j = (& "$s\capi-bench6.exe" 'seed' $slot) | ConvertFrom-Json
    if ($LASTEXITCODE -ne 0) { throw "$($c[0]) failed" }
    $label = if ($c[1]) { "$($c[0])+$($c[1])" } else { $c[0] }
    "{0,-26} written {1,5:N1} peak {2,5:N1} end {3,5:N1} write {4,6:N0} maint {5,6:N0}" -f $label, ($j.memory_written.private_bytes/1MB), ($j.memory.os_lifetime_peak_private_commit_bytes/1MB), ($j.memory.private_bytes/1MB), $j.write_ms, $j.maintain_ms
  }
}
Remove-Item Env:SW_EXP_AFTER -ErrorAction SilentlyContinue
Clear-Slot
Remove-Item -LiteralPath $env:BENCH_ORACLE -ErrorAction SilentlyContinue
