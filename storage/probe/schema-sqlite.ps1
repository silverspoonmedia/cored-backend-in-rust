param(
    [string]$PhpApp = ""
)

# Live `schema-parity` gate, SQLite edition: one SQLite file per backend, both read back through
# the same PRAGMAs, so the portable-Rust schema proves itself on the database the tests use.
$ErrorActionPreference = "Stop"

$root = Split-Path (Split-Path $PSScriptRoot -Parent) -Parent
Set-Location $root

if (-not $PhpApp) { $PhpApp = $env:CORED_PHP_APP }
if (-not $PhpApp) { $PhpApp = Join-Path (Split-Path $root -Parent) "cored-backend" }

$phpDb = Join-Path $root "storage/probe/php.sqlite"
$rustDb = Join-Path $root "storage/probe/rust.sqlite"

# PHP: migrate into its own file so the oracle's working database is never touched.
if (Test-Path $phpDb) { Remove-Item $phpDb }
New-Item -ItemType File -Force $phpDb | Out-Null
Push-Location $PhpApp
$env:DB_CONNECTION = "sqlite"
$env:DB_DATABASE = $phpDb
php artisan migrate:fresh --force | Select-Object -Last 1
Remove-Item Env:\DB_CONNECTION
Remove-Item Env:\DB_DATABASE
Pop-Location

# Rust: the same, through the app's own migrator.
if (Test-Path $rustDb) { Remove-Item $rustDb }
$env:DATABASE_URL = "sqlite://$($rustDb -replace '\\','/')`?mode=rwc"
cargo run --quiet --bin cored-backend-in-rust -- migrate:fresh | Select-Object -Last 1

$tmp = [System.IO.Path]::GetTempPath()
$phpDump = Join-Path $tmp "schema-sqlite-php.json"
$rustDump = Join-Path $tmp "schema-sqlite-rust.json"

Push-Location $PhpApp
$env:DB_CONNECTION = "sqlite"
$env:DB_DATABASE = $phpDb
php "$root/tools/schema/php.php" "--app=$PhpApp" | Out-File -Encoding utf8 $phpDump
Remove-Item Env:\DB_CONNECTION
Remove-Item Env:\DB_DATABASE
Pop-Location

cargo run --quiet -p schema -- --url "sqlite://$($rustDb -replace '\\','/')" | Out-File -Encoding utf8 $rustDump

$payload = [ordered]@{
    expected = (Get-Content $phpDump -Raw | ConvertFrom-Json)
    actual   = (Get-Content $rustDump -Raw | ConvertFrom-Json)
} | ConvertTo-Json -Depth 60 -Compress

$inputFile = Join-Path $tmp "schema-sqlite-input.json"
[System.IO.File]::WriteAllText($inputFile, $payload, (New-Object System.Text.UTF8Encoding($false)))

$gate = & cmd /c "cargo run --quiet -p parity -- schema-parity < `"$inputFile`""
$gate
if ($LASTEXITCODE -ne 0) { throw "schema-parity (sqlite) failed (gate exit $LASTEXITCODE)" }
Write-Host "schema-parity (sqlite) passed"
