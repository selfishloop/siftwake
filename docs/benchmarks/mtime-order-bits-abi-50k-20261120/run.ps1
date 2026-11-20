# Ranked vs unranked first pages on the C ABI realistic slot. Engine files
# are only read. Order and word caches are derived side files; they are hidden
# (renamed) for base arms and removed at the end so the slot inventory matches.
param(
    [Parameter(Mandatory)] [string] $Exe,
    [int] $CachedSamples = 12,
    [int] $BaseSamples = 3
)
$ErrorActionPreference = 'Stop'
$root = Resolve-Path (Join-Path $PSScriptRoot '..\..\..')
$slot = Join-Path $root 'data\benchmark-work\siftwake-cabi-disk\realistic'
$catalog = Join-Path $root 'docs\benchmarks\trwiki-cap200k-20261029-v3-catalog.json'
$out = $PSScriptRoot
$derived = '*.words.idx*', '*.order.idx*'

function Get-Inventory {
    Get-ChildItem -LiteralPath $slot -File | Sort-Object Name | ForEach-Object {
        [pscustomobject]@{ name = $_.Name; bytes = $_.Length; sha256 = (Get-FileHash -LiteralPath $_.FullName).Hash }
    }
}
function Set-Caches([bool] $visible) {
    if ($visible) {
        Get-ChildItem -LiteralPath $slot -Filter '*.hidden' | ForEach-Object {
            Rename-Item -LiteralPath $_.FullName -NewName ($_.Name -replace '\.hidden$', '')
        }
    } else {
        foreach ($f in '*.words.idx', '*.order.idx') {
            Get-ChildItem -LiteralPath $slot -Filter $f | ForEach-Object {
                Rename-Item -LiteralPath $_.FullName -NewName ($_.Name + '.hidden')
            }
        }
    }
}
function Invoke-Arm([string] $label, [int] $samples, [int] $block) {
    & $Exe measure $slot $catalog $label $samples $block >> (Join-Path $out 'samples.jsonl') 2>> (Join-Path $out 'samples.stderr')
    if ($LASTEXITCODE -ne 0) { throw "arm $label/$block failed" }
}

$before = Get-Inventory
foreach ($f in $derived) { if ($before | Where-Object { $_.name -like $f }) { throw 'slot already has derived caches' } }
$status = [ordered]@{
    started_utc = (Get-Date).ToUniversalTime().ToString('o')
    exe_sha256 = (Get-FileHash -LiteralPath $Exe).Hash
    catalog_sha256 = (Get-FileHash -LiteralPath $catalog).Hash
    slot = $slot
    files_before = @($before).Count
    cached_samples = $CachedSamples
    base_samples = $BaseSamples
}
Remove-Item -ErrorAction SilentlyContinue (Join-Path $out 'samples.jsonl'), (Join-Path $out 'samples.stderr'), (Join-Path $out 'prepare.jsonl')

Invoke-Arm 'base' $BaseSamples 0
& $Exe prepare $slot > (Join-Path $out 'prepare.jsonl')
if ($LASTEXITCODE -ne 0) { throw 'prepare failed' }
$status.cache_files = @(Get-ChildItem -LiteralPath $slot -File | Where-Object { $_.Name -like '*.words.idx' -or $_.Name -like '*.order.idx' } | ForEach-Object { [pscustomobject]@{ name = $_.Name; bytes = $_.Length } })
Invoke-Arm 'cached' $CachedSamples 1
Invoke-Arm 'cached' $CachedSamples 2
Set-Caches $false
Invoke-Arm 'base' $BaseSamples 3

foreach ($f in $derived) { Get-ChildItem -LiteralPath $slot -Filter $f | Remove-Item }
$after = Get-Inventory
$status.files_after = @($after).Count
$status.inventory_equal = ((ConvertTo-Json $before -Compress) -eq (ConvertTo-Json $after -Compress))
$status.finished_utc = (Get-Date).ToUniversalTime().ToString('o')
$status | ConvertTo-Json -Depth 4 | Set-Content (Join-Path $out 'status.json')
if (-not $status.inventory_equal) { throw 'slot inventory changed' }
