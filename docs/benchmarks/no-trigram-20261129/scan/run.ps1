param([Parameter(Mandatory)] [string[]] $Arms, [int] $Rounds = 2, [int] $Samples = 6)
# 50k seed + verify + prefix and word matrices per arm (name=exe), order reversed each round.
# independent oracle), base (771fcc3) against the commit-dictionary tree.
# Order reverses each round. Slot data/benchmark-work/fdb/large-comparison,
# cleared before each seed and removed at the end.
$ErrorActionPreference = 'Stop'
$root = 'C:\Users\Serkan\Documents\ChatGPT\fdb'
$out = Join-Path $root 'docs\benchmarks\no-trigram-20261129\scan'
$slot = Join-Path $root 'data\benchmark-work\fdb\large-comparison'
$env:FDB_BENCH_CORPUS_PATH = 'D:\frunner-corpus\trwiki-100k-cap200k\corpus.payload-bench'
$env:FDB_BENCH_CORPUS_INDEX = Join-Path $root 'docs/benchmarks/trwiki-cap200k-20261029-v3-catalog.json'
$env:FDB_SCALE_DOCUMENTS = '50000'; $env:FDB_BENCH_ORIGINAL_BODIES = '1'
Remove-Item Env:BENCH_LARGE -ErrorAction SilentlyContinue
$oracles = Join-Path $root 'docs\benchmarks\large-comparison-20261128'
function Clear-Slot { if (Test-Path -LiteralPath $slot) { foreach ($f in Get-ChildItem -Force -LiteralPath $slot) { if ($f.PSIsContainer) { throw "subdir $($f.FullName)" }; Remove-Item -LiteralPath $f.FullName -Force } } else { [void][IO.Directory]::CreateDirectory($slot) } }
function Run($exe, $tag, $mode, [string[]] $rest = @()) {
  $o = Join-Path $out "$tag.jsonl"
  $p = Start-Process -FilePath $exe -ArgumentList (@('fdb', $mode, ('"' + $slot + '"')) + $rest) -WorkingDirectory $root -PassThru -WindowStyle Hidden -RedirectStandardOutput $o -RedirectStandardError "$o.stderr"
  $p.WaitForExit(); if ($p.ExitCode -ne 0) { throw "$tag exit $($p.ExitCode): $(Get-Content -Raw "$o.stderr")" }
  Write-Output "$(Get-Date -Format o) $tag"
}
$indices = 0..($Arms.Count - 1)
for ($r = 0; $r -lt $Rounds; $r++) {
  $order = if ($r % 2 -eq 0) { $indices } else { $indices[($indices.Count - 1)..0] }
  foreach ($i in $order) {
    $name, $exe = $Arms[$i] -split '=', 2
    Clear-Slot
    $env:BENCH_MATCH = 'prefix'; $env:BENCH_ORACLE = Join-Path $oracles 'prefix\oracle-prefix.json'
    Run $exe "$r-$name-seed" seed
    Run $exe "$r-$name-verify" verify
    Run $exe "$r-$name-matrix-prefix" matrix @("$r", "$Samples")
    $env:BENCH_MATCH = 'word'; $env:BENCH_ORACLE = Join-Path $oracles 'word\oracle-word.json'
    Run $exe "$r-$name-matrix-word" matrix @("$r", "$Samples")
    # Substring: the catalog mask is the oracle; one sample (scans without trigrams).
    $env:BENCH_MATCH = 'substring'; Remove-Item Env:BENCH_ORACLE
    Run $exe "$r-$name-matrix-substring" matrix @("$r", "1")
    $files = Get-ChildItem -File -LiteralPath $slot
    $files | Group-Object { ($_.Name -split '\.', 2)[1] } | ForEach-Object { [ordered]@{ ext = $_.Name; bytes = ($_.Group | Measure-Object Length -Sum).Sum } } |
      ConvertTo-Json | Set-Content -Encoding UTF8 (Join-Path $out "$r-$name-files.json")
  }
}
Clear-Slot; Remove-Item -LiteralPath $slot
