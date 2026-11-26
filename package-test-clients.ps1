param(
    [string]$CleanRelease = (Join-Path $PSScriptRoot '..\Project-Plus-Dolphin - Copy\Binary\Clean release'),
    [string]$PublicServerUrl = 'wss://15.204.91.26'
)

$ErrorActionPreference = 'Stop'

try {
    $serverUri = [Uri]$PublicServerUrl
} catch {
    throw "PublicServerUrl is invalid: $PublicServerUrl"
}
if ($serverUri.Scheme -notin @('ws', 'wss') -or $serverUri.Host -in @('localhost', '127.0.0.1', '::1')) {
    throw "Packaged clients must use the public Brawlback server, not localhost: $PublicServerUrl"
}

$client = Join-Path $PSScriptRoot 'src-tauri\target\release\brawlback-client.exe'
$gameConfigs = Join-Path $PSScriptRoot 'game-configs'
if (-not (Test-Path -LiteralPath $client -PathType Leaf)) {
    throw "Release client does not exist: $client"
}
if (-not (Test-Path -LiteralPath $gameConfigs -PathType Container)) {
    throw "Game-config source directory does not exist: $gameConfigs"
}
if (-not (Test-Path -LiteralPath (Join-Path $CleanRelease 'Dolphin.exe') -PathType Leaf)) {
    throw "Clean Dolphin release does not exist: $CleanRelease"
}

$packages = @(
    @{ Directory = $PSScriptRoot; Executable = 'brawlback-client.exe' }
    @{ Directory = (Join-Path $PSScriptRoot 'test-clients\Brawlback Client'); Executable = 'Brawlback Client.exe'; CleanDolphin = $true }
    @{ Directory = (Join-Path $PSScriptRoot 'test-clients\Current Client'); Executable = 'brawlback-client.exe' }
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
    $clientStatePath = Join-Path $destination 'brawlback-client.json'
    if (Test-Path -LiteralPath $clientStatePath -PathType Leaf) {
        $clientState = Get-Content -LiteralPath $clientStatePath -Raw | ConvertFrom-Json
        if ($null -ne $clientState.settings) {
            $clientState.settings.serverUrl = $PublicServerUrl
            $clientState.settings.latencyMode = 'safe'
            $clientState.settings.settingsDefaultsVersion = 3
            [System.IO.File]::WriteAllText(
                $clientStatePath,
                ($clientState | ConvertTo-Json -Depth 10) + [Environment]::NewLine,
                [System.Text.UTF8Encoding]::new($false)
            )
        }
    }
    $packagedGameConfigs = Join-Path $destination 'GameConfigs'
    New-Item -ItemType Directory -Path $packagedGameConfigs -Force | Out-Null
    # The brawl folder below is replaced from the repository, which holds the local SD image.
    foreach ($retiredConfig in @('vbrawl', 'vbrawl-netplay-launcher', 'vbrawl-offline-launcher')) {
        $retiredPath = Join-Path $packagedGameConfigs $retiredConfig
        if (Test-Path -LiteralPath $retiredPath) {
            Remove-Item -LiteralPath $retiredPath -Recurse -Force
        }
    }
    Get-ChildItem -LiteralPath $gameConfigs -Force | ForEach-Object {
        $destinationEntry = Join-Path $packagedGameConfigs $_.Name
        if (Test-Path -LiteralPath $destinationEntry) {
            Remove-Item -LiteralPath $destinationEntry -Recurse -Force
        }
        Copy-Item -LiteralPath $_.FullName -Destination $destinationEntry -Recurse -Force
    }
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
    if (-not (Test-Path -LiteralPath (Join-Path $destination 'GameConfigs\README.md') -PathType Leaf)) {
        throw "Packaged game configs are missing: $destination"
    }
    $clientStatePath = Join-Path $destination 'brawlback-client.json'
    if (Test-Path -LiteralPath $clientStatePath -PathType Leaf) {
        $configuredServer = (Get-Content -LiteralPath $clientStatePath -Raw | ConvertFrom-Json).settings.serverUrl
        if ($configuredServer -ne $PublicServerUrl) {
            throw "Packaged client server mismatch in ${clientStatePath}: $configuredServer"
        }
    }
}

$configureTestCopies = Join-Path (Split-Path -Parent $PSScriptRoot) 'Configure-P1-P2-Dolphin.ps1'
if (-not (Test-Path -LiteralPath $configureTestCopies -PathType Leaf)) {
    throw "P1/P2 configuration script is missing: $configureTestCopies"
}
& $configureTestCopies `
    -P1DolphinDirectories @((Join-Path $PSScriptRoot 'test-clients\p1\Dolphin')) `
    -P2DolphinDirectories @((Join-Path $PSScriptRoot 'test-clients\p2\Dolphin'))

Write-Host "Packaged Brawlback client and clean Dolphin release into $($packages.Count) directories."
