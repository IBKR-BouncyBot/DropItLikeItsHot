# Makes the cutscene pipeline list (crates/larp-gpu/src/pipeline/cutscene.rs, LARP_CUTSCENE_PIPELINES): the keys
# of title pipelines larp makes at their creation and keeps, so a cutscene finds them made. The list is keys alone
# (no byte of the game), but it is made from play, so it lives outside the repository as the Atlas tables do
# (docs/asset-policy.md): write it into the folder LARP_ATLAS_DIR names, and a build packs it into larp.exe; or into
# a pipeline cache folder (<LARP_CACHE_DIR>\pipelines) to try it without a rebuild.
#
# What goes in, each key once, with why:
#   seed       every key of the -Seed files (default: the cold-run list in crates/larp-game/src/early_pipelines,
#              from the loading screen into the first mission, which opens with a cutscene);
#   cinematic  every key a run first asked for while a cinematic ran (cinematic-pipelines.txt of each -Caches
#              folder; written with LARP_CAMERA_PLACES on: play or skip through cutscenes to capture more);
#   character  keys of the -Caches folders' used-pipelines.txt and chunk-asks.tsv whose shader names (from the
#              -KeyDump) are a character's: people, skinned meshes, hair, their shadows (-CharacterPattern).
# With -KeyDump, keys it does not have (another game build, or a dump older than the list) are left out unless
# -KeepUnknown; quad mask variant keys are always left out (made with their base at the menu already).
#
#   .\scripts\cutscene-pipelines.ps1 -Caches C:\Users\me\larp\cache\pipelines,C:\Users\me\larp-test\cache\pipelines `
#       -KeyDump C:\work\esle\pipeline-keys-state.tsv -Out $env:LARP_ATLAS_DIR\cutscene-pipelines.txt
#
# The key dump: LARP_KEYDUMP_DIR=<cache>\pipelines LARP_KEYDUMP_OUT=<file>
#   cargo test -p larp-gpu --release --lib keydump -- --ignored (README: Pipeline chunks).
param(
    [string[]]$Caches = @(),
    [string]$KeyDump = '',
    [string[]]$Seed = @(),
    [string]$Out = '',
    [string]$CharacterPattern = 'Ped|Skin|skinned|HairStrand|Smh',
    [switch]$KeepUnknown
)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
if (-not $Out) {
    if (-not $env:LARP_ATLAS_DIR) { throw 'say -Out, or set LARP_ATLAS_DIR (the list goes beside the Atlas tables)' }
    $Out = Join-Path $env:LARP_ATLAS_DIR 'cutscene-pipelines.txt'
}
if ($Seed.Count -eq 0) {
    $Seed = @(Get-ChildItem (Join-Path $root 'crates\larp-game\src\early_pipelines') -Filter *.txt -ErrorAction SilentlyContinue |
        ForEach-Object FullName)
}

function New-Set { New-Object 'System.Collections.Generic.HashSet[string]' }
$isKey = '^[0-9a-fA-F]{32}$'

# The keys of a list file: the first word of each line that is a key ('#' comments passed over).
function Read-Keys([string]$path) {
    $set = New-Set
    if (-not (Test-Path $path)) { return , $set }
    foreach ($line in [System.IO.File]::ReadLines($path)) {
        $word = ($line -split '#', 2)[0].Trim() -split '\s+', 2 | Select-Object -First 1
        if ($word -match $isKey) { [void]$set.Add($word.ToLowerInvariant()) }
    }
    return , $set
}

# The keys of a run's chunk-asks.tsv (the key is the last column).
function Read-Asks([string]$path) {
    $set = New-Set
    if (-not (Test-Path $path)) { return , $set }
    foreach ($line in [System.IO.File]::ReadLines($path)) {
        $cols = $line -split "`t"
        $key = $cols[$cols.Count - 1]
        if ($key -match $isKey) { [void]$set.Add($key.ToLowerInvariant()) }
    }
    return , $set
}

$why = @{}   # key -> why (the first reason found wins: seed, cinematic, character)
$seedKeys = New-Set
foreach ($f in $Seed) { foreach ($k in (Read-Keys $f)) { [void]$seedKeys.Add($k) } }
$cinematicKeys = New-Set
$playKeys = New-Set
foreach ($c in $Caches) {
    foreach ($k in (Read-Keys (Join-Path $c 'cinematic-pipelines.txt'))) { [void]$cinematicKeys.Add($k) }
    foreach ($k in (Read-Keys (Join-Path $c 'used-pipelines.txt'))) { [void]$playKeys.Add($k) }
    foreach ($k in (Read-Asks (Join-Path $c 'chunk-asks.tsv'))) { [void]$playKeys.Add($k) }
}

# The key dump: which keys the title has (quad mask variants apart) and the names of the candidates.
$known = $null
$names = @{}
if ($KeyDump) {
    $known = New-Set
    $reader = New-Object System.IO.StreamReader($KeyDump)
    try {
        [void]$reader.ReadLine()   # header: key quad base names state hashes
        while ($null -ne ($line = $reader.ReadLine())) {
            $cols = $line.Split("`t", 5)
            if ($cols.Count -lt 4 -or $cols[1] -ne '0') { continue }
            $key = $cols[0]
            [void]$known.Add($key)
            if ($playKeys.Contains($key)) { $names[$key] = $cols[3] }
        }
    } finally { $reader.Dispose() }
} elseif ($playKeys.Count -gt 0) {
    Write-Warning 'no -KeyDump: the used and asked keys cannot be named, so no character keys are taken'
}

$unknown = 0
function Add-Key([string]$key, [string]$reason) {
    if ($why.ContainsKey($key)) { return }
    if ($null -ne $known -and -not $known.Contains($key) -and -not $KeepUnknown) { $script:unknown++; return }
    $why[$key] = $reason
}
foreach ($k in $seedKeys) { Add-Key $k 'seed' }
foreach ($k in $cinematicKeys) { Add-Key $k 'cinematic' }
foreach ($k in $playKeys) {
    if ($names.ContainsKey($k) -and $names[$k] -match $CharacterPattern) { Add-Key $k 'character' }
}

$counts = $why.Values | Group-Object | ForEach-Object { '{0} {1}' -f $_.Count, $_.Name }
$lines = New-Object System.Collections.Generic.List[string]
$lines.Add('# larp-dilih cutscene pipeline list (LARP_CUTSCENE_PIPELINES; scripts/cutscene-pipelines.ps1).')
$lines.Add('# Title pipeline keys (pipeline/make.rs key_of) made at their creation and kept; "key why" a line.')
$lines.Add('# Made from play of the game: never in the repository; built into larp.exe from LARP_ATLAS_DIR.')
$lines.Add("# Made $((Get-Date).ToUniversalTime().ToString('yyyy-MM-dd HH:mm')) UTC: $($why.Count) keys ($($counts -join ', ')).")
foreach ($e in ($why.GetEnumerator() | Sort-Object @{ Expression = 'Value' }, @{ Expression = 'Key' })) {
    $lines.Add("$($e.Key) $($e.Value)")
}
$dir = Split-Path $Out -Parent
if ($dir -and -not (Test-Path $dir)) { New-Item -ItemType Directory -Force $dir | Out-Null }
[System.IO.File]::WriteAllLines($Out, $lines, (New-Object System.Text.UTF8Encoding($false)))
"cutscene-pipelines: $($why.Count) keys ($($counts -join ', ')) -> $Out"
'cutscene-pipelines: from {0} seed, {1} cinematic, {2} used or asked keys; {3} not in the key dump left out' -f `
    $seedKeys.Count, $cinematicKeys.Count, $playKeys.Count, $unknown
