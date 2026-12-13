# The tester package's layout (scripts\package-layout.ps1) without a build or the runtime: a made-up package from
# package\ with empty stand-ins for the programs and runtime files must pass; each file of the layout before 1.4, a
# cache, saves or a log must not, nor a package without one of its guides.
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
    foreach ($f in 'dilih-stable.exe', 'CHANGELOG.md', 'CREDITS.md', 'LICENSE', 'bin\larp.exe', 'bin\larp-v3.exe', 'bin\bindings.ini', 'bin\BUILD.txt', 'bin\SOURCE-OFFER.txt',
        'bin\msvcp140.dll', 'bin\vcruntime140.dll', 'bin\vcruntime140_1.dll', 'bin\SDL3.dll', 'bin\D3D12\D3D12Core.dll', 'bin\D3D12\d3d12SDKLayers.dll',
        'bin\dlss\nvngx_dlss.dll', 'bin\dlss\nvngx_dlssd.dll', 'bin\fsr\amd_fidelityfx_upscaler_dx12.dll', 'bin\streamline\sl.interposer.dll',
        'bin\streamline\nvngx_dlssg.dll', 'bin\fonts\InterVariable.ttf', 'bin\shader-replace\0123456789abcdef.pixel.dxil',
        'bin\shader-replace\0123456789abcdef.pixel.hdr.dxil', 'bin\licenses\d3d12ma\LICENSE.txt', 'bin\licenses\nis\LICENSE.txt',
        # VISE as the package script puts it (bundled since 1.4).
        'bin\vise\vise_core.dll', 'bin\vise\vise.ini', 'bin\vise\VISE-version.txt', 'bin\vise\VISE-files.txt', 'bin\vise\profiles\1.0.2.1.json',
        'bin\vise\profiles\natives.1.0.2.1.json', 'bin\vise\plugins\vise-luau.asi', 'bin\vise\plugins\vise-menu.asi', 'bin\vise\plugins\vise-vfs.asi',
        'bin\vise\plugins\disabled\vise-mnk.asi', 'bin\vise\licenses\VISE.txt', 'bin\vise\licenses\Luau.txt', 'bin\vise\scripts\examples\freecam.luau',
        'bin\vise\scripts\lib\ui_kit.luau', 'bin\vise\mods\README.txt', 'bin\vise\mods\stream\README.txt', 'bin\licenses\vise\LICENSE.txt',
        'bin\licenses\vise\Luau-LICENSE.txt') { Touch $f }
    $said = @(Test-PackageLayout $dir)
    if ($said) { throw "the package layout fails on a whole package:`n$($said -join "`n")" }
    $n = 0
    # The layout before 1.4, and what never goes into a package.
    foreach ($f in 'configure.cmd', 'series-x.cmd', 'series-s.cmd', 'options.ini', 'controls.ini', 'HOW-TO-PLAY.txt', 'larp-launcher.exe',
        'BUILD.txt', 'SOURCE-OFFER.txt', 'licenses\dlss\LICENSE.txt', 'bin\launch.ps1', 'bin\larp-v4.exe', 'larp-v3.exe', 'bin\configure.ps1', 'cache\shaders\a',
        'data\7952987A\saves\0009000000000001\slot', 'logs\play.log', 'game-dir.txt', 'guides\notes.md', 'bin\D3D12-sm610\D3D12Core.dll',
        # VISE's proxy, installer, tools, SDK and bundle notes never ship; nor its plugins' .disabled\ examples or pictures.
        'bin\vise\xinput1_4.dll', 'xinput1_4.dll', 'bin\xinput1_4.dll', 'bin\vise\Install-VISE.cmd', 'bin\vise\tools\vise-manage.py', 'bin\vise\sdk\luau\vise.d.luau',
        'bin\vise\vise-bundle.json', 'bin\vise\README.md', 'bin\vise\plugins\.disabled\hello.asi', 'bin\vise\scripts\lib\ui_kit_atlas.png', 'bin\vise\vise.log') {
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
    # With VISE's bundle in the package script's cache (no download here): Copy-ViseBundle's files pass the allowlist.
    $viseZip = Get-ChildItem -File (Join-Path $env:USERPROFILE 'larp-play\vise') -Filter 'VISE-Runner-Bundle-*-windows-x64.zip' -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($viseZip) {
        Remove-Item -Recurse -Force (Join-Path $dir 'bin\vise')
        Copy-Item (Join-Path $repo 'package\bin\vise') (Join-Path $dir 'bin\vise') -Recurse
        Copy-ViseBundle $viseZip.FullName (Join-Path $dir 'bin\vise')
        $said = @(Test-PackageLayout $dir)
        if ($said) { throw "the package layout fails with $($viseZip.Name):`n$($said -join "`n")" }
        foreach ($f in 'bin\vise\xinput1_4.dll', 'bin\vise\plugins\vise-mnk.asi', 'bin\vise\Install-VISE.cmd') {
            if (Test-Path (Join-Path $dir $f)) { throw "Copy-ViseBundle put $f in" }
        }
        $files = @(Get-ChildItem -Recurse -File (Join-Path $dir 'bin\vise')).Count
        "package layout: VISE $((Get-Content (Join-Path $dir 'bin\vise\VISE-version.txt')).Trim()) from $($viseZip.Name): $files files, as expected"
    } else { 'package layout: no VISE bundle cached (%USERPROFILE%\larp-play\vise): its files not checked' }
} finally {
    Remove-Item -Recurse -Force $top -ErrorAction SilentlyContinue
}
