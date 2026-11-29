param([Parameter(Mandatory)] [string] $Binary, [int] $Rounds = 2)
# 50k seed: "normal", "words" (FDB_EXP_WORDS_IN_COMMIT=1) and "words-nogram" (both flags).
# Order reverses each round. Slot data/benchmark-work/fdb/large-comparison,
# cleared before each seed and removed at the end.
$ErrorActionPreference = 'Stop'
$root = 'C:\Users\Serkan\Documents\ChatGPT\fdb'
$out = Join-Path $root 'docs\benchmarks\merge-trigram-20261129\words'
$slot = Join-Path $root 'data\benchmark-work\fdb\large-comparison'
$env:FDB_BENCH_CORPUS_PATH = 'D:\frunner-corpus\trwiki-100k-cap200k\corpus.payload-bench'
$env:FDB_BENCH_CORPUS_INDEX = Join-Path $root 'docs/benchmarks/trwiki-cap200k-20261029-v3-catalog.json'
$env:FDB_SCALE_DOCUMENTS = '50000'; $env:FDB_BENCH_ORIGINAL_BODIES = '1'; $env:BENCH_MATCH = 'prefix'
Remove-Item Env:BENCH_LARGE -ErrorAction SilentlyContinue
function Clear-Slot { if (Test-Path -LiteralPath $slot) { foreach ($f in Get-ChildItem -Force -LiteralPath $slot) { if ($f.PSIsContainer) { throw "subdir $($f.FullName)" }; Remove-Item -LiteralPath $f.FullName -Force } } else { [void][IO.Directory]::CreateDirectory($slot) } }
function Run($arm, $mode, $tag) {
  $o = Join-Path $out "$tag.jsonl"
  $p = Start-Process -FilePath $Binary -ArgumentList @('fdb', $mode, ('"' + $slot + '"')) -WorkingDirectory $root -PassThru -WindowStyle Hidden -RedirectStandardOutput $o -RedirectStandardError "$o.stderr"
  $p.WaitForExit(); if ($p.ExitCode -ne 0) { throw "$tag exit $($p.ExitCode): $(Get-Content -Raw "$o.stderr")" }
  Write-Output "$(Get-Date -Format o) $tag"
}
$arms = @('normal', 'words', 'words-nogram')
for ($r = 0; $r -lt $Rounds; $r++) {
  $order = if ($r % 2 -eq 0) { $arms } else { $arms[($arms.Count - 1)..0] }
  foreach ($a in $order) {
    if ($a -like '*nogram') { $env:FDB_EXP_NO_GRAMS = '1' } else { Remove-Item Env:FDB_EXP_NO_GRAMS -ErrorAction SilentlyContinue }
    if ($a -like 'words*') { $env:FDB_EXP_WORDS_IN_COMMIT = '1' } else { Remove-Item Env:FDB_EXP_WORDS_IN_COMMIT -ErrorAction SilentlyContinue }
    Clear-Slot
    Run $a seed "$r-$a-seed"
    # Reopen check: the run must open and verify with the same setting.
    Run $a verify "$r-$a-verify"
    $files = Get-ChildItem -File -LiteralPath $slot
    $files | Group-Object { ($_.Name -split '\.', 2)[1] } | ForEach-Object { [ordered]@{ ext = $_.Name; bytes = ($_.Group | Measure-Object Length -Sum).Sum } } |
      ConvertTo-Json | Set-Content -Encoding UTF8 (Join-Path $out "$r-$a-files.json")
  }
}
Remove-Item Env:FDB_EXP_NO_GRAMS, Env:FDB_EXP_WORDS_IN_COMMIT -ErrorAction SilentlyContinue
Clear-Slot; Remove-Item -LiteralPath $slot
