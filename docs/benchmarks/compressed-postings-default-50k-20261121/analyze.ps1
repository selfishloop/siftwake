param([string] $Dir)
$order = @('base', 'fix', 'fix', 'base', 'fix', 'base', 'base', 'fix')
function Med($a) { $s = @($a | Sort-Object); $n = $s.Count; ($s[[int][math]::Floor(($n - 1) / 2)] + $s[[int][math]::Ceiling(($n - 1) / 2)]) / 2 }
function P95($a) { $s = @($a | Sort-Object); $s[[int][math]::Ceiling(0.95 * $s.Count) - 1] }

$ing = Get-Content (Join-Path $Dir 'ingest.jsonl') | ForEach-Object { $_ | ConvertFrom-Json }
'--- ingest per arm'
for ($i = 0; $i -lt 8; $i++) {
    $r = $ing[$i]
    '{0} {1,-4} total={2:N0} write={3:N0} maint={4:N0} cpu={5:N0} p50={6:N0} p95={7:N0} max={8:N0} life={9:N2} disk={10:N0} idx={11:N0}' -f $i, $order[$i], $r.total_ms, $r.write_ms, $r.maintain_ms, $r.cpu_ms, $r.commit_p50_ms, $r.commit_p95_ms, $r.commit_max_ms, ($r.ingest_memory.os_lifetime_peak_private_commit_bytes / 1MB), $r.disk.total, $r.disk.by_suffix.idx
}
'--- ingest medians'
$keys = 'total_ms', 'write_ms', 'maintain_ms', 'cpu_ms', 'commit_p50_ms', 'commit_p95_ms', 'commit_max_ms', 'reopen_ms', 'rare_ms', 'first_olduğu_ms', 'life'
foreach ($k in $keys) {
    $b = @(); $f = @()
    for ($i = 0; $i -lt 8; $i++) {
        $v = if ($k -eq 'life') { $ing[$i].ingest_memory.os_lifetime_peak_private_commit_bytes / 1MB } else { $ing[$i].$k }
        if ($order[$i] -eq 'base') { $b += $v } else { $f += $v }
    }
    '{0,-16} base={1:N2} fix={2:N2} diff={3:P1}' -f $k, (Med $b), (Med $f), ((Med $f) / (Med $b) - 1)
}
foreach ($k in 'total_ms', 'cpu_ms', 'commit_p95_ms') {
    $pairs = foreach ($p in (0, 1), (2, 3), (4, 5), (6, 7)) {
        $a = $ing[$p[0]]; $c = $ing[$p[1]]
        if ($order[$p[0]] -eq 'fix') { $fx = $a; $bs = $c } else { $fx = $c; $bs = $a }
        '{0:N0}' -f ($fx.$k - $bs.$k)
    }
    "pairs ${k}: " + ($pairs -join ' ')
}

$q = Get-Content (Join-Path $Dir 'queries.jsonl') | ForEach-Object { $_ | ConvertFrom-Json }
'--- open'
foreach ($arm in 'base', 'fix') {
    $o = $q | Where-Object { $_.phase -eq 'open' -and $_.arm -eq $arm }
    '{0} open={1:N2} open_to_first={2:N2}' -f $arm, (Med $o.open_ms), (Med $o.open_to_first_ms)
}
'--- query peak private (OS lifetime)'
foreach ($arm in 'base', 'fix') {
    $o = $q | Where-Object { $_.phase -eq 'done' -and $_.arm -eq $arm }
    '{0} {1:N2} MiB' -f $arm, (Med ($o | ForEach-Object { $_.os_lifetime_peak_private_commit_bytes / 1MB }))
}
$samples = $q | Where-Object phase -eq 'sample'
$cases = $samples | Group-Object case | Sort-Object { [int]$_.Name }
$out = @()
foreach ($c in $cases) {
    $row = [ordered]@{ c = [int]$c.Name; text = $c.Group[0].text }
    foreach ($arm in 'base', 'fix') {
        $fp = @(); $ep = @()
        foreach ($blk in ($c.Group | Where-Object arm -eq $arm | Group-Object block)) {
            $fp += P95 ($blk.Group.first_ms)
            $ep += P95 ($blk.Group.exact_ms)
        }
        $row["f$($arm[0])"] = Med $fp
        $row["e$($arm[0])"] = Med $ep
    }
    $out += [pscustomobject]$row
}
$out | ConvertTo-Json | Set-Content (Join-Path $Dir 'per-case-p95.json')
$fb = ($out | Measure-Object fb -Sum).Sum; $ff = ($out | Measure-Object ff -Sum).Sum
$eb = ($out | Measure-Object eb -Sum).Sum; $ef = ($out | Measure-Object ef -Sum).Sum
'--- 41 queries'
'first p95 sum base={0:N1} fix={1:N1} diff={2:P1}' -f $fb, $ff, ($ff / $fb - 1)
'exact p95 sum base={0:N1} fix={1:N1} diff={2:P1}' -f $eb, $ef, ($ef / $eb - 1)
'fix faster: first {0}/41 exact {1}/41' -f @($out | Where-Object { $_.ff -lt $_.fb }).Count, @($out | Where-Object { $_.ef -lt $_.eb }).Count
$slow = $out | Where-Object { ($_.ff -gt 1.2 * $_.fb -and $_.ff - $_.fb -gt 1) -or ($_.ef -gt 1.2 * $_.eb -and $_.ef - $_.eb -gt 1) }
'slower than 1.2x and 1 ms: ' + @($slow).Count
$slow | Format-Table -AutoSize | Out-String
'--- largest exact differences'
$out | Sort-Object { $_.ef - $_.eb } -Descending | Select-Object -First 5 | Format-Table c, text, fb, ff, eb, ef -AutoSize | Out-String
