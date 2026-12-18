param(
    [string]$PhpApp = "",
    [string]$PhpUrl = "mysql://root@127.0.0.1/cored-backend",
    [string]$RustUrl = "",
    [switch]$Fresh
)

# Live `schema-parity` gate. Dumps the logical schema of both live databases through the
# same SQL, then diffs them under tools/schema/contract.json:
#   powershell -File tools/schema/schema-parity.ps1 [-Fresh] [-PhpApp <checkout>]
#
# The PHP side reads the database its .env points at; the Rust side reads
# $env:DATABASE_URL (or -RustUrl) after running the Rust migrations into it. Nothing here
# creates a database: a gate that silently migrates its own target can pass while the real
# environment is broken.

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

if (-not $RustUrl) {
    $RustUrl = $env:DATABASE_URL
}

if (-not $RustUrl) {
    throw "Set `$env:DATABASE_URL (or pass -RustUrl) to the Rust database to compare."
}

$tmp = [System.IO.Path]::GetTempPath()
$phpDump = Join-Path $tmp "schema-parity-php.json"
$rustDump = Join-Path $tmp "schema-parity-rust.json"

php "$PSScriptRoot/php.php" "--app=$PhpApp" | Out-File -Encoding utf8 $phpDump
if ($LASTEXITCODE -ne 0) { throw "PHP schema dump failed" }

if ($Fresh) {
    $env:DATABASE_URL = $RustUrl
    cargo run --quiet --bin cored-backend-in-rust -- migrate:fresh | Out-Null
    if ($LASTEXITCODE -ne 0) { throw "Rust migration failed" }
}

cargo run --quiet -p schema -- --url $RustUrl | Out-File -Encoding utf8 $rustDump
if ($LASTEXITCODE -ne 0) { throw "Rust schema dump failed" }

$payload = [ordered]@{
    expected = (Get-Content $phpDump -Raw | ConvertFrom-Json)
    actual   = (Get-Content $rustDump -Raw | ConvertFrom-Json)
} | ConvertTo-Json -Depth 60 -Compress

$inputFile = Join-Path $tmp "schema-parity-input.json"
[System.IO.File]::WriteAllText($inputFile, $payload, (New-Object System.Text.UTF8Encoding($false)))

$gate = & cmd /c "cargo run --quiet -p parity -- schema-parity < `"$inputFile`""
$gate
if ($LASTEXITCODE -ne 0) { throw "schema-parity failed (gate exit $LASTEXITCODE)" }
Write-Host "schema-parity passed"
