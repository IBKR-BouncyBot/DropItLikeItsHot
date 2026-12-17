# Clippy with warnings as errors, then the tests: run before a push or a release (not in the pre-commit
# hook, which stays fast). Stops at the first failure.
#   .\scripts\check.ps1
$ErrorActionPreference = 'Stop'
# '--' quoted: PowerShell keeps a bare -- passed to a function for itself.
function Invoke-Cargo { cargo @args; if ($LASTEXITCODE -ne 0) { throw "cargo $args failed" } }
Push-Location (Split-Path $PSScriptRoot -Parent)
try {
    Invoke-Cargo clippy --workspace --lib --tests '--' -D warnings
    # The feature builds too (diagnostics, Aftermath, Tracy): their code is cfg'd out of the plain build and rotted unseen.
    Invoke-Cargo clippy --workspace --lib --tests --bins --features larp/diagnostics,larp/aftermath,larp/tracy '--' -D warnings
    Invoke-Cargo test -p larp-gpu --lib '--' --test-threads=1
    Invoke-Cargo test -p larp-hle --lib '--' --test-threads=1
    Invoke-Cargo test -p larp-shader --lib
    # Two processes translate the repository's corpus to the same bytes (the game's files: translate-twice.ps1).
    Invoke-Cargo test -p larp-shader --test determinism
    Invoke-Cargo test -p larp-pipeline --lib
    Invoke-Cargo test -p larp --bins
    'check: clippy and tests passed'
} finally {
    Pop-Location
}
