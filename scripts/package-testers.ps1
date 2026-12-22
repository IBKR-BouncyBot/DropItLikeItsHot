# The tester package of dilih-stable (larp-dilih before 1.4), in one command (from DILIH's scripts\package-testers.ps1).
# Its layout since 1.4 (scripts\package-layout.ps1, owner: "remove all the fat"): dilih-stable.exe (the launcher),
# README.txt (package\README.txt), CHANGELOG.md, CREDITS.md and LICENSE at the top; guides\ (package\guides: the user
# guides); no data\ folder (#427: the player's saves and settings live in the install's data\, which no package may replace);
# bin\ with defaults\7952987A\settings.ini (package\bin\defaults: the default settings, copied to data\ at the first start), larp.exe, larp-avx2.exe (the same larp for processors with AVX2, x86-64-v3; the launcher picks) and its runtime, bindings.ini (mouse and keyboard's keys since 1.4: the default layout), BUILD.txt
# (commit, date, what is in it), SOURCE-OFFER.txt (GPL-3.0 section 6(b): no source in the package) and licenses\
# (package\bin\licenses: the runtime's licence texts, SOURCES.txt says from where). The saves, settings and cache live in
# the install's data\ and cache\, never in the package. CNF's no-launcher scripts (configure.cmd, series-x.cmd, series-s.cmd,
# options.ini) and HOW-TO-PLAY.txt were dropped in 1.4.
# It goes into a folder outside the repository and its .zip, with SHA256SUMS.txt (the zip's SHA-256, in
# sha256sum's format) beside them; nothing is uploaded. Upload SHA256SUMS.txt with the zip: the launcher's Update to
# X.Y installs only a release that has it.
#
# The build is a clean checkout of the commit to package in a folder outside the user profile (-BuildDir), so
# no path of this PC ends up in the programs; the script stops if one does. The package's own files (package\)
# come from this script's checkout, so any commit can be packaged.
#
#   powershell -ExecutionPolicy Bypass -File .\scripts\package-testers.ps1 -Branch dilih-stable [-Commit <rev>]
#
#   -Branch <name>  the branch to package (origin's when it has one, else the local one); named in BUILD.txt
#   -Commit <rev>   a commit of that branch instead of its tip
#   -InternalShaders
#                   INTERNAL BUILDS ONLY, never for a release or a tester (owner, 2026-12-15: a package has no
#                   replacement shader files; what they fixed is applied by the translator's rules by hash,
#                   docs\dev\NATIVE-RULES.md). With it the compiled replacement shaders built from LARP_SHADERS_DIR
#                   (edited translations of the game's own shaders) go into bin\shader-replace, the zip is named
#                   -internal, and BUILD.txt says so. larp reads them only when told where:
#                   LARP_SHADER_REPLACE=<package>\bin\shader-replace. Off by default: no folder, no file.
#   -AtlasDir <folder>
#                   the Atlas tables (atlas-effects.txt, atlas-cells.txt, atlas-textures.txt; default
#                   %USERPROFILE%\larp-atlas), made from the game's own files: built into larp.exe compressed
#                   (LARP_ATLAS_DIR), never in the package as files. The script stops without them (the Atlas and,
#                   since RC4, the texture budget v2 that reads atlas-textures.txt are on by default).
#   -Runtime <folder>
#                   laid out as CNF's bin\ (default %USERPROFILE%\larp-play\bin, read only): D3D12\ (Agility SDK,
#                   the version agility.rs names), dlss\, fsr\, streamline\ (NVIDIA Streamline SDK 2.14: sl.*.dll and
#                   nvngx_dlssg.dll, for the Skodar frame generator), fonts\ (the overlay's three fonts, as
#                   scripts\get-runtime.ps1 puts them there: checked against the same SHA-256)
#   -VcRedist <folder>
#                   the Visual C++ runtime (default: the newest x64 Microsoft.VC*.CRT of the installed Visual Studio)
#   -Contact <text> how to ask for the source, in SOURCE-OFFER.txt (default: in the channel or server the
#                   package came from; the owner's decision: no personal contact in the package)
#   -BuildDir       the checkout and its cargo target (default C:\build\larp-dilih); removed at the end
#   -KeepBuild      leave it
#   -Out <folder>   where the package goes (default %USERPROFILE%\larp-packages)
#
# Never in the package: replacement shaders (bin\shader-replace, any .dxil), ray-tracing position fetch's preview
# runtime (D3D12-sm610, shader-replace-610; it is
# off by default), game files, saves, caches, logs. The last step lists every file against an allowlist.
# Run it only when no game runs (heavy.sh): a release build takes several GB of RAM.
param(
    [string]$Branch = 'dilih-stable',
    [string]$Commit = '',
    [switch]$InternalShaders,
    [string]$AtlasDir = (Join-Path $env:USERPROFILE 'larp-atlas'),
    [string]$Runtime = (Join-Path $env:USERPROFILE 'larp-play\bin'),
    [string]$VcRedist = '',
    [string]$Contact = 'Request the complete corresponding source of this build in the channel or server where you obtained this package.',
    [string]$BuildDir = 'C:\build\larp-dilih',
    [switch]$KeepBuild,
    [string]$Out = (Join-Path $env:USERPROFILE 'larp-packages')
)
$ErrorActionPreference = 'Stop'
$here = Split-Path $PSScriptRoot -Parent
. (Join-Path $PSScriptRoot 'package-layout.ps1')
if (Get-Process larp, larp-avx2, larp-v3, larp-cnf, dilih -ErrorAction SilentlyContinue) { throw 'larp.exe (or dilih.exe) runs: package when the game is closed' }
$Out = [IO.Path]::GetFullPath($Out)
$BuildDir = [IO.Path]::GetFullPath($BuildDir)
if ($Out.StartsWith($here, [StringComparison]::OrdinalIgnoreCase)) { throw "-Out must be outside the repository: $Out" }
if ($BuildDir.StartsWith($env:USERPROFILE, [StringComparison]::OrdinalIgnoreCase)) { throw "-BuildDir must be outside $env:USERPROFILE" }
if ($InternalShaders -and -not $env:LARP_SHADERS_DIR) { throw '-InternalShaders needs LARP_SHADERS_DIR (the shader sources the build compiles)' }
# A package's build compiles no replacement shader (apps\larp\build.rs compiles what LARP_SHADERS_DIR names).
$shadersDir = $env:LARP_SHADERS_DIR
if (-not $InternalShaders) { Remove-Item Env:LARP_SHADERS_DIR -ErrorAction SilentlyContinue }
foreach ($t in 'atlas-effects.txt', 'atlas-cells.txt', 'atlas-textures.txt') {
    if (-not (Test-Path -PathType Leaf (Join-Path $AtlasDir $t))) { throw "no $t in $AtlasDir (-AtlasDir): a package without the Atlas tables built in would lose the Atlas" }
}

# The commit, and a clean checkout of it (a detached worktree of this repository).
& git -C $here fetch -q origin
$ref = $Branch
& git -C $here rev-parse -q --verify "refs/remotes/origin/$Branch" | Out-Null
if ($LASTEXITCODE -eq 0) { $ref = "origin/$Branch" }
$rev = if ($Commit) { $Commit } else { $ref }
$full = (& git -C $here rev-parse --verify "$rev^{commit}").Trim()
if ($LASTEXITCODE -ne 0) { throw "no commit $rev" }
& git -C $here merge-base --is-ancestor $full $ref
if ($LASTEXITCODE -ne 0) { throw "$rev is not on $ref" }
$commitShort = $full.Substring(0, 9)
$commitDate = (& git -C $here show -s --format=%ci $full).Trim()
$scriptCommit = (& git -C $here rev-parse --short=9 HEAD).Trim()
if (Test-Path $BuildDir) {
    # Only a worktree this script made is removed; anything else there stops it.
    if (-not (Test-Path (Join-Path $BuildDir '.git') -PathType Leaf)) { throw "$BuildDir exists and is not a worktree: move it away" }
    & git -C $here worktree remove --force $BuildDir
    if ($LASTEXITCODE -ne 0) { throw "could not remove the worktree $BuildDir" }
}
& git -C $here worktree add --detach $BuildDir $full
if ($LASTEXITCODE -ne 0) { throw "could not check out $full into $BuildDir" }

# The runtime's D3D12 DLLs must be the version larp.exe exports (D3D12SDKVersion): never the preview.
$sdk = [regex]::Match((Get-Content -Raw (Join-Path $BuildDir 'apps\larp\src\agility.rs')), 'D3D12SDKVersion: (?:u32 = |AtomicU32 = AtomicU32::new\()(\d+)').Groups[1].Value
foreach ($f in 'D3D12Core.dll', 'd3d12SDKLayers.dll') {
    $v = (Get-Item (Join-Path $Runtime "D3D12\$f")).VersionInfo.FileVersion
    if (-not $sdk -or -not $v.StartsWith("1.$sdk.")) { throw "$Runtime\D3D12\$f is $v, larp.exe asks for 1.$sdk" }
}
$coreVersion = (Get-Item (Join-Path $Runtime 'D3D12\D3D12Core.dll')).VersionInfo.FileVersion

# The Visual C++ runtime: Visual Studio's redistributable folder (its licence's Distributable List).
if (-not $VcRedist) {
    $vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
    $vs = & $vswhere -all -products * -property installationPath
    $VcRedist = Get-ChildItem -Directory ($vs | ForEach-Object { Join-Path $_ 'VC\Redist\MSVC\14.*\x64\Microsoft.VC*.CRT' }) |
        Sort-Object { [version]$_.Parent.Parent.Name } | Select-Object -Last 1 -ExpandProperty FullName
    if (-not $VcRedist) { throw 'no Visual C++ redistributable in the installed Visual Studio: name one with -VcRedist' }
}

# larp.exe and the launcher, built in the checkout (larp's build makes the icon the launcher's build takes,
# target\icon\larp.ico; with -InternalShaders it also compiles the replacement shaders into
# <checkout>\target\shader-replace).
# Source paths in the program's messages: the checkout's as '.', the cargo registry's as '~'.
# Two programs of one commit (1.4): larp.exe for every x86-64 processor (target\), then larp-avx2.exe, the same built
# with -C target-cpu=x86-64-v3 into its own target folder (target-v3\); the launcher starts larp-avx2.exe where the
# processor has AVX2 (launcher\CpuLevel.cs). One after the other: both builds write target\shader-replace and
# target\icon, and larp-avx2.exe must not be older than larp.exe (the launcher takes an older one as left over).
# The version (the launcher's: 1.4.0.0 is 1.4, 1.4.1.0 is 1.4.1) and the release's label (its
# AssemblyInformationalVersion, "1.5 RC2" for a playtest; the version when it has none). The label is built into
# larp.exe (STABLE_PACKAGE_VERSION: F10's header and Version row say it) and names the package.
$launcherCs = Get-Content -Raw (Join-Path $BuildDir 'launcher\Launcher.cs')
$asm = [regex]::Match($launcherCs, 'AssemblyVersion\("(\d+)\.(\d+)\.(\d+)').Groups
if (-not $asm[1].Success) { throw 'no AssemblyVersion in launcher\Launcher.cs' }
$version = "$($asm[1].Value).$($asm[2].Value)" + $(if ($asm[3].Value -ne '0') { ".$($asm[3].Value)" } else { '' })
$info = [regex]::Match($launcherCs, 'AssemblyInformationalVersion\("([^"]+)"\)')
$label = if ($info.Success -and $info.Groups[1].Value.Trim()) { $info.Groups[1].Value.Trim() } else { $version }
if ($label -notmatch '^[0-9A-Za-z. -]+$') { throw "the release label '$label' (launcher\Launcher.cs) has characters a file name cannot take" }
$fileLabel = $label -replace ' ', '-'
$remap = "--remap-path-prefix=$($env:USERPROFILE)=~ --remap-path-prefix=$BuildDir=."
$env:LARP_ATLAS_DIR = $AtlasDir   # (crates\larp-gpu\build.rs: the build fails if the tables are not there)
Push-Location $BuildDir
$ErrorActionPreference = 'Continue'   # (cargo writes its progress to the error stream)
try {
    $env:STABLE_PACKAGE_VERSION = $label
    $env:RUSTFLAGS = $remap
    & cargo build --release --locked -p larp --target-dir (Join-Path $BuildDir 'target'); $built = $LASTEXITCODE
    if ($built -eq 0) {
        $env:RUSTFLAGS = "$remap -C target-cpu=x86-64-v3"
        & cargo build --release --locked -p larp --target-dir (Join-Path $BuildDir 'target-v3'); $builtV3 = $LASTEXITCODE
    }
}
finally { Pop-Location; Remove-Item Env:RUSTFLAGS, Env:LARP_ATLAS_DIR, Env:STABLE_PACKAGE_VERSION -ErrorAction SilentlyContinue; if ($shadersDir) { $env:LARP_SHADERS_DIR = $shadersDir }; $ErrorActionPreference = 'Stop' }
if ($built -ne 0) { throw 'larp did not build' }
if ($builtV3 -ne 0) { throw 'larp (x86-64-v3) did not build' }
$larp = Join-Path $BuildDir 'target\release\larp.exe'
$larpV3 = Join-Path $BuildDir 'target-v3\release\larp-avx2.exe'
Copy-Item (Join-Path $BuildDir 'target-v3\release\larp.exe') $larpV3 -Force
# The two programs' SHA-256, built into the launcher: it starts them as administrator (the NVIDIA shader heap,
# Windows Developer Mode) only when the file in bin\ still has it (launcher\AdminRun.cs, 1.4 security review).
$programs = Join-Path $BuildDir 'target\launcher-programs.sha256'
(@($larp, $larpV3) | ForEach-Object { "$((Get-FileHash $_ -Algorithm SHA256).Hash.ToLowerInvariant())  $(Split-Path $_ -Leaf)" }) -join "`n" |
    Set-Content -NoNewline -Encoding ascii $programs
$buildLauncher = Join-Path $BuildDir 'scripts\build-launcher.ps1'
if ((Get-Command $buildLauncher).Parameters.ContainsKey('Programs')) { & $buildLauncher -Programs $programs }
else { Write-Warning "$buildLauncher has no -Programs (a branch before it): its launcher checks nothing before an administrator start"; & $buildLauncher }
$launcher = Join-Path $BuildDir 'target\launcher\dilih-stable.exe'

# No path of this PC's user in either program, as 8-bit or UTF-16 text (the strings check).
$userPath = '[A-Za-z]:[\\/]+Users[\\/]+' + [regex]::Escape($env:USERNAME) + '\b'
foreach ($exe in $larp, $larpV3, $launcher) {
    $bytes = [IO.File]::ReadAllBytes($exe)
    $texts = @([Text.Encoding]::GetEncoding(28591).GetString($bytes), [Text.Encoding]::Unicode.GetString($bytes),
        [Text.Encoding]::Unicode.GetString($bytes, 1, $bytes.Length - 1))
    $hit = $texts | ForEach-Object { [regex]::Match($_, $userPath, 'IgnoreCase') } | Where-Object Success | Select-Object -First 1
    if ($hit) { throw "$exe holds a path of this PC's user ($($hit.Value)...)" }
}

# dilih-stable-<label>.zip with one top folder, dilih-stable, in <Out>\dilih-stable-<label>-<commit>\ (the label's
# spaces as '-': 1.5-RC2; $version and $label above).
$name = "dilih-stable-$fileLabel-$commitShort"
$work = Join-Path $Out $name
$dir = Join-Path $work 'dilih-stable'
Remove-Item -Recurse -Force $work -ErrorAction SilentlyContinue
New-Item -ItemType Directory $work | Out-Null
$bin = Join-Path $dir 'bin'
New-Item -ItemType Directory $dir | Out-Null
Copy-Item (Join-Path $here 'package\*') $dir -Recurse
foreach ($d in 'D3D12', 'dlss', 'fsr', 'streamline', 'fonts') { New-Item -ItemType Directory -Force (Join-Path $bin $d) | Out-Null }
# The overlay's fonts (SIL OFL 1.1; licenses\fonts): the official files get-runtime.ps1 pins, by the same SHA-256.
$fontSha = [ordered]@{
    'ChakraPetch-SemiBold.ttf' = '45264DE3204DDBD5FB3E14A2402ACD5C630D16650AE5FC221D2C52DA46A6734B'
    'InterVariable.ttf'        = '29160A80FF49DDCAB2C97711247E08B1FAB27A484A329CE8B813D820DC559031'
    'JetBrainsMono-Bold.ttf'   = '5590990C82E097397517F275F430AF4546E1C45CFF408BDE4255DAD142479DCB'
}
foreach ($f in $fontSha.Keys) {
    $src = Join-Path $Runtime "fonts\$f"
    if (-not (Test-Path $src)) { throw "no $f in $Runtime\fonts (scripts\get-runtime.ps1 -Target $Runtime fetches it)" }
    if ((Get-FileHash $src -Algorithm SHA256).Hash -ne $fontSha[$f]) { throw "$src is not the official file (SHA-256 differs)" }
    Copy-Item $src (Join-Path $bin 'fonts')
}
Copy-Item $larp $bin
Copy-Item $larpV3 $bin
# Mouse and keyboard's keys (1.4, larp-frontier's default layout) as bin\bindings.ini beside larp.exe, which the
# launcher gives larp (LARP_MNK_BINDINGS, LARP_NATIVE_BINDINGS); the repository keeps it as bindings.txt (.ini is
# not an allowed type).
Copy-Item (Join-Path $BuildDir 'crates\larp-hle\src\modules\gameinput\bindings.txt') (Join-Path $bin 'bindings.ini')
Copy-Item $launcher $dir
foreach ($f in 'LICENSE', 'CREDITS.md', 'CHANGELOG.md') { Copy-Item (Join-Path $BuildDir $f) $dir }
Copy-Item (Join-Path $Runtime 'D3D12\D3D12Core.dll'), (Join-Path $Runtime 'D3D12\d3d12SDKLayers.dll') (Join-Path $bin 'D3D12')
Copy-Item (Join-Path $Runtime 'dlss\nvngx_dlss*.dll') (Join-Path $bin 'dlss')
Copy-Item (Join-Path $Runtime 'fsr\amd_fidelityfx_*_dx12.dll') (Join-Path $bin 'fsr')
# NVIDIA Streamline (MIT; nvngx_dlssg under the DLSS licence) for the Skodar frame generator (owner 2026-12-06:
# "ship streamline with it"): the six files it loads, each signed by NVIDIA.
$slFiles = 'sl.interposer.dll', 'sl.common.dll', 'sl.dlss_g.dll', 'sl.reflex.dll', 'sl.pcl.dll', 'nvngx_dlssg.dll'
foreach ($f in $slFiles) {
    $src = Join-Path $Runtime "streamline\$f"
    if (-not (Test-Path $src)) { throw "no $f in $Runtime\streamline (NVIDIA Streamline SDK 2.14 bin\x64)" }
    $sig = Get-AuthenticodeSignature $src
    if ($sig.Status -ne 'Valid' -or $sig.SignerCertificate.Subject -notmatch 'NVIDIA Corporation') { throw "$src is not signed by NVIDIA" }
    Copy-Item $src (Join-Path $bin 'streamline')
}
foreach ($f in 'msvcp140.dll', 'vcruntime140.dll', 'vcruntime140_1.dll') { Copy-Item (Join-Path $VcRedist $f) $bin }
# SDL3 (zlib): DualShock 4 / DualSense pads; without it larp sees XInput pads only.
if (-not (Test-Path (Join-Path $Runtime 'SDL3.dll'))) { throw "no SDL3.dll in $Runtime (the official SDL3 win32-x64 release)" }
Copy-Item (Join-Path $Runtime 'SDL3.dll') $bin

# VISE is not in the package (owner 12-12): the launcher's Add-ons > VISE > Install downloads the newest release when
# the player asks (launcher\Vise.cs). Our autosave script ships in bin\vise-scripts\ (package\bin\vise-scripts), outside
# VISE's folder, so installing or removing VISE never touches it; the launcher copies it into VISE's scripts\ on request.

# Licences: the runtime's come with package\bin\licenses; ours (compiled into larp.exe) from the checkout.
$lic = Join-Path $bin 'licenses'
foreach ($part in 'D3D12', 'dlss', 'fsr', 'vcruntime', 'sdl', 'streamline', 'fonts', 'fontdue', 'libdeflate') {
    if (-not (Get-ChildItem -File (Join-Path $lic $part) -ErrorAction SilentlyContinue)) { throw "no licence text in package\bin\licenses\$part" }
}
New-Item -ItemType Directory -Force (Join-Path $lic 'd3d12ma'), (Join-Path $lic 'nis'), (Join-Path $lic 'native-truekeys'), (Join-Path $lic 'ffx-denoiser') | Out-Null
Copy-Item (Join-Path $BuildDir 'crates\larp-gpu\d3d12ma\LICENSE.txt'), (Join-Path $BuildDir 'crates\larp-gpu\d3d12ma\NOTICES.txt') (Join-Path $lic 'd3d12ma')
Copy-Item (Join-Path $BuildDir 'crates\larp-gpu\src\nis\LICENSE.txt') (Join-Path $lic 'nis')
# AMD FidelityFX Denoiser 1.2 (MIT): the reflection passes in larp.exe (LARP_OWN_DENOISER; third-party\ffx-denoiser).
Copy-Item (Join-Path $BuildDir 'third-party\ffx-denoiser\LICENSE.txt') (Join-Path $lic 'ffx-denoiser')
# Night6767's native-truekeys (MIT): the native keyboard and mouse in larp.exe (crates\larp-hle\src\native_input.rs).
Copy-Item (Join-Path $BuildDir 'crates\larp-hle\native-truekeys-LICENSE.txt') (Join-Path $lic 'native-truekeys\LICENSE.txt')

# Replacement shaders: none in a package. -InternalShaders (internal builds only): the outputs of today's sources
# (the build never deletes an output whose source went).
$shaderCount = 0
if ($InternalShaders) {
    New-Item -ItemType Directory -Force (Join-Path $bin 'shader-replace') | Out-Null
    $replaceSrc = Join-Path $env:LARP_SHADERS_DIR 'replace'
    $compiled = Join-Path $BuildDir 'target\shader-replace'
    foreach ($src in Get-ChildItem -File (Join-Path $replaceSrc '*.hlsl')) {
        $base = [IO.Path]::GetFileNameWithoutExtension($src.Name)
        $dxil = Join-Path $compiled "$base.dxil"
        if (-not (Test-Path $dxil)) { throw "no ${dxil}: the build did not compile $($src.Name)" }
        Copy-Item $dxil (Join-Path $bin 'shader-replace')
        foreach ($ext in '.views', '.interface') {
            if (Test-Path (Join-Path $replaceSrc "$base$ext")) { Copy-Item (Join-Path $compiled "$base$ext") (Join-Path $bin 'shader-replace') }
        }
        $shaderCount++
    }
    if ($shaderCount -eq 0) { throw "no replacement shader sources in $replaceSrc" }
    # 1.3: the variants build.rs compiles from replace-hdr (HDR tone mapping, loaded with HDR and a tone mapper),
    # replace-atlas (the local-shadow atlas layout, on by default) and replace-novig (Vignette Off), beside the
    # plain programs: <hash>.<stage>.<variant>.dxil. Without them the package ran unlike the tested build.
    # 1.4: replace-lamp (the lamp shadow fix) and replace-leaf (the sun shadows' alpha test), both on by default.
    # 1.4.1: replace-vodka (VODKA's replacements, LARP_VODKA_SHADERS, on by default, =0 turns it off) and
    # replace-fast (the twins without `precise`, LARP_FAST_REPLACE=1, off by default); only their compiled .dxil ship.
    # Rework: no replace-novig any more (Vignette Off is the translator's rule; the .novig files are not read).
    $variantCount = 0
    foreach ($v in 'replace-hdr', 'replace-atlas', 'replace-lamp', 'replace-leaf', 'replace-vodka', 'replace-fast') {
        $vsrc = Join-Path $env:LARP_SHADERS_DIR $v
        if (-not (Test-Path $vsrc)) { continue }
        foreach ($src in Get-ChildItem -File (Join-Path $vsrc '*.hlsl')) {
            $base = [IO.Path]::GetFileNameWithoutExtension($src.Name)
            $dxil = Join-Path $compiled "$base.dxil"
            if (-not (Test-Path $dxil)) { throw "no ${dxil}: the build did not compile $v\$($src.Name)" }
            Copy-Item $dxil (Join-Path $bin 'shader-replace')
            $variantCount++
        }
    }
}

$today = Get-Date
@(
    "Written offer for source code (GNU General Public License version 3, section 6(b))"
    ''
    "This package holds dilih-stable $label, built $($today.ToString('yyyy-MM-dd')) from commit $full ($Branch). It is"
    'larp by CNF (GPL-3.0) with changes by DropItLikeItsHot; CREDITS.md names every project it'
    'comes from. bin\larp.exe, bin\larp-avx2.exe and dilih-stable.exe are licensed under the GNU General Public License, version 3'
    'or (at your option) any later version; the full text is in LICENSE.'
    ''
    'The source code is not included in this package. For at least three years from'
    "$($today.ToString('yyyy-MM-dd')) (until $($today.AddYears(3).ToString('yyyy-MM-dd'))), anyone who has this package can have the"
    'complete corresponding source code of this build, as section 1 of the licence defines it, at no more than'
    'the cost of physically supplying it, or for download at no charge.'
    ''
    "    $Contact"
    ''
    "Name the commit above ($commitShort)."
    ''
    'This program is free software: you can redistribute it and/or modify it under the terms of the GNU General'
    'Public License as published by the Free Software Foundation, either version 3 of the License, or (at your'
    'option) any later version. This program is distributed in the hope that it will be useful, but WITHOUT ANY'
    'WARRANTY; without even the implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the'
    'GNU General Public License for more details: LICENSE, or https://www.gnu.org/licenses/.'
    ''
    'The third-party files in bin\ (Microsoft, NVIDIA, AMD) are not covered by the GPL; their own licences are'
    'in bin\licenses\.'
) | Set-Content -Path (Join-Path $bin 'SOURCE-OFFER.txt') -Encoding ASCII

function Get-Version([string]$file) { (Get-Item (Join-Path $bin $file)).VersionInfo.FileVersion }
@(
    "dilih-stable $label, package $name"
    "Built $($today.ToString('yyyy-MM-dd HH:mm')) from branch $Branch, commit $full ($commitDate), in a clean checkout."
    "Packaged by scripts\package-testers.ps1 of commit $scriptCommit."
    "Replacement shaders: $(if ($InternalShaders) { "INTERNAL BUILD, NOT FOR DISTRIBUTION: $shaderCount in bin\shader-replace plus $variantCount variants, read only with LARP_SHADER_REPLACE=<this folder>\bin\shader-replace" } else { 'none (native rules)' })"
    'Programs: bin\larp.exe for every x86-64 processor; bin\larp-avx2.exe the same, built with -C target-cpu=x86-64-v3 (AVX2), which the launcher starts where the processor has it (Settings > Advanced > CPU build).'
    'Ray-tracing position fetch: off, and its preview runtime is not in the package.'
    'VISE: not included; Add-ons > VISE > Install downloads the newest release (github.com/letilav0/VISE, MIT) when asked. The autosave script is in bin\vise-scripts.'
    "Runtime: Agility SDK D3D12Core $coreVersion, DLSS $(Get-Version 'dlss\nvngx_dlss.dll'), FSR upscaler $(Get-Version 'fsr\amd_fidelityfx_upscaler_dx12.dll'), Visual C++ runtime $(Get-Version 'vcruntime140.dll')."
    'Licences: LICENSE (GPL-3.0-or-later), bin\licenses\ (SOURCES.txt says where each comes from). Source: bin\SOURCE-OFFER.txt.'
) | Set-Content -Path (Join-Path $bin 'BUILD.txt') -Encoding ASCII

# Every file against the allowlist (scripts\package-layout.ps1): no game data (the Atlas tables are inside larp.exe,
# never loose), no preview runtime, no cache, save or log, nothing of the layout before 1.4.
$files = Get-ChildItem -Recurse -File $dir
$rel = $files | ForEach-Object { $_.FullName.Substring($dir.Length + 1) }
$bad = @(Test-PackageLayout $dir)
# (an internal build's own shader files are the one thing the layout refuses that it may hold)
if ($InternalShaders) { $bad = @($bad | Where-Object { $_ -notmatch '^(not for a tester package: bin\\shader-replace\\[0-9a-f]{16}\.[a-z.]+|a bin\\shader-replace folder: .*)$' }) }
if ($bad) { throw "not a tester package: $($bad -join '; ')" }

$zip = Join-Path $work "dilih-stable-$fileLabel$(if ($InternalShaders) { '-internal' }).zip"
Remove-Item $zip -ErrorAction SilentlyContinue
# Entry names with '/', as zip has them (.NET Framework writes '\' unless told).
[AppContext]::SetSwitch('Switch.System.IO.Compression.ZipFile.UseBackslash', $false)
Add-Type -AssemblyName System.IO.Compression.FileSystem
[IO.Compression.ZipFile]::CreateFromDirectory($dir, $zip, [IO.Compression.CompressionLevel]::Optimal, $true)
# SHA256SUMS.txt beside the zip, in sha256sum's format (lower-case hash, two spaces, the name; LF), for the
# release page: `sha256sum -c SHA256SUMS.txt`, or PowerShell's Get-FileHash against the line. (Nipeno's PR, e74722d7.)
$sums = Join-Path $work 'SHA256SUMS.txt'
$zipHash = (Get-FileHash $zip -Algorithm SHA256).Hash.ToLowerInvariant()
[IO.File]::WriteAllText($sums, "$zipHash  $(Split-Path $zip -Leaf)`n", [Text.Encoding]::ASCII)
if (-not $KeepBuild) { & git -C $here worktree remove --force $BuildDir }
$files | ForEach-Object { '{0,12:N0}  {1}' -f $_.Length, $_.FullName.Substring($dir.Length + 1) }
'{0,12:N0}  in {1} files; zip {2:N0} bytes' -f ($files | Measure-Object Length -Sum).Sum, $files.Count, (Get-Item $zip).Length
"package: $zip"
"SHA-256: $sums ($zipHash)"
