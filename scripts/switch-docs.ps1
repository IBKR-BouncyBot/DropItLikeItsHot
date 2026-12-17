# Writes the table of every switch in docs\SWITCHES.md (between its two marker lines) from the registry
# (crates\dilih-core\src\registry.rs): name, type, default, values, when it is read, the crate that reads it and its
# one line. dilih-core's tests hold the table to the registry, so after changing an entry run this:
#   .\scripts\switch-docs.ps1
$ErrorActionPreference = 'Stop'
$repo = Split-Path $PSScriptRoot -Parent
$env:DILIH_WRITE_SWITCH_DOCS = '1'
try { cargo test --manifest-path (Join-Path $repo 'Cargo.toml') -p dilih-core --test sources the_switch_table_of_the_docs_is_the_registry }
finally { Remove-Item Env:DILIH_WRITE_SWITCH_DOCS }
if ($LASTEXITCODE -ne 0) { throw 'the switch table was not written' }
