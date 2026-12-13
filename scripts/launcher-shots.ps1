# Pictures of the launcher's views (dilih-stable.exe --shots), for a look at its layout: a scratch package folder
# (the built launcher, an empty bin\larp.exe, a stand-in game folder) and a scratch launcher.ini in a temporary folder,
# and a scratch user folder (DILIH_STABLE_HOME), never the player's own (%LOCALAPPDATA%\dilih-stable) nor a real game. Nothing is started; the windows are drawn off
# the screens and never activated.
#   .\scripts\launcher-shots.ps1 -Out C:\somewhere\shots
# Writes <Out>\100\, <Out>\150\ (every view at 100% and 150% scaling) and <Out>\150-text125\ (150% with Windows'
# text at 125%), and the 22 reference views side by side in <Out> (20-22 from 150-text125, the rest from 100).
# -Theme dark|light|contrast|oled and -Accent orange|blue|green|purple|red|pink draw them in that theme (1.4; launcher.ini's
# theme= and accent=); without them, the defaults (Dark, orange).
param([Parameter(Mandatory = $true)][string]$Out, [string]$Theme = '', [string]$Accent = '')
$ErrorActionPreference = 'Stop'
$repo = Split-Path $PSScriptRoot -Parent
$exe = Join-Path $repo 'target\launcher\dilih-stable.exe'
if (-not (Test-Path $exe)) { throw "build the launcher first (scripts\build-launcher.ps1): no $exe" }
$scratch = Join-Path ([IO.Path]::GetTempPath()) ('larp-launcher-shots-' + [Guid]::NewGuid().ToString('N'))
$pkg = Join-Path $scratch 'dilih-stable'
$game = Join-Path $scratch 'game'
New-Item -ItemType Directory -Force (Join-Path $pkg 'bin\shader-replace'), $game, (Join-Path $pkg 'data') | Out-Null
Copy-Item $exe $pkg
New-Item -ItemType File (Join-Path $pkg 'bin\larp.exe') | Out-Null
New-Item -ItemType File (Join-Path $pkg 'bin\shader-replace\0123456789abcdef.pixel.dxil') | Out-Null
Copy-Item (Join-Path $repo 'crates\larp-hle\src\modules\gameinput\bindings.txt') (Join-Path $pkg 'bin\bindings.ini')
New-Item -ItemType File (Join-Path $game 'game_scarlett_master.exe'), (Join-Path $game 'shaders.rpf') | Out-Null
try {
    foreach ($run in @(@{ Name = '100'; Dpi = '96'; Text = '100' }, @{ Name = '150'; Dpi = '144'; Text = '100' }, @{ Name = '150-text125'; Dpi = '144'; Text = '125' })) {
        $store = Join-Path $scratch ('store-' + $run.Name)
        New-Item -ItemType Directory -Force $store | Out-Null
        $look = $(if ($Theme) { "theme=$Theme`n" } else { '' }) + $(if ($Accent) { "accent=$Accent`n" } else { '' })
        [IO.File]::WriteAllText((Join-Path $store 'launcher.ini'), "game_exe=$($game -replace '\\', '\\')\\game_scarlett_master.exe`nreset_14=done`n$look")
        $env:LARP_LAUNCHER_DIR = $store
        $env:LARP_LAUNCHER_TEST_DPI = $run.Dpi
        $env:LARP_LAUNCHER_TEST_TEXT = $run.Text
        $env:LARP_LAUNCHER_NO_UPDATE_CHECK = '1'
        $env:DILIH_STABLE_HOME = Join-Path $scratch ('user-' + $run.Name)
        $dir = Join-Path $Out $run.Name
        New-Item -ItemType Directory -Force $dir | Out-Null
        $p = Start-Process -FilePath (Join-Path $pkg 'dilih-stable.exe') -ArgumentList '--shots', "`"$dir`"" -PassThru -Wait
        "shots $($run.Name): exit $($p.ExitCode)"
    }
    Get-ChildItem (Join-Path $Out '100') -Filter '*.png' | Where-Object { $_.Name -notmatch '^2[0-2]-' } | Copy-Item -Destination $Out
    Get-ChildItem (Join-Path $Out '150-text125') -Filter '*.png' | Where-Object { $_.Name -match '^2[0-2]-' } | Copy-Item -Destination $Out
} finally {
    Remove-Item Env:LARP_LAUNCHER_DIR, Env:LARP_LAUNCHER_TEST_DPI, Env:LARP_LAUNCHER_TEST_TEXT, Env:LARP_LAUNCHER_NO_UPDATE_CHECK, Env:DILIH_STABLE_HOME -ErrorAction SilentlyContinue
    Remove-Item -Recurse -Force $scratch -ErrorAction SilentlyContinue
}
