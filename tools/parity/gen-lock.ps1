param(
    [string]$PhpApp = ""
)

# Write `baseline/php-v1-routes.jsonl` from the oracle and force every route it serves
# into `baseline/route-lock.yml` as `pending`, keeping the hand-written `ported` and
# `exempt` entries.
#
# This is a scaffold, not a pass: run it after the oracle gains a route, then move each new
# entry into `ported` (with the test that proves it) as the port lands. `parity route-lock`
# stays red until then, which is the point.

$ErrorActionPreference = "Stop"

$root = Split-Path (Split-Path $PSScriptRoot -Parent) -Parent
Set-Location $root

if ($PhpApp) {
    php tools/parity/php-routes.php $PhpApp | Set-Content -Encoding utf8 tools/parity/baseline/php-v1-routes.jsonl
} else {
    php tools/parity/php-routes.php | Set-Content -Encoding utf8 tools/parity/baseline/php-v1-routes.jsonl
}

$rows = Get-Content tools/parity/baseline/php-v1-routes.jsonl | ForEach-Object { $_ | ConvertFrom-Json }

# Hand-written entries survive: the scaffold only adds what the lock does not know.
$lock = Get-Content tools/parity/baseline/route-lock.yml -Raw
$known = @()
if ($lock -match '(?s)ported:(.*?)(pending:|$)') {
    $known += [regex]::Matches($Matches[1], "- '?([A-Z]+ /[^'\r\n]+)'?") | ForEach-Object { $_.Groups[1].Value.Trim() }
}
if ($lock -match '(?s)pending:(.*)$') {
    $known += [regex]::Matches($Matches[1], "- '?([^'\r\n]+)'?") | ForEach-Object { $_.Groups[1].Value.Trim() }
}
if ($lock -match '(?s)exempt:(.*?)ported:') {
    $known += [regex]::Matches($Matches[1], "([A-Z]+ /[^:]+):") | ForEach-Object { $_.Groups[1].Value.Trim() }
}

# A wildcard entry covers every method the oracle registers on that URI.
$knownUris = $known | Where-Object { $_ -like '* *' } | ForEach-Object { ($_ -split ' ', 2)[1] }

$pending = @()
foreach ($row in $rows) {
    $methods = $row.method -split '\|' | Where-Object { $_ -and $_ -ne 'HEAD' }
    foreach ($method in $methods) {
        $key = "$method /$($row.uri)"
        if ($known -contains $key) { continue }
        if ($knownUris -contains "/$($row.uri)") { continue }
        $pending += $key
    }
}

$pending = $pending | Sort-Object -Unique
$block = @()
if ($pending.Count -gt 0) {
    $block += "pending:"
    $block += "  - area: unported"
    $block += "    reason: named by gen-lock; retire with the domain that lands"
    $block += "    routes:"
    $block += $pending | ForEach-Object { "      - '$_'" }
}

if ($lock -match '(?s)pending:') {
    $lock = $lock.Substring(0, $lock.IndexOf("pending:")).TrimEnd() + "`n"
}
$lock = $lock.TrimEnd() + "`n`n" + ($block -join "`n") + "`n"

Set-Content -Encoding utf8 tools/parity/baseline/route-lock.yml $lock

Write-Host "$($rows.Count) oracle routes recorded; $($pending.Count) uncovered key(s) listed as pending." -ForegroundColor Yellow
