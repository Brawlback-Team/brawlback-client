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

$destinations = @(
    $PSScriptRoot
    (Join-Path $PSScriptRoot 'test-clients\p1')
    (Join-Path $PSScriptRoot 'test-clients\p2')
    (Join-Path $PSScriptRoot 'test-clients\p3')
    (Join-Path $PSScriptRoot 'test-clients\p4')
)

$releaseEntries = Get-ChildItem -LiteralPath $CleanRelease -Force
foreach ($destination in $destinations) {
    New-Item -ItemType Directory -Path $destination -Force | Out-Null
    Copy-Item -LiteralPath $client -Destination (Join-Path $destination 'brawlback-client.exe') -Force
    $dolphinDirectory = Join-Path $destination 'Dolphin'
    New-Item -ItemType Directory -Path $dolphinDirectory -Force | Out-Null
    foreach ($entry in $releaseEntries) {
        Copy-Item -LiteralPath $entry.FullName -Destination $dolphinDirectory -Recurse -Force
    }
}

$expectedClientHash = (Get-FileHash -LiteralPath $client -Algorithm SHA256).Hash
foreach ($destination in $destinations) {
    $packagedClient = Join-Path $destination 'brawlback-client.exe'
    $packagedDolphin = Join-Path $destination 'Dolphin\Dolphin.exe'
    if ((Get-FileHash -LiteralPath $packagedClient -Algorithm SHA256).Hash -ne $expectedClientHash) {
        throw "Client hash mismatch: $packagedClient"
    }
    if (-not (Test-Path -LiteralPath $packagedDolphin -PathType Leaf)) {
        throw "Packaged Dolphin is missing: $packagedDolphin"
    }
}

Write-Host "Packaged Brawlback client and clean Dolphin release into $($destinations.Count) directories."
