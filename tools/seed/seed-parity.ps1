param(
    [string]$PhpApp = "",
    [switch]$Fresh
)

# Live `seed-parity` gate: seeds the PHP oracle and the Rust plan from the same
# fixtures, then compares the canonical dumps. Run from the Rust repo root:
#   powershell -File tools/seed/seed-parity.ps1 [-Fresh] [-PhpApp <checkout>]
#
# The PHP checkout defaults to $env:CORED_PHP_APP, else a sibling `cored-backend`.

$ErrorActionPreference = "Stop"

$root = Split-Path (Split-Path $PSScriptRoot -Parent) -Parent
Set-Location $root

if (-not $PhpApp) {
    $PhpApp = $env:CORED_PHP_APP
}

if (-not $PhpApp) {
    $PhpApp = Join-Path (Split-Path $root -Parent) "cored-backend"
}

if (-not (Test-Path (Join-Path $PhpApp "bootstrap/app.php"))) {
    throw "PHP application not found at '$PhpApp'. Set `$env:CORED_PHP_APP or pass -PhpApp <checkout>."
}

$tmp = [System.IO.Path]::GetTempPath()
$phpDump = Join-Path $tmp "seed-parity-php.json"
$rustDump = Join-Path $tmp "seed-parity-rust.json"

$phpArgs = @("$root/tools/seed/php.php", "--app=$PhpApp", "--dump")
if ($Fresh) { $phpArgs += "--fresh" }

php @phpArgs | Out-File -Encoding utf8 $phpDump
if ($LASTEXITCODE -ne 0) { throw "PHP seeder failed" }

cargo run --quiet -p seed | Out-File -Encoding utf8 $rustDump
if ($LASTEXITCODE -ne 0) { throw "Rust seeder failed" }

$phpJson = (Get-Content $phpDump -Raw | ConvertFrom-Json) | ConvertTo-Json -Depth 20 -Compress
$rustJson = (Get-Content $rustDump -Raw | ConvertFrom-Json) | ConvertTo-Json -Depth 20 -Compress
$payload = [ordered]@{ php = ($phpJson | ConvertFrom-Json); rust = ($rustJson | ConvertFrom-Json) } | ConvertTo-Json -Depth 20 -Compress

# Written to a file: piping into a native command mangles the JSON (each line
# becomes its own string and ConvertTo-Json would rather quote than fail).
$inputFile = Join-Path $tmp "seed-parity-input.json"
[System.IO.File]::WriteAllText($inputFile, $payload, (New-Object System.Text.UTF8Encoding($false)))

# `cargo run` replaces stdin for the child process, so the payload is redirected
# through the shell (`< file`) rather than piped from PowerShell.
$gate = & cmd /c "cargo run --quiet -p parity -- seed-parity < `"$inputFile`""
$gate
if ($LASTEXITCODE -ne 0) { throw "seed-parity failed (gate exit $LASTEXITCODE)" }
Write-Host "seed-parity passed"
