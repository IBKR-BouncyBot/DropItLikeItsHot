# Writes launcher\known-switches.txt: every switch of the registry (crates\dilih-core\src\registry.rs), one "LARP_..."
# name a line, sorted, for the launcher's Further switches (a line naming a switch larp doesn't know shows in yellow).
# The launcher builds take the file as a resource. dilih-core's tests hold the file to the registry and the registry
# to the "LARP_..." names in the Rust sources, and the launcher tests check the file against the sources too, so add a
# new switch to the registry, then run this:   .\scripts\known-switches.ps1
$ErrorActionPreference = 'Stop'
$repo = Split-Path $PSScriptRoot -Parent
$env:DILIH_WRITE_KNOWN_SWITCHES = '1'
try { cargo test --manifest-path (Join-Path $repo 'Cargo.toml') -p dilih-core --test sources the_launchers_list_is_the_registry }
finally { Remove-Item Env:DILIH_WRITE_KNOWN_SWITCHES }
if ($LASTEXITCODE -ne 0) { throw 'known-switches.txt was not written' }
"$((Get-Content (Join-Path $repo 'launcher\known-switches.txt')).Count) names in launcher\known-switches.txt"
