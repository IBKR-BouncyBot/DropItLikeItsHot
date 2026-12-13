# Writes launcher\known-switches.txt: every "LARP_..." name in larp's Rust sources (crates\ and apps\), one a line,
# sorted, for the launcher's Further switches (a line naming a switch larp doesn't know shows in yellow). The launcher
# builds take the file as a resource; the launcher tests check it still matches the sources, so run this after adding a
# switch:   .\scripts\known-switches.ps1
$ErrorActionPreference = 'Stop'
$repo = Split-Path $PSScriptRoot -Parent
$names = New-Object 'System.Collections.Generic.SortedSet[string]' ([StringComparer]::Ordinal)
foreach ($dir in 'crates', 'apps') {
    Get-ChildItem -Recurse -File -Filter *.rs (Join-Path $repo $dir) | ForEach-Object {
        foreach ($m in [regex]::Matches([IO.File]::ReadAllText($_.FullName), '"(LARP_[A-Z0-9_]*[A-Z0-9])"')) { [void]$names.Add($m.Groups[1].Value) }
    }
}
$out = Join-Path $repo 'launcher\known-switches.txt'
[IO.File]::WriteAllText($out, (($names -join "`n") + "`n"), (New-Object Text.UTF8Encoding $false))
"$($names.Count) names in $out"
