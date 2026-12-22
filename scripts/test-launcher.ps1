# Compiles the launcher with launcher\tests\*.cs into target\launcher\launcher-tests.exe and runs it, then
# asks the launcher itself what Play would start (--print-env; nothing is started, its own settings file is
# kept in a temporary folder).
#   .\scripts\test-launcher.ps1
$ErrorActionPreference = 'Stop'
$repo = Split-Path $PSScriptRoot -Parent
$csc = Join-Path $env:WINDIR 'Microsoft.NET\Framework64\v4.0.30319\csc.exe'
$out = Join-Path $repo 'target\launcher'
New-Item -ItemType Directory -Force $out | Out-Null
$exe = Join-Path $out 'launcher-tests.exe'
$bindings = Join-Path $repo 'crates\larp-hle\src\modules\gameinput\bindings.txt'
$classic = Join-Path $repo 'crates\larp-hle\src\modules\gameinput\bindings-classic.txt'
# larp's switch names (scripts\known-switches.ps1), for Further switches' check (1.4).
$switches = Join-Path $repo 'launcher\known-switches.txt'
$settings = Join-Path $repo 'package\bin\defaults\7952987A\settings.ini'
& $csc -nologo -platform:x64 "-out:$exe" -main:Larp.LauncherTests "-resource:$bindings,bindings.txt" "-resource:$classic,bindings-classic.txt" "-resource:$switches,known-switches.txt" "-resource:$settings,settings.ini" -r:System.dll -r:System.Drawing.dll -r:System.Windows.Forms.dll -r:System.IO.Compression.dll -r:System.IO.Compression.FileSystem.dll -r:System.Management.dll (Join-Path $repo 'launcher\*.cs') (Join-Path $repo 'launcher\tests\*.cs')
if ($LASTEXITCODE -ne 0) { throw 'the launcher tests did not compile' }
# The unit tests make and delete the launcher's settings folder (Store.Dir): never the player's own
# %LOCALAPPDATA%\larp-launcher (it deleted it on every run since 12-06).
$env:LARP_LAUNCHER_DIR = Join-Path ([IO.Path]::GetTempPath()) ("larp-launcher-unit-" + [Guid]::NewGuid().ToString('N'))
& $exe $repo
if ($LASTEXITCODE -ne 0) { throw 'launcher tests failed' }

& (Join-Path $PSScriptRoot 'build-launcher.ps1') | Out-Null
$env:LARP_LAUNCHER_DIR = Join-Path ([IO.Path]::GetTempPath()) ("larp-launcher-test-" + [Guid]::NewGuid().ToString('N'))
# The user folder (saves, settings.ini, cache) of a temporary folder too: never the player's %LOCALAPPDATA%\dilih-stable.
$env:DILIH_STABLE_HOME = Join-Path ([IO.Path]::GetTempPath()) ("larp-launcher-test-user-" + [Guid]::NewGuid().ToString('N'))
try {
    # A window program: its output is read through a pipe, which also waits for it.
    $said = (& (Join-Path $out 'dilih-stable.exe') --print-env | Out-String)
    # VISE off by default (owner 12-12: the player's choice), its proxy stopped too.
    foreach ($want in '--console series-x --execute -- -skipToIIS', 'resolution = auto', 'upscaler_mode = performance', 'window = borderless', 'LARP_VISE=0', 'VISE_DISABLE_BOOTSTRAP=1') {
        if (-not $said.Contains($want)) { throw "--print-env does not say '$want':`n$said" }
    }
    # Vignette on (as the game ships), the game's hidden menus off, Developer mode off (a fresh install).
    foreach ($not in 'LARP_NO_VIGNETTE', 'LARP_GRAPHICS_MENU', 'LARP_DEV') {
        if ($said.Contains($not)) { throw "--print-env says '$not' by default:`n$said" }
    }
    # The folders a run is given: the install's own (owner 12-12; here the launcher's folder, with no larp.exe beside it).
    foreach ($want in "LARP_CACHE_DIR=$out\cache", "LARP_DATA_DIR=$out\data") {
        if (-not $said.Contains($want)) { throw "--print-env does not say '$want':`n$said" }
    }
    'launcher --print-env: as expected'
} finally {
    Remove-Item Env:LARP_LAUNCHER_DIR, Env:DILIH_STABLE_HOME
}

# The package's layout against its allowlist (no build, no runtime: a made-up package from package\).
& (Join-Path $PSScriptRoot 'test-package-layout.ps1')
