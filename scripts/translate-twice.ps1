# Translation determinism over real files: `larp translate --list` twice, in two processes of the same build, and
# every program's DXIL digest must be the same in both. Exit code 1 and the differing lines when not.
#   .\scripts\translate-twice.ps1 <larp.exe> <game file or folder>...
# (the game's shaders.rpf, game.exe, XboxBvhBuilder.dll and amd_fidelityfx_upscaler_xbox.dll: about 25,700
# programs, some 4 minutes a run). Run it with the switches of the build under test; LARP_TRANSLATE_ONLY=<hash>,...
# narrows it. The repository's own small corpus is checked by `cargo test -p larp-shader --test determinism`.
param([Parameter(Mandatory)][string]$Larp, [Parameter(Mandatory, ValueFromRemainingArguments)][string[]]$Paths)
$ErrorActionPreference = 'Stop'
$env:LARP_LIST_DXIL_DIGEST = '1'
function Get-Digests {
    $lines = & $Larp translate --list @Paths
    if ($LASTEXITCODE -ne 0) { throw "larp translate failed ($LASTEXITCODE)" }
    @($lines | Where-Object { $_ -match '  dxil [0-9a-f]{16} \d+ bytes$' })
}
$a = Get-Digests
$b = Get-Digests
if ($a.Count -eq 0) { throw 'no translations listed' }
$diff = @(Compare-Object $a $b)
if ($diff.Count -ne 0) {
    $diff | ForEach-Object { "$($_.SideIndicator) $($_.InputObject)" }
    "translate-twice: $($diff.Count) differing lines of $($a.Count) translations"
    exit 1
}
"translate-twice: $($a.Count) translations, 0 differing digests"
