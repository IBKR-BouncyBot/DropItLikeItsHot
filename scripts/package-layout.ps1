# The tester package's layout (1.4, owner: "remove all the fat and just have a readme, changelog, credits and the exe,
# then some user guides"), dot-sourced by package-testers.ps1 and test-package-layout.ps1:
#
#   dilih-stable\
#     dilih-stable.exe  README.txt  CHANGELOG.md  CREDITS.md  LICENSE
#     guides\           01-getting-started.txt ... 09-saves.txt
#     bin\              defaults\7952987A\settings.ini (the default settings: the first start copies it to
#                       data\7952987A\ when there is none), larp.exe, larp-avx2.exe (x86-64-v3) and their runtime, bindings.ini, BUILD.txt, SOURCE-OFFER.txt, licenses\,
#                       vise-scripts\autosave.luau (our VISE script, opt-in: the launcher's VISE page copies it into
#                       VISE's scripts\). VISE itself is not in the package (owner 12-12): Add-ons > VISE > Install
#                       downloads it when the player asks; any bin\vise\ file is refused here.
#                       No replacement shaders (owner 12-15: no game-derived shader file in a package; the translator's
#                       rules by hash do their work, docs\dev\NATIVE-RULES.md): bin\shader-replace and any .dxil,
#                       .views or .interface file anywhere are refused here.
#
# The player's saves, settings and cache (data\ and cache\ beside dilih-stable.exe) are never in the package: no data\
# folder at all (#427: a tool that replaces an install's folders with the package's took the saves with it).

# Every file of a package matches one of these (paths from the package's folder, backslashes).
$PackageAllowed = @(
    '^(README\.txt|LICENSE|CREDITS\.md|CHANGELOG\.md|dilih-stable\.exe)$'
    '^guides\\0[1-9]-[a-z0-9-]+\.txt$'
    '^bin\\defaults\\7952987A\\settings\.ini$'
    '^bin\\(larp(-avx2)?\.exe|msvcp140\.dll|vcruntime140(_1)?\.dll|SDL3\.dll|bindings\.ini|BUILD\.txt|SOURCE-OFFER\.txt)$'
    '^bin\\D3D12\\(D3D12Core|d3d12SDKLayers)\.dll$'
    '^bin\\dlss\\nvngx_dlss[dg]?\.dll$'
    '^bin\\streamline\\(sl\.(interposer|common|dlss_g|reflex|pcl)|nvngx_dlssg)\.dll$'
    '^bin\\fsr\\amd_fidelityfx_(loader|upscaler|framegeneration)_dx12\.dll$'
    '^bin\\fonts\\(ChakraPetch-SemiBold|InterVariable|JetBrainsMono-Bold)\.ttf$'
    '^bin\\vise-scripts\\autosave\.luau$'
    '^bin\\licenses\\SOURCES\.txt$'
    '^bin\\licenses\\[^\\]+\\[^\\.]+(\.(txt|md|rtf|pdf|html?))?$'
)
# Never in a package, whatever the list above takes: a replacement shader folder (of any name beginning so, at any
# depth) or a compiled shader or its sidecar.
$PackageNoShaders = '(^|\\)shader-replace[^\\]*\\|\.(dxil|views|interface|reads|hlsl|hlsli)$'
# What must be there.
$PackageRequired = @('dilih-stable.exe', 'README.txt', 'CHANGELOG.md', 'CREDITS.md', 'LICENSE', 'bin\defaults\7952987A\settings.ini',
    'bin\larp.exe', 'bin\larp-avx2.exe', 'bin\bindings.ini', 'bin\BUILD.txt', 'bin\SOURCE-OFFER.txt', 'bin\licenses\SOURCES.txt',
    'guides\01-getting-started.txt', 'guides\02-settings-guide.txt', 'guides\03-controls.txt', 'guides\04-frame-generation.txt',
    'guides\05-performance-tips.txt', 'guides\06-troubleshooting.txt', 'guides\07-where-files-live.txt', 'guides\08-mods-and-autosave.txt', 'guides\09-saves.txt',
    'bin\vise-scripts\autosave.luau')

# The package folder's problems, one line each (none: it is fine).
function Test-PackageLayout([string]$dir) {
    $rel = @(Get-ChildItem -Recurse -File $dir | ForEach-Object { $_.FullName.Substring($dir.Length + 1) })
    foreach ($r in $rel) { if (-not ($PackageAllowed | Where-Object { $r -cmatch $_ }) -or $r -match $PackageNoShaders) { "not for a tester package: $r" } }
    # (an empty one too: nothing reads it, and files appear in folders that exist)
    if (Test-Path (Join-Path $dir 'bin\shader-replace')) { 'a bin\shader-replace folder: a package has no replacement shaders' }
    foreach ($r in $PackageRequired) { if ($rel -notcontains $r) { "missing: $r" } }
    # The top level: the five files, guides\, bin\ and nothing else (empty folders included).
    foreach ($e in Get-ChildItem $dir) {
        if ($e.PSIsContainer -and $e.Name -notin 'guides', 'bin') { "a folder at the top: $($e.Name)" }
    }
}
