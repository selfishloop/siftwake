# Derived cache build profile on the fixed fdb slot. Engine files are only
# read; the derived files are removed afterwards and the inventory checked.
param([Parameter(Mandatory)] [string] $Exe, [string] $Label = 'profile')
$ErrorActionPreference = 'Stop'
$root = Resolve-Path (Join-Path $PSScriptRoot '..\..\..')
$slot = Join-Path $root 'data\benchmark-work\fdb'
$out = $PSScriptRoot
function Get-Inventory {
    Get-ChildItem -LiteralPath $slot -File | Sort-Object Name | ForEach-Object {
        [pscustomobject]@{ name = $_.Name; bytes = $_.Length; sha256 = (Get-FileHash -LiteralPath $_.FullName).Hash }
    }
}
$before = Get-Inventory
if ($before | Where-Object { $_.name -like '*.words.idx*' -or $_.name -like '*.order.idx*' }) { throw 'slot already has derived caches' }
& $Exe $slot >> (Join-Path $out "$Label.jsonl")
$code = $LASTEXITCODE
Get-ChildItem -LiteralPath $slot -File | Where-Object { $_.Name -like '*.words.idx' -or $_.Name -like '*.order.idx' } | Remove-Item
$after = Get-Inventory
if ($code -ne 0) { throw 'profile failed' }
if ((ConvertTo-Json $before -Compress) -ne (ConvertTo-Json $after -Compress)) { throw 'slot inventory changed' }
[ordered]@{ label = $Label; exe_sha256 = (Get-FileHash -LiteralPath $Exe).Hash; inventory_equal = $true; files = @($after).Count; utc = (Get-Date).ToUniversalTime().ToString('o') } | ConvertTo-Json | Add-Content (Join-Path $out 'status.jsonl')
