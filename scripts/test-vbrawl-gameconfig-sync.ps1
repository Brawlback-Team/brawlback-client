$ErrorActionPreference = 'Stop'
$temporaryRoot = Join-Path ([System.IO.Path]::GetTempPath()) ('brawlback-vbrawl-sync-test-' + [guid]::NewGuid().ToString('N'))
$source = Join-Path $temporaryRoot 'source'
$target = Join-Path $temporaryRoot 'target'
$archive = Join-Path $temporaryRoot 'gameconfig.7z'
$sourceWithoutSd = Join-Path $temporaryRoot 'source-without-sd'
$targetWithoutSd = Join-Path $temporaryRoot 'target-without-sd'
$emptyTargetWithoutSd = Join-Path $temporaryRoot 'empty-target-without-sd'
$archiveWithoutSd = Join-Path $temporaryRoot 'gameconfig-without-sd.7z'
. (Join-Path $PSScriptRoot 'Resolve-SevenZip.ps1')
$sevenZip = Resolve-SevenZip
$syncScript = Join-Path $PSScriptRoot 'Sync-VBrawlNetplayGameConfig.ps1'

function Write-TestFile([string]$Path, [string]$Value) {
    New-Item -ItemType Directory -Path (Split-Path $Path -Parent) -Force | Out-Null
    [System.IO.File]::WriteAllText($Path, $Value, [System.Text.UTF8Encoding]::new($false))
}

function Assert-Value([string]$Path, [string]$Expected) {
    $actual = Get-Content -LiteralPath $Path -Raw
    if ($actual -ne $Expected) { throw "$Path contained '$actual'; expected '$Expected'." }
}

try {
    New-Item -ItemType Directory -Path $source, $target -Force | Out-Null
    Write-TestFile (Join-Path $source 'game.json') '{"schema_version":1,"game_id":"ID-vBrawl Offline Launcher","sd_card":"vBrawl_V4.raw","gecko_codes":"codes.ini","save":{"type":"wii_nand","path":"nand"}}'
    Write-TestFile (Join-Path $source 'codes.ini') 'new codes'
    Write-TestFile (Join-Path $source 'vBrawl_V4.raw') 'new sd'
    Write-TestFile (Join-Path $source 'nand\title\save.bin') 'new save'

    Write-TestFile (Join-Path $target 'game.json') '{"schema_version":2,"key":"brawl","game_id":"ID-vBrawl Netplay Launcher"}'
    Write-TestFile (Join-Path $target 'codes.ini') 'old codes'
    Write-TestFile (Join-Path $target 'vBrawl_V4.raw') 'keep sd'
    Write-TestFile (Join-Path $target 'nand\title\obsolete.bin') 'remove me'
    Write-TestFile (Join-Path $target 'nand\shared2\sys\SYSCONF') 'keep scaffold'

    & $sevenZip a $archive (Join-Path $source '*') -y -bb0 | Out-Null
    if ($LASTEXITCODE -ne 0) { throw 'Could not create the GameConfig test archive.' }

    & $syncScript -ArchivePath $archive -TargetDirectory $target -SevenZipPath $sevenZip
    Assert-Value (Join-Path $target 'game.json') '{"schema_version":2,"key":"brawl","game_id":"ID-vBrawl Netplay Launcher"}'
    Assert-Value (Join-Path $target 'codes.ini') 'new codes'
    Assert-Value (Join-Path $target 'vBrawl_V4.raw') 'new sd'
    Assert-Value (Join-Path $target 'nand\title\save.bin') 'new save'
    Assert-Value (Join-Path $target 'nand\shared2\sys\SYSCONF') 'keep scaffold'
    if (Test-Path -LiteralPath (Join-Path $target 'nand\title\obsolete.bin')) {
        throw 'The obsolete upstream-managed save file was not removed.'
    }

    $before = (Get-FileHash -LiteralPath (Join-Path $target 'codes.ini') -Algorithm SHA256).Hash
    & $syncScript -ArchivePath $archive -TargetDirectory $target -SevenZipPath $sevenZip
    $after = (Get-FileHash -LiteralPath (Join-Path $target 'codes.ini') -Algorithm SHA256).Hash
    if ($before -ne $after) { throw 'An already-current GameConfig changed during the second sync.' }

    New-Item -ItemType Directory -Path $sourceWithoutSd, $targetWithoutSd -Force | Out-Null
    Write-TestFile (Join-Path $sourceWithoutSd 'game.json') '{"schema_version":1,"game_id":"ID-vBrawl Offline Launcher","sd_card":"vBrawl_V4.raw","gecko_codes":"codes.ini","save":{"type":"wii_nand","path":"nand"}}'
    Write-TestFile (Join-Path $sourceWithoutSd 'codes.ini') 'new codes'
    Write-TestFile (Join-Path $sourceWithoutSd 'nand\title\save.bin') 'new save'
    Write-TestFile (Join-Path $targetWithoutSd 'game.json') '{"schema_version":2,"key":"brawl","game_id":"ID-vBrawl Netplay Launcher"}'
    Write-TestFile (Join-Path $targetWithoutSd 'vBrawl_V4.raw') 'existing sd'

    & $sevenZip a $archiveWithoutSd (Join-Path $sourceWithoutSd '*') -y -bb0 | Out-Null
    if ($LASTEXITCODE -ne 0) { throw 'Could not create the GameConfig test archive without an SD image.' }

    & $syncScript -ArchivePath $archiveWithoutSd -TargetDirectory $targetWithoutSd -SevenZipPath $sevenZip
    Assert-Value (Join-Path $targetWithoutSd 'vBrawl_V4.raw') 'existing sd'

    New-Item -ItemType Directory -Path $emptyTargetWithoutSd -Force | Out-Null
    Write-TestFile (Join-Path $emptyTargetWithoutSd 'game.json') '{"schema_version":2,"key":"brawl","game_id":"ID-vBrawl Netplay Launcher"}'
    $missingSdRejected = $false
    try {
        & $syncScript -ArchivePath $archiveWithoutSd -TargetDirectory $emptyTargetWithoutSd -SevenZipPath $sevenZip
    }
    catch {
        $missingSdRejected = $_.Exception.Message -like '*no existing SD image is available*'
    }
    if (-not $missingSdRejected) {
        throw 'A release archive without an SD image was accepted without an existing local image.'
    }

    Write-Host 'vBrawl Netplay GameConfig synchronization test passed.'
}
finally {
    if (Test-Path -LiteralPath $temporaryRoot) {
        Remove-Item -LiteralPath $temporaryRoot -Recurse -Force
    }
}
