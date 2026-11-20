# Word dictionary A/B on the fixed FDB slot. Engine files are only read.
# Dictionaries are derived side files; they are hidden (renamed) for A arms
# and removed at the end so the slot inventory matches the start exactly.
param(
    [Parameter(Mandatory)] [string] $Exe,
    [int] $Samples = 12
)
$ErrorActionPreference = 'Stop'
$root = Resolve-Path (Join-Path $PSScriptRoot '..\..\..')
$slot = Join-Path $root 'data\benchmark-work\fdb'
$catalog = Join-Path $root 'docs\benchmarks\trwiki-cap200k-20261029-v3-catalog.json'
$out = $PSScriptRoot

function Get-Inventory {
    Get-ChildItem -LiteralPath $slot -File | Sort-Object Name | ForEach-Object {
        [pscustomobject]@{ name = $_.Name; bytes = $_.Length; sha256 = (Get-FileHash -LiteralPath $_.FullName).Hash }
    }
}
function Set-Dictionaries([bool] $visible) {
    if ($visible) {
        Get-ChildItem -LiteralPath $slot -Filter '*.words.idx.hidden' | ForEach-Object {
            Rename-Item -LiteralPath $_.FullName -NewName ($_.Name -replace '\.hidden$', '')
        }
    } else {
        Get-ChildItem -LiteralPath $slot -Filter '*.words.idx' | ForEach-Object {
            Rename-Item -LiteralPath $_.FullName -NewName ($_.Name + '.hidden')
        }
    }
}
function Invoke-Arm([string] $label, [int] $block) {
    & $Exe measure $slot $catalog $label $Samples $block >> (Join-Path $out 'samples.jsonl') 2>> (Join-Path $out 'samples.stderr')
    if ($LASTEXITCODE -ne 0) { throw "arm $label/$block failed" }
}

$before = Get-Inventory
if ($before | Where-Object { $_.name -like '*.words.idx*' }) { throw 'slot already has dictionaries' }
$status = [ordered]@{
    started_utc = (Get-Date).ToUniversalTime().ToString('o')
    exe_sha256 = (Get-FileHash -LiteralPath $Exe).Hash
    catalog_sha256 = (Get-FileHash -LiteralPath $catalog).Hash
    slot = $slot
    files_before = @($before).Count
    samples_per_arm = $Samples
}
Remove-Item -ErrorAction SilentlyContinue (Join-Path $out 'samples.jsonl'), (Join-Path $out 'samples.stderr'), (Join-Path $out 'prepare.jsonl')

Invoke-Arm 'trigram' 0
& $Exe prepare $slot > (Join-Path $out 'prepare.jsonl')
if ($LASTEXITCODE -ne 0) { throw 'prepare failed' }
$status.dictionary_files = @(Get-ChildItem -LiteralPath $slot -Filter '*.words.idx' | ForEach-Object { [pscustomobject]@{ name = $_.Name; bytes = $_.Length } })
Invoke-Arm 'word' 1
Invoke-Arm 'word' 2
Set-Dictionaries $false
Invoke-Arm 'trigram' 3

Get-ChildItem -LiteralPath $slot -Filter '*.words.idx*' | Remove-Item
$after = Get-Inventory
$status.files_after = @($after).Count
$status.inventory_equal = ((ConvertTo-Json $before -Compress) -eq (ConvertTo-Json $after -Compress))
$status.finished_utc = (Get-Date).ToUniversalTime().ToString('o')
$status | ConvertTo-Json -Depth 4 | Set-Content (Join-Path $out 'status.json')
if (-not $status.inventory_equal) { throw 'slot inventory changed' }
