# The Windows half of the standard validation; `run.sh windows` starts it.
# C:\suite\src is the engine under test, C:\suite\base the earlier version.
param([int]$Smoke = 0)
$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"
$s = 'C:\suite'; $r = "$s\results"; $script:failed = $false
if (Test-Path $r) { Remove-Item $r -Recurse -Force }
[void][IO.Directory]::CreateDirectory($r)
Get-ChildItem "$s\src", "$s\base" -Recurse -File | Where-Object { $_.FullName -notmatch '\\target\\' } | ForEach-Object { $_.LastWriteTime = Get-Date }
function Say($text) { "$((Get-Date).ToUniversalTime().ToString('HH:mm:ss')) $text" }
function Finish($word) { "FINISHED $word"; exit $(if ($word -eq 'PASS') { 0 } else { 1 }) }
function Cargo($name, $dir, $arguments) {
  Set-Location $dir; cmd /c "cargo $arguments > $r\$name.log 2>&1"
  if ($LASTEXITCODE -eq 0) { Say "$name PASS" } else { $script:failed = $true; Say "$name FAIL" }
}
function Harness($name, $arguments, $light = '0') {
  $env:SIFTWAKE_LIGHT = $light
  & "$s\new.exe" @arguments 2> "$r\$name.err" | Out-File "$r\$name.jsonl" -Encoding ascii
  $lines = @(Get-Content "$r\$name.jsonl")
  if (($lines -match '"status":"PASS"') -and -not ($lines -match '"status":"FAIL"')) { Say "$name PASS" } else { $script:failed = $true; Say "$name FAIL" }
}
if ($Smoke) { Say 'SMOKE: sizes too small to measure or to accept a change' }
Cargo fmt "$s\src" 'fmt --check'
Cargo clippy "$s\src" 'clippy --workspace --all-targets -- -D warnings'
Cargo tests "$s\src" 'test --workspace --no-fail-fast'
Cargo build-harness "$s\src\tools\validation" 'build --release'
Cargo build-dll-new "$s\src\capi" 'build --release'
Cargo build-dll-base "$s\base\capi" 'build --release'
Cargo build-bench "$s\src\tools\native_capi" 'build --release'
if ($script:failed) { Finish 'FAIL' }
Copy-Item "$s\src\tools\validation\target\release\siftwake-validation.exe" "$s\new.exe" -Force
$kills = 40; $small = 10000; $soak = 1800; $soakDocuments = 100000; $order = 'new', 'base', 'base', 'new'; $documents = 50000
if ($Smoke) { $kills = 4; $small = 1000; $soak = 20; $soakDocuments = 2000; $order = 'new', 'base' }
foreach ($light in '0', '1') {
  $mode = if ($light -eq '1') { 'light' } else { 'default' }
  Harness "kill-$mode" @('kill', "$s\work\k$light", "$kills", $light) $light
  Harness "correct-$mode" @('correct', "$s\work\c$light", "$small") $light
}
if ($script:failed) { Finish 'FAIL' }
# The C ABI through the DLL, this version and the earlier one in turn, on the
# first 50,000 documents of the private corpus that is already on this machine.
$dll = @{}
foreach ($k in 'src', 'base') {
  $dll[$k] = (Get-ChildItem "$s\$k" -Recurse -Filter siftwake_capi.dll | Where-Object { $_.DirectoryName -match 'release$' } | Select-Object -First 1).FullName
}
$dll['new'] = $dll['src']; $hash = 'new', 'base' | ForEach-Object { (Get-FileHash $dll[$_]).Hash }
Say "dll new $($hash[0].Substring(0, 12)) base $($hash[1].Substring(0, 12))"
if ($hash[0] -eq $hash[1]) { Say 'dll-compare FAIL (the two DLLs are the same file)'; Finish 'FAIL' }
$bench = "$s\src\tools\native_capi\target\release\siftwake-native-capi-bench.exe"
$slot = 'C:\work\data\benchmark-work\fdb\large-comparison'
$env:FDB_BENCH_CORPUS_PATH = 'C:\work\corpus.payload-bench'; $env:FDB_BENCH_CORPUS_INDEX = 'C:\work\trwiki-cap200k-20261029-v3-catalog.json'
$env:FDB_SCALE_DOCUMENTS = "$documents"; $env:FDB_BENCH_ORIGINAL_BODIES = '1'; $env:BENCH_ORACLE = 'C:\work\oracle-capi.json'
$script:steps = $true
function Step($mode, $name, $extra = @()) {
  $p = Start-Process $bench -ArgumentList (@($mode, $slot) + $extra) -WorkingDirectory C:\work -PassThru -NoNewWindow -RedirectStandardOutput "$r\dll-$name.jsonl" -RedirectStandardError "$r\dll-$name.stderr"
  $null = $p.Handle; $p.WaitForExit()
  if ($p.ExitCode -ne 0) { $script:steps = $false; Say "dll $name exited $($p.ExitCode)" }
}
$turn = 0
foreach ($k in $order) {
  if (Test-Path $slot) { Remove-Item $slot -Recurse -Force }; [void][IO.Directory]::CreateDirectory($slot)
  $env:BENCH_CAPI_DLL = $dll[$k]; $n = "$k-$turn"
  Step seed "$n-seed"; Step verify "$n-verify"
  if (-not $Smoke) { foreach ($i in 0..5) { Step open "$n-open$i" } }
  Step idle "$n-idle"; Step matrix "$n-matrix" @("$turn", $(if ($Smoke) { '1' } else { '12' })); $turn++
}
Remove-Item $slot -Recurse -Force
if ($script:steps) { Say 'dll-compare PASS' } else { $script:failed = $true; Say 'dll-compare FAIL' }
Harness soak-default @('soak', "$s\work\so", "$soakDocuments", "$soak", '0', '1') '0'
Harness soak-light @('soak', "$s\work\so", "$soakDocuments", "$soak", '0', '1') '1'
# One run of everything, beside writes and searches.
Harness merge-load @('load', "$s\work\m", 'siftwake', "$(10 * $soakDocuments)")
Harness merge @('merge', "$s\work\m", "$(10 * $soakDocuments)", '1')
Remove-Item "$s\work" -Recurse -Force -ErrorAction SilentlyContinue
if ($script:failed) { Finish 'FAIL' }
Finish 'PASS'
