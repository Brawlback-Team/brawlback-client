param(
    [string]$CleanRelease = (Join-Path $PSScriptRoot '..\Project-Plus-Dolphin - Copy\Binary\Clean release')
)

$ErrorActionPreference = 'Stop'

$client = Join-Path $PSScriptRoot 'src-tauri\target\release\brawlback-client.exe'
if (-not (Test-Path -LiteralPath $client -PathType Leaf)) {
    throw "Release client does not exist: $client"
}
if (-not (Test-Path -LiteralPath (Join-Path $CleanRelease 'Dolphin.exe') -PathType Leaf)) {
    throw "Clean Dolphin release does not exist: $CleanRelease"
}

$packages = @(
    @{ Directory = $PSScriptRoot; Executable = 'brawlback-client.exe' }
    @{ Directory = (Join-Path $PSScriptRoot 'test-clients\Brawlback Client'); Executable = 'Brawlback Client.exe' }
    @{ Directory = (Join-Path $PSScriptRoot 'test-clients\p1'); Executable = 'brawlback-client.exe' }
    @{ Directory = (Join-Path $PSScriptRoot 'test-clients\p2'); Executable = 'brawlback-client.exe' }
    @{ Directory = (Join-Path $PSScriptRoot 'test-clients\p3'); Executable = 'brawlback-client.exe' }
    @{ Directory = (Join-Path $PSScriptRoot 'test-clients\p4'); Executable = 'brawlback-client.exe' }
)

$releaseEntries = Get-ChildItem -LiteralPath $CleanRelease -Force
foreach ($package in $packages) {
    $destination = $package.Directory
    New-Item -ItemType Directory -Path $destination -Force | Out-Null
    Copy-Item -LiteralPath $client -Destination (Join-Path $destination $package.Executable) -Force
    $dolphinDirectory = Join-Path $destination 'Dolphin'
    New-Item -ItemType Directory -Path $dolphinDirectory -Force | Out-Null
    foreach ($entry in $releaseEntries) {
        Copy-Item -LiteralPath $entry.FullName -Destination $dolphinDirectory -Recurse -Force
    }
}

$expectedClientHash = (Get-FileHash -LiteralPath $client -Algorithm SHA256).Hash
$expectedDolphinHash = (Get-FileHash -LiteralPath (Join-Path $CleanRelease 'Dolphin.exe') -Algorithm SHA256).Hash
foreach ($package in $packages) {
    $destination = $package.Directory
    $packagedClient = Join-Path $destination $package.Executable
    $packagedDolphin = Join-Path $destination 'Dolphin\Dolphin.exe'
    if ((Get-FileHash -LiteralPath $packagedClient -Algorithm SHA256).Hash -ne $expectedClientHash) {
        throw "Client hash mismatch: $packagedClient"
    }
    if (-not (Test-Path -LiteralPath $packagedDolphin -PathType Leaf)) {
        throw "Packaged Dolphin is missing: $packagedDolphin"
    }
    if ((Get-FileHash -LiteralPath $packagedDolphin -Algorithm SHA256).Hash -ne $expectedDolphinHash) {
        throw "Dolphin hash mismatch: $packagedDolphin"
    }
}

Write-Host "Packaged Brawlback client and clean Dolphin release into $($packages.Count) directories."
