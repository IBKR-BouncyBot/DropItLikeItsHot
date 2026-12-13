# The tester package's layout (1.4, owner: "remove all the fat and just have a readme, changelog, credits and the exe,
# then some user guides"), dot-sourced by package-testers.ps1 and test-package-layout.ps1:
#
#   dilih-stable\
#     dilih-stable.exe  README.txt  CHANGELOG.md  CREDITS.md  LICENSE
#     guides\           01-getting-started.txt ... 09-saves.txt
#     data\7952987A\settings.ini   the default settings a new user folder is made from (no saves)
#     bin\              larp.exe, larp-v3.exe (x86-64-v3) and their runtime, bindings.ini, BUILD.txt, SOURCE-OFFER.txt, licenses\,
#                       vise\ (VISE, bundled and on since 1.4, with scripts\autosave.luau)
#
# The saves, settings and cache live in %LOCALAPPDATA%\dilih-stable, never in the package.

# Every file of a package matches one of these (paths from the package's folder, backslashes).
$PackageAllowed = @(
    '^(README\.txt|LICENSE|CREDITS\.md|CHANGELOG\.md|dilih-stable\.exe)$'
    '^guides\\0[1-9]-[a-z0-9-]+\.txt$'
    '^data\\7952987A\\settings\.ini$'
    '^bin\\(larp(-v3)?\.exe|msvcp140\.dll|vcruntime140(_1)?\.dll|SDL3\.dll|bindings\.ini|BUILD\.txt|SOURCE-OFFER\.txt)$'
    '^bin\\D3D12\\(D3D12Core|d3d12SDKLayers)\.dll$'
    '^bin\\dlss\\nvngx_dlss[dg]?\.dll$'
    '^bin\\streamline\\(sl\.(interposer|common|dlss_g|reflex|pcl)|nvngx_dlssg)\.dll$'
    '^bin\\fsr\\amd_fidelityfx_(loader|upscaler|framegeneration)_dx12\.dll$'
    '^bin\\fonts\\(ChakraPetch-SemiBold|InterVariable|JetBrainsMono-Bold)\.ttf$'
    '^bin\\vise\\scripts\\autosave\.luau$'
    # VISE's own files (scripts\package-testers.ps1, as the launcher's VISE installer takes them); never its xinput1_4.dll.
    '^bin\\vise\\(vise_core\.dll|vise\.ini|VISE-version\.txt|VISE-files\.txt)$'
    '^bin\\vise\\profiles\\[A-Za-z0-9][A-Za-z0-9._-]*\.json$'
    '^bin\\vise\\plugins\\(disabled\\)?[A-Za-z0-9][A-Za-z0-9._-]*\.asi$'
    '^bin\\vise\\licenses\\[A-Za-z0-9][A-Za-z0-9._-]*\.txt$'
    '^bin\\vise\\scripts\\([A-Za-z0-9][A-Za-z0-9._-]*\\)+[A-Za-z0-9][A-Za-z0-9._-]*\.luau?$'
    '^bin\\vise\\mods\\([A-Za-z0-9][A-Za-z0-9._-]*\\)*[A-Za-z0-9][A-Za-z0-9._-]*\.txt$'
    '^bin\\shader-replace\\[0-9a-f]{16}\.(compute|pixel|vertex|mesh)\.(dxil|views|interface)$'
    '^bin\\shader-replace\\[0-9a-f]{16}\.(compute|pixel)\.(hdr|atlas|novig|lamp|leaf)\.dxil$'
    '^bin\\licenses\\SOURCES\.txt$'
    '^bin\\licenses\\[^\\]+\\[^\\.]+(\.(txt|md|rtf|pdf|html?))?$'
)
# What must be there.
$PackageRequired = @('dilih-stable.exe', 'README.txt', 'CHANGELOG.md', 'CREDITS.md', 'LICENSE', 'data\7952987A\settings.ini',
    'bin\larp.exe', 'bin\larp-v3.exe', 'bin\bindings.ini', 'bin\BUILD.txt', 'bin\SOURCE-OFFER.txt', 'bin\licenses\SOURCES.txt',
    'guides\01-getting-started.txt', 'guides\02-settings-guide.txt', 'guides\03-controls.txt', 'guides\04-frame-generation.txt',
    'guides\05-performance-tips.txt', 'guides\06-troubleshooting.txt', 'guides\07-where-files-live.txt', 'guides\08-mods-and-autosave.txt', 'guides\09-saves.txt',
    'bin\vise\vise_core.dll', 'bin\vise\vise.ini', 'bin\vise\VISE-version.txt', 'bin\vise\VISE-files.txt', 'bin\vise\scripts\autosave.luau',
    'bin\licenses\vise\LICENSE.txt')

# The package folder's problems, one line each (none: it is fine).
function Test-PackageLayout([string]$dir) {
    $rel = @(Get-ChildItem -Recurse -File $dir | ForEach-Object { $_.FullName.Substring($dir.Length + 1) })
    foreach ($r in $rel) { if (-not ($PackageAllowed | Where-Object { $r -cmatch $_ })) { "not for a tester package: $r" } }
    foreach ($r in $PackageRequired) { if ($rel -notcontains $r) { "missing: $r" } }
    # The top level: the five files, guides\, data\, bin\ and nothing else (empty folders included).
    foreach ($e in Get-ChildItem $dir) {
        if ($e.PSIsContainer -and $e.Name -notin 'guides', 'data', 'bin') { "a folder at the top: $($e.Name)" }
    }
    # data\ is the default settings only: never saves.
    if ($rel -like 'data\*\saves\*') { 'saves in data\' }
}

# VISE's release bundle `$zip` (VISE-Runner-Bundle-<version>-windows-x64.zip, already checked against its SHA-256) into
# `$vise` (a package's bin\vise\): the files the launcher's VISE installer takes (launcher\Vise.cs, Target and Place):
# vise_core.dll, vise.ini, profiles\*.json, plugins\*.asi (vise-mnk.asi, VISE's own keyboard and mouse, in
# plugins\disabled\), licenses\*.txt, scripts\**.luau (VISE runs only scripts\*.luau: its examples\ and lib\ stay idle)
# and the mods\ notes; never its xinput1_4.dll, installer, tools or SDK. Then VISE-version.txt and the launcher's record
# VISE-files.txt (Add-ons > VISE > Verify, Remove: VISE's program files, not the player's vise.ini, scripts or mods).
function Copy-ViseBundle([string]$zip, [string]$vise) {
    $zipName = [IO.Path]::GetFileName($zip)
    if ($zipName -notmatch '^VISE-Runner-Bundle-([0-9][0-9A-Za-z.-]*)-windows-x64\.zip$') { throw "$zipName is not VISE's Windows runner bundle" }
    $version = $Matches[1]
    $top = $zipName.Substring(0, $zipName.Length - 4)
    Add-Type -AssemblyName System.IO.Compression, System.IO.Compression.FileSystem
    $record = New-Object System.Collections.Generic.List[string]
    $archive = [IO.Compression.ZipFile]::OpenRead($zip)
    try {
        foreach ($e in $archive.Entries) {
            if (-not $e.FullName.StartsWith("$top/", [StringComparison]::Ordinal) -or $e.FullName.EndsWith('/')) { continue }
            $parts = $e.FullName.Substring($top.Length + 1).Split('/')
            if ($parts | Where-Object { $_ -notmatch '^[A-Za-z0-9][A-Za-z0-9._-]*$' }) { continue }
            $name = $parts[-1]; $ext = [IO.Path]::GetExtension($name).ToLowerInvariant(); $first = $parts[0].ToLowerInvariant()
            $keep = $false
            if ($parts.Count -eq 1) { $keep = $name -eq 'vise.ini'; $ok = $keep -or $name -eq 'vise_core.dll' }
            elseif ($first -eq 'profiles') { $ok = $parts.Count -eq 2 -and $ext -eq '.json' }
            elseif ($first -eq 'plugins') { $ok = $parts.Count -eq 2 -and $ext -eq '.asi' }
            elseif ($first -eq 'licenses') { $ok = $parts.Count -eq 2 -and $ext -eq '.txt' }
            elseif ($first -eq 'scripts') { $ok = $keep = $ext -in '.luau', '.lua' }
            elseif ($first -eq 'mods') { $ok = $keep = $ext -eq '.txt' }
            else { $ok = $false }
            if (-not $ok) { continue }
            $rel = $parts -join '\'
            if ($rel -eq 'plugins\vise-mnk.asi') { $rel = 'plugins\disabled\vise-mnk.asi' }
            $dest = Join-Path $vise $rel
            if (Test-Path $dest) { throw "VISE's $rel would replace a file already in $vise" }
            New-Item -ItemType Directory -Force (Split-Path $dest -Parent) | Out-Null
            [IO.Compression.ZipFileExtensions]::ExtractToFile($e, $dest)
            if (-not $keep) { $record.Add("$((Get-FileHash $dest -Algorithm SHA256).Hash)  $rel") }
        }
    } finally { $archive.Dispose() }
    foreach ($f in 'vise_core.dll', 'vise.ini', 'plugins\vise-luau.asi', 'licenses\VISE.txt') {
        if (-not (Test-Path (Join-Path $vise $f))) { throw "VISE $version's bundle has no $f" }
    }
    [IO.File]::WriteAllText((Join-Path $vise 'VISE-version.txt'), "$version`r`n", (New-Object Text.ASCIIEncoding))
    [IO.File]::WriteAllText((Join-Path $vise 'VISE-files.txt'), (($record -join "`r`n") + "`r`n"), (New-Object Text.UTF8Encoding $false))
}
