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
    @{ Directory = (Join-Path $PSScriptRoot 'test-clients\Brawlback Client'); Executable = 'Brawlback Client.exe'; CleanDolphin = $true }
    @{ Directory = (Join-Path $PSScriptRoot 'test-clients\p1'); Executable = 'brawlback-client.exe' }
    @{ Directory = (Join-Path $PSScriptRoot 'test-clients\p2'); Executable = 'brawlback-client.exe' }
    @{ Directory = (Join-Path $PSScriptRoot 'test-clients\p3'); Executable = 'brawlback-client.exe' }
    @{ Directory = (Join-Path $PSScriptRoot 'test-clients\p4'); Executable = 'brawlback-client.exe' }
)

function Copy-CleanRelease {
    param(
        [string]$Source,
        [string]$Destination,
        [string]$RelativePath = ''
    )

    foreach ($entry in Get-ChildItem -LiteralPath $Source -Force) {
        $relativeEntry = if ($RelativePath) { Join-Path $RelativePath $entry.Name } else { $entry.Name }
        if ($relativeEntry -eq 'user\Logs' -or $relativeEntry.StartsWith('user\Logs\')) {
            continue
        }
        $destinationEntry = Join-Path $Destination $entry.Name
        if ($entry.PSIsContainer) {
            New-Item -ItemType Directory -Path $destinationEntry -Force | Out-Null
            Copy-CleanRelease -Source $entry.FullName -Destination $destinationEntry -RelativePath $relativeEntry
        } else {
            Copy-Item -LiteralPath $entry.FullName -Destination $destinationEntry -Force
        }
    }
}

foreach ($package in $packages) {
    $destination = $package.Directory
    New-Item -ItemType Directory -Path $destination -Force | Out-Null
    Copy-Item -LiteralPath $client -Destination (Join-Path $destination $package.Executable) -Force
    $dolphinDirectory = Join-Path $destination 'Dolphin'
    if ($package.CleanDolphin -and (Test-Path -LiteralPath $dolphinDirectory)) {
        Remove-Item -LiteralPath $dolphinDirectory -Recurse -Force
    }
    New-Item -ItemType Directory -Path $dolphinDirectory -Force | Out-Null
    Copy-CleanRelease -Source $CleanRelease -Destination $dolphinDirectory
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
