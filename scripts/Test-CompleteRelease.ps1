[CmdletBinding()]
param(
    [string]$ClientExecutable,
    [string]$DolphinDirectory,
    [string]$OutputDirectory
)

$ErrorActionPreference = 'Stop'
$clientRoot = Split-Path $PSScriptRoot -Parent
$workspace = Split-Path $clientRoot -Parent
if ([string]::IsNullOrWhiteSpace($ClientExecutable)) {
    $ClientExecutable = Join-Path $clientRoot 'src-tauri\target\release\brawlback-client.exe'
}
if ([string]::IsNullOrWhiteSpace($DolphinDirectory)) {
    $DolphinDirectory = Join-Path $workspace 'Project-Plus-Dolphin - Copy\Binary\Clean release'
}
if ([string]::IsNullOrWhiteSpace($OutputDirectory)) {
    $OutputDirectory = Join-Path $clientRoot 'release-test'
}

foreach ($required in @($ClientExecutable, (Join-Path $DolphinDirectory 'Dolphin.exe'))) {
    if (-not (Test-Path -LiteralPath $required -PathType Leaf)) {
        throw "Missing release input: $required"
    }
}
$launcher = Join-Path $DolphinDirectory 'User\Launcher\Project+ Netplay Launcher.dol'
if (-not (Test-Path -LiteralPath $launcher -PathType Leaf)) {
    throw "Missing packaged launcher: $launcher"
}

$temporary = Join-Path ([System.IO.Path]::GetTempPath()) ('brawlback-release-test-' + [guid]::NewGuid().ToString('N'))
$artifacts = Join-Path $temporary 'artifacts'
$metadata = Join-Path $temporary 'dolphin-release.json'
New-Item -ItemType Directory -Path $artifacts -Force | Out-Null
try {
    $lock = Get-Content -LiteralPath (Join-Path $clientRoot 'release\dolphin-release.json') -Raw | ConvertFrom-Json
    $component = [ordered]@{
        repository = $lock.repository
        tag = $lock.tag
        commit = $lock.commit
        asset = 'local-clean-release'
        sha256 = (Get-FileHash -LiteralPath (Join-Path $DolphinDirectory 'Dolphin.exe') -Algorithm SHA256).Hash.ToLowerInvariant()
        size = (Get-Item -LiteralPath (Join-Path $DolphinDirectory 'Dolphin.exe')).Length
    }
    [System.IO.File]::WriteAllText($metadata, ($component | ConvertTo-Json) + [Environment]::NewLine)

    $bundle = Join-Path $clientRoot 'src-tauri\target\release\bundle'
    & node (Join-Path $clientRoot 'scripts\updater-release.cjs') collect $bundle $artifacts windows
    if ($LASTEXITCODE -ne 0) { throw 'Could not collect the Windows installer' }
    & node (Join-Path $clientRoot 'scripts\updater-release.cjs') assemble `
        $ClientExecutable $DolphinDirectory (Join-Path $clientRoot 'game-configs') `
        $artifacts windows $metadata
    if ($LASTEXITCODE -ne 0) { throw 'Could not assemble the complete package' }

    $archive = Get-ChildItem -LiteralPath $artifacts -Filter '*-windows-x86_64-complete.zip' -File
    if (@($archive).Count -ne 1) { throw 'The release test did not produce exactly one complete package' }
    $listing = & cmake -E tar tf $archive.FullName
    if ($LASTEXITCODE -ne 0) { throw 'Could not inspect the complete package' }
    foreach ($requiredEntry in @(
        'Brawlback Client/Brawlback Client.exe',
        'Brawlback Client/Dolphin/Dolphin.exe',
        'Brawlback Client/GameConfigs/vbrawl/game.json',
        'Brawlback Client/.brawlback-release.json'
    )) {
        if (-not ($listing.Replace('\', '/') -contains $requiredEntry)) {
            throw "Complete package is missing $requiredEntry"
        }
    }
    if ($listing.Replace('\', '/') -contains 'Brawlback Client/GameConfigs/vbrawl/vBrawl_V4.raw') {
        throw 'Complete package must not contain the vBrawl SD image'
    }
    New-Item -ItemType Directory -Path $OutputDirectory -Force | Out-Null
    $destination = Join-Path $OutputDirectory $archive.Name
    Copy-Item -LiteralPath $archive.FullName -Destination $destination -Force
    Write-Host "Complete release package verified: $destination"
    Write-Host "SHA-256: $((Get-FileHash -LiteralPath $destination -Algorithm SHA256).Hash)"
} finally {
    Remove-Item -LiteralPath $temporary -Recurse -Force -ErrorAction SilentlyContinue
}
