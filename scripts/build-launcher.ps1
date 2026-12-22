# Builds the launcher (launcher\*.cs) into target\launcher\dilih-stable.exe (larp-launcher.exe before 1.4) with the C# compiler of the
# .NET Framework that Windows 10 and 11 have; nothing to install. From DILIH's scripts\build-launcher.ps1.
#   .\scripts\build-launcher.ps1
# The launcher starts larp.exe from its own folder or a bin folder beside it: copy dilih-stable.exe there
# (into a package's bin\, beside larp.exe, or into the package's folder above bin\). Build larp first: its
# build makes the icon (target\icon\larp.ico).
#   -Programs <file>  larp.exe's and larp-avx2.exe's SHA-256 (sha256sum's format), built into the launcher: it starts
#                     either as administrator only when the file there still has it (launcher\AdminRun.cs). The
#                     package script passes it; a launcher built without it (a development build) checks nothing.
param([string]$Programs)
$ErrorActionPreference = 'Stop'
$repo = Split-Path $PSScriptRoot -Parent
$csc = Join-Path $env:WINDIR 'Microsoft.NET\Framework64\v4.0.30319\csc.exe'
if (-not (Test-Path $csc)) { throw "No $csc (the .NET Framework 4 compiler)." }
$out = Join-Path $repo 'target\launcher'
New-Item -ItemType Directory -Force $out | Out-Null
$exe = Join-Path $out 'dilih-stable.exe'
# The DILIH logo as the exe's icon: target\icon\larp.ico, which building larp makes (apps\larp\build.rs).
$icon = Join-Path $repo 'target\icon\larp.ico'
$iconArg = @()
if (Test-Path $icon) { $iconArg = @("-win32icon:$icon") } else { Write-Warning "no $icon (build larp first): the launcher gets no icon" }
# The default bindings.ini layouts (mouse and keyboard since 1.4, larp-frontier's presets: the game's Default and
# Classic control schemes), for the Controls page's key bindings and its Default keys / Classic keys.
$bindings = Join-Path $repo 'crates\larp-hle\src\modules\gameinput\bindings.txt'
$classic = Join-Path $repo 'crates\larp-hle\src\modules\gameinput\bindings-classic.txt'
# larp's switch names (scripts\known-switches.ps1), for Further switches' check (1.4).
$switches = Join-Path $repo 'launcher\known-switches.txt'
# The package's default settings.ini (1.4), for a user folder that has none and no install to take it from (Seed.cs).
$settings = Join-Path $repo 'package\bin\defaults\7952987A\settings.ini'
$programsArg = @()
if ($Programs) {
    if (-not (Test-Path $Programs)) { throw "no $Programs" }
    $programsArg = @("-resource:$Programs,programs.sha256")
}
& $csc -nologo -target:winexe -platform:x64 -optimize+ "-out:$exe" @iconArg @programsArg "-resource:$bindings,bindings.txt" "-resource:$classic,bindings-classic.txt" "-resource:$switches,known-switches.txt" "-resource:$settings,settings.ini" -r:System.dll -r:System.Drawing.dll -r:System.Windows.Forms.dll -r:System.IO.Compression.dll -r:System.IO.Compression.FileSystem.dll -r:System.Management.dll (Join-Path $repo 'launcher\*.cs')
if ($LASTEXITCODE -ne 0) { throw 'the launcher did not compile' }
"built $exe"
