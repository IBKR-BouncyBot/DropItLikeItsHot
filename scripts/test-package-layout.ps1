# The tester package's layout (scripts\package-layout.ps1) without a build or the runtime: a made-up package from
# package\ with empty stand-ins for the programs and runtime files must pass; each file of the layout before 1.4, a
# cache, saves, a log or any of VISE's files must not, nor a package without one of its guides.
#   .\scripts\test-package-layout.ps1      (scripts\test-launcher.ps1 runs it)
$ErrorActionPreference = 'Stop'
$repo = Split-Path $PSScriptRoot -Parent
. (Join-Path $PSScriptRoot 'package-layout.ps1')
$top = Join-Path ([IO.Path]::GetTempPath()) ('larp-package-layout-' + [Guid]::NewGuid().ToString('N'))
$dir = Join-Path $top 'dilih-stable'
function Touch([string]$rel) {
    $f = Join-Path $dir $rel
    New-Item -ItemType Directory -Force (Split-Path $f -Parent) | Out-Null
    Set-Content -Path $f -Value 'x' -Encoding ASCII
}
try {
    New-Item -ItemType Directory -Force $dir | Out-Null
    Copy-Item (Join-Path $repo 'package\*') $dir -Recurse
    foreach ($f in 'dilih-stable.exe', 'CHANGELOG.md', 'CREDITS.md', 'LICENSE', 'bin\larp.exe', 'bin\larp-avx2.exe', 'bin\bindings.ini', 'bin\BUILD.txt', 'bin\SOURCE-OFFER.txt',
        'bin\msvcp140.dll', 'bin\vcruntime140.dll', 'bin\vcruntime140_1.dll', 'bin\SDL3.dll', 'bin\D3D12\D3D12Core.dll', 'bin\D3D12\d3d12SDKLayers.dll',
        'bin\dlss\nvngx_dlss.dll', 'bin\dlss\nvngx_dlssd.dll', 'bin\fsr\amd_fidelityfx_upscaler_dx12.dll', 'bin\streamline\sl.interposer.dll',
        'bin\streamline\nvngx_dlssg.dll', 'bin\fonts\InterVariable.ttf', 'bin\shader-replace\0123456789abcdef.pixel.dxil',
        'bin\shader-replace\0123456789abcdef.pixel.hdr.dxil', 'bin\licenses\d3d12ma\LICENSE.txt', 'bin\licenses\nis\LICENSE.txt') { Touch $f }
    $said = @(Test-PackageLayout $dir)
    if ($said) { throw "the package layout fails on a whole package:`n$($said -join "`n")" }
    $n = 0
    # The layout before 1.4, and what never goes into a package.
    foreach ($f in 'configure.cmd', 'series-x.cmd', 'series-s.cmd', 'options.ini', 'controls.ini', 'HOW-TO-PLAY.txt', 'larp-launcher.exe',
        'BUILD.txt', 'SOURCE-OFFER.txt', 'licenses\dlss\LICENSE.txt', 'bin\launch.ps1', 'bin\larp-v4.exe', 'larp-avx2.exe', 'bin\larp-v3.exe', 'bin\configure.ps1', 'cache\shaders\a',
        'data\7952987A\saves\0009000000000001\slot', 'logs\play.log', 'game-dir.txt', 'guides\notes.md', 'bin\D3D12-sm610\D3D12Core.dll',
        # VISE is not in the package (owner 12-12: the launcher downloads it when asked): none of its files, nor its proxy.
        'bin\vise\vise_core.dll', 'bin\vise\vise.ini', 'bin\vise\plugins\vise-luau.asi', 'bin\vise\plugins\.disabled\vise-mnk.asi', 'bin\vise\scripts\examples\freecam.luau',
        'bin\vise\xinput1_4.dll', 'xinput1_4.dll', 'bin\xinput1_4.dll',
        # The autosave script is opt-in: only in bin\vise-scripts\, never where VISE runs it, nor another script there.
        'bin\vise\scripts\autosave.luau', 'bin\vise\optional\autosave.luau', 'bin\vise-scripts\other.luau') {
        Touch $f
        if (-not @(Test-PackageLayout $dir)) { throw "the package layout takes $f" }
        Remove-Item -Recurse -Force (Join-Path $dir $f)
        $n++
    }
    # Empty folders the files left: a folder at the top that is not guides, data or bin is refused too.
    foreach ($d in 'licenses', 'cache', 'logs') { Remove-Item -Recurse -Force (Join-Path $dir $d) -ErrorAction SilentlyContinue }
    New-Item -ItemType Directory (Join-Path $dir 'cache') | Out-Null
    if (-not @(Test-PackageLayout $dir)) { throw 'the package layout takes an empty cache\ folder' }
    Remove-Item (Join-Path $dir 'cache')
    Remove-Item (Join-Path $dir 'guides\03-controls.txt')
    if (-not (@(Test-PackageLayout $dir) -match 'missing: guides\\03-controls.txt')) { throw 'the package layout takes a package without guides\03-controls.txt' }
    Touch 'guides\03-controls.txt'   # back, for the checks below
    "package layout: as expected ($n files refused)"
} finally {
    Remove-Item -Recurse -Force $top -ErrorAction SilentlyContinue
}
