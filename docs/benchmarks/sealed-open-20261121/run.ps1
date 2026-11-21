# Strict vs sealed open + first page on existing slots. Read-only except for
# the derived .seal.idx/.vfy files a sealed open creates; those are removed at
# the end and the inventory is compared with the starting one.
param([string]$Exe, [int]$Pairs = 6)
$root = 'C:\Users\Serkan\Documents\ChatGPT\fdb'
$out = Join-Path $root 'docs\benchmarks\sealed-open-20261121'
function Inv($slot) {
  Get-ChildItem -LiteralPath $slot -File | Sort-Object Name | ForEach-Object {
    "$($_.Name)|$($_.Length)|$((Get-FileHash -LiteralPath $_.FullName).Hash)"
  }
}
$cases = @(
  @{name='ranking-3run'; slot="$root\data\benchmark-work\siftwake-ranking\db"; scope='frunner'; coll='files'},
  @{name='fdb-39run'; slot="$root\data\benchmark-work\fdb"; scope='shared'; coll='texts'}
)
foreach ($case in $cases) {
  $log = Join-Path $out "$($case.name).jsonl"
  $before = Inv $case.slot
  $names = @($before | ForEach-Object { ($_ -split '\|')[0] })
  Get-ChildItem -LiteralPath $case.slot -File | ForEach-Object { [IO.File]::ReadAllBytes($_.FullName) | Out-Null }
  & $Exe $case.slot $case.scope $case.coll 'olduğu' strict | Out-Null   # warm-up, discarded
  $first = & $Exe $case.slot $case.scope $case.coll 'olduğu' sealed
  ($first -replace '"mode":"sealed"', '"mode":"sealed-first"') >> $log
  foreach ($i in 1..$Pairs) {
    $order = if ($i % 2) { @('strict', 'sealed') } else { @('sealed', 'strict') }
    foreach ($m in $order) { & $Exe $case.slot $case.scope $case.coll 'olduğu' $m >> $log }
  }
  $after = Inv $case.slot
  $created = @($after | Where-Object { $names -notcontains (($_ -split '\|')[0]) })
  $changed = @($after | Where-Object { $names -contains (($_ -split '\|')[0]) -and $before -notcontains $_ })
  $bad = @($created | Where-Object { ($_ -split '\|')[0] -notmatch '\.(seal\.idx|vfy)$' })
  $sealBytes = ($created | Where-Object { $_ -match '\.seal\.idx\|' } | ForEach-Object { [int64](($_ -split '\|')[1]) } | Measure-Object -Sum).Sum
  $vfyBytes = ($created | Where-Object { $_ -match '\.vfy\|' } | ForEach-Object { [int64](($_ -split '\|')[1]) } | Measure-Object -Sum).Sum
  foreach ($c in $created) { if ($bad -notcontains $c) { Remove-Item -LiteralPath (Join-Path $case.slot (($c -split '\|')[0])) } }
  $final = Inv $case.slot
  [ordered]@{
    case = $case.name; created = $created.Count; seal_bytes = $sealBytes; vfy_bytes = $vfyBytes
    unexpected_created = $bad; changed_existing = $changed
    inventory_equal_after_cleanup = (($before -join "`n") -eq ($final -join "`n"))
  } | ConvertTo-Json -Compress >> (Join-Path $out 'inventory.jsonl')
}
