$ErrorActionPreference = 'Stop'
$s = 'C:\Users\Serkan\AppData\Local\Temp\claude\s\382260785246\scratchpad'
$root = 'D:\Vibeprojects\siftwake'
$slot = Join-Path $root 'data\benchmark-work\fdb\large-comparison'
$env:FDB_BENCH_CORPUS_PATH = 'D:\frunner-corpus\trwiki-100k-cap200k\corpus.payload-bench'
$env:FDB_BENCH_CORPUS_INDEX = Join-Path $root 'docs/benchmarks/trwiki-cap200k-20261029-v3-catalog.json'
$env:FDB_SCALE_DOCUMENTS = '50000'
$env:FDB_BENCH_ORIGINAL_BODIES = '1'
$env:BENCH_ORACLE = Join-Path $env:TEMP 'siftwake-bisect-oracle.json'
function Clear-Slot { foreach ($f in Get-ChildItem -Force -LiteralPath $slot) { Remove-Item -LiteralPath $f.FullName -Force } }
function Run($dll, $mode) {
  $env:BENCH_CAPI_DLL = "$s\$dll"
  $o = & "$s\capi-bench6.exe" $mode $slot
  if ($LASTEXITCODE -ne 0) { throw "$dll $mode failed" }
  return $o
}
foreach ($d in @('base032.dll','damage.dll','seal.dll')) {
  Clear-Slot
  Run $d 'seed' | Out-Null
  $names = (Get-ChildItem -LiteralPath $slot | ForEach-Object { $_.Name -replace '^[a-z]+-[0-9a-f]{16}\.', '*.' } | Group-Object | ForEach-Object { "$($_.Name)x$($_.Count)" }) -join ' '
  $a = ((Run $d 'open') | ConvertFrom-Json).open_ms
  $b = ((Run $d 'open') | ConvertFrom-Json).open_ms
  "{0,-16} first {1,7:N1} second {2,7:N1}  {3}" -f $d, $a, $b, $names
}
Clear-Slot
Remove-Item -LiteralPath $env:BENCH_ORACLE -ErrorAction SilentlyContinue
