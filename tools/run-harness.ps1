param(
    [string]$PhpApp = "",
    [string]$PhpPort = "8000",
    [string]$RustPort = "8001",
    [switch]$SkipLive,
    [switch]$SkipRustTests
)

# The whole differential gate, in the order a CI job needs it:
#   1. cargo test                     unit + normalize-parity
#   2. seed-parity                    both seeders produce the same rows
#   3. schema-parity                  both databases agree under the contract
#   4. parity run                     live L1-L4 differential against the PHP oracle
#   5. coverage                        every case step names a route the oracle serves
#   6. route-lock                      every oracle route is ported or a named pending port
#   7. Rust tests against the oracle   the Rust half of each ported route, proven live
#
# Usage from the Rust repo root:
#   powershell -File tools/run-harness.ps1
#   powershell -File tools/run-harness.ps1 -SkipLive      # unit gates only
#   powershell -File tools/run-harness.ps1 -SkipRustTests # differential only
#
# The live stages need: PHP on $PhpPort, Rust on $RustPort, and DATABASE_URL pointing at a
# Rust database that `migrate` has run against. Nothing here starts a server: a gate that
# boots its own target can pass while the operator's environment is broken.
#
# `-PhpApp` stays unset here and reaches the child scripts only when the operator set it:
# `powershell -File` rejects `-PhpApp ""` as a missing argument, and the child scripts
# already default to $env:CORED_PHP_APP or the sibling `cored-backend` checkout.

$ErrorActionPreference = "Stop"

$root = Split-Path $PSScriptRoot -Parent
Set-Location $root

# The arguments every child script takes, without the empty strings `-File` can't carry.
$childArgs = @()
if ($PhpApp) {
    $childArgs += @("-PhpApp", $PhpApp)
}

function Step([string]$name, [scriptblock]$run) {
    Write-Host ""
    Write-Host "== $name" -ForegroundColor Cyan
    & $run
    if ($LASTEXITCODE -ne 0) {
        throw "$name failed (exit $LASTEXITCODE)"
    }
}

Step "cargo test" { cargo test --quiet }

Step "seed-parity" { powershell -File tools/seed/seed-parity.ps1 @childArgs }

Step "schema-parity" { powershell -File tools/schema/schema-parity.ps1 @childArgs }

# The portable schema proves itself on the engine the Rust tests run on, not just on MySQL.
Step "schema-parity (sqlite)" {
    $probeArgs = @()
    if ($PhpApp) { $probeArgs += @("-PhpApp", $PhpApp) }
    powershell -File storage/probe/schema-sqlite.ps1 @probeArgs
}

if (-not $SkipLive) {
    Step "parity run" { cargo run --quiet -p parity -- run --php-port $PhpPort --rust-port $RustPort }
    Step "parity coverage" { cargo run --quiet -p parity -- coverage }

    # The Rust half of every ported route: real requests to the live Rust backend, asserted
    # against the same behaviours the oracle dump records. Skips itself when :8001 is down so
    # a missing server is a harness failure, not a silently empty suite.
    if (-not $SkipRustTests) {
        Step "parity route-lock" { cargo run --quiet -p parity -- route-lock }
        Step "rust differential tests" {
            $env:PARITY_RUST_URL = "http://127.0.0.1:$RustPort"
            $env:PARITY_PHP_URL = "http://127.0.0.1:$PhpPort"
            cargo test --quiet -p cored-backend-in-rust --test parity
        }
    }
}

Write-Host ""
Write-Host "harness passed" -ForegroundColor Green
