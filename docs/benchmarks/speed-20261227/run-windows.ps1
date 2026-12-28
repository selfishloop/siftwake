# Relevance on Windows: 50,000 real documents, then 1 million passages of them.
$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"; $s = 'C:\s27'; Set-Location "$s\relq"
cmd /c "cargo build --release > $s\build.log 2>&1"; Copy-Item target\release\relq.exe "$s\relq.exe" -Force
$p = "$s\relq.exe"; $c = 'C:\work\corpus.payload-bench'; $q = "@$s\mq.tsv"
foreach ($x in @(@('full', 50000, 0), @('1m', 1000000, 300))) {
  $w = $x[0]
  foreach ($e in 'sift', 'sift1', 'tan') { if (-not (Test-Path "$s\d\$w-$e")) { "$w " + (& $p load $e "$s\d\$w-$e" $x[1] $c $x[2]) } }
  foreach ($r in 1..3) { foreach ($h in 'docs', 'keys') {
    foreach ($e in 'sift', 'sift1') { foreach ($m in 'prefix', 'word') { cmd /c "$p sift $s\d\$w-$e $m $h 10 5 $q > $s\o\$w-$e-$m-$h-$r.tsv" } }
    foreach ($m in 'both', 'pfx') { cmd /c "$p tan $s\d\$w-tan $m $h 10 5 $q > $s\o\$w-tan-$m-$h-$r.tsv" }
  } }
  "$w measured"
}
'DONE'
