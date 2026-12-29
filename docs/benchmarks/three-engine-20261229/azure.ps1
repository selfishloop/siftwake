# On the Windows VM, in C:\te: builds both binaries, then one short round
# (-Smoke) or the full comparison.
param([switch] $Smoke, [string] $Engine = 'unknown')
$ErrorActionPreference = 'Stop'
$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"; Set-Location C:\te
$ours = 'C:\te\src\tools\native_tantivy\target\release\siftwake-native-tantivy-bench.exe'
$theirs = 'C:\te\tan\tools\native_tantivy\target\release\siftwake-native-tantivy-bench.exe'
if ($Smoke) {
    # Tantivy keeps its own lz4_flex setting: features unify within one binary.
    foreach ($f in 'tan\Cargo.toml', 'tan\tools\native_tantivy\Cargo.toml') {
        $t = [IO.File]::ReadAllText("C:\te\$f"); $n = $t.Replace('"safe-encode", "safe-decode", ', '')
        if ($n -eq $t) { throw "no change in $f" }; [IO.File]::WriteAllText("C:\te\$f", $n)
    }
    $p = @(); foreach ($d in 'src', 'tan') { $p += Start-Process cmd -ArgumentList '/c', "cd C:\te\$d\tools\native_tantivy && cargo build --release > C:\te\$d.log 2>&1" -PassThru -NoNewWindow }
    foreach ($x in $p) { $null = $x.Handle; $x.WaitForExit(); if ($x.ExitCode) { Get-Content C:\te\src.log, C:\te\tan.log -Tail 15; throw 'build failed' } }
    'built'
    [void][IO.Directory]::CreateDirectory('C:\te\data\benchmark-work')
}
foreach ($m in 'prefix', 'word') {
    $more = if ($Smoke) { @{ Samples = 1; Blocks = 1; Report = "C:\te\smoke\$m" } } else { @{ Report = "C:\te\r\$m" } }
    & C:\te\run.ps1 -Binary $ours -TantivyBinary $theirs -Match $m -Engine $Engine @more
}
'TEDONE'
