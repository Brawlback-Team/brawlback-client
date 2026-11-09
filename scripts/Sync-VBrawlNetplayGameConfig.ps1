[CmdletBinding()]
param(
    [string]$SourceUrl = 'https://github.com/djpvstv/vBrawl/releases/latest/download/gameconfig.7z',
    [string]$ArchivePath,
    [string]$TargetDirectory,
    [string]$SevenZipPath
)

$ErrorActionPreference = 'Stop'

if ([string]::IsNullOrWhiteSpace($TargetDirectory)) {
    $TargetDirectory = Join-Path (Split-Path $PSScriptRoot -Parent) 'game-configs\vbrawl'
}

function Resolve-SevenZip {
    if (-not [string]::IsNullOrWhiteSpace($SevenZipPath)) {
        return (Resolve-Path -LiteralPath $SevenZipPath -ErrorAction Stop).Path
    }
    $command = Get-Command 7z.exe -ErrorAction SilentlyContinue
    if ($null -ne $command) { return $command.Source }
    $candidates = @(
        'C:\Program Files\7-Zip\7z.exe',
        'C:\Program Files\PeaZip\res\bin\7z\7z.exe',
        'C:\Program Files (x86)\PeaZip\res\bin\7z\7z.exe'
    )
    foreach ($candidate in $candidates) {
        if (Test-Path -LiteralPath $candidate -PathType Leaf) { return $candidate }
    }
    throw '7-Zip was not found. Install 7-Zip or PeaZip, or pass -SevenZipPath.'
}

function Get-TreeDigest {
    param([Parameter(Mandatory = $true)][string]$Root)

    $resolvedRoot = (Resolve-Path -LiteralPath $Root -ErrorAction Stop).Path.TrimEnd('\')
    $lines = Get-ChildItem -LiteralPath $resolvedRoot -File -Recurse -Force |
        Sort-Object FullName |
        ForEach-Object {
            $relative = $_.FullName.Substring($resolvedRoot.Length).TrimStart('\').Replace('\', '/')
            $hash = (Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
            "$relative|$($_.Length)|$hash"
        }
    $bytes = [System.Text.Encoding]::UTF8.GetBytes(($lines -join "`n"))
    $sha = [System.Security.Cryptography.SHA256]::Create()
    try {
        return ([BitConverter]::ToString($sha.ComputeHash($bytes))).Replace('-', '').ToLowerInvariant()
    }
    finally {
        $sha.Dispose()
    }
}

function Copy-UpstreamPayload {
    param(
        [Parameter(Mandatory = $true)][string]$Source,
        [Parameter(Mandatory = $true)][string]$Destination
    )

    foreach ($entry in Get-ChildItem -LiteralPath $Source -Force) {
        # The published manifest intentionally describes the offline launcher. Brawlback owns the
        # netplay manifest, but consumes every other release asset, including the SD image whenever
        # upstream includes it.
        if ($entry.Name -eq 'game.json') { continue }

        if ($entry.Name -eq 'nand' -and $entry.PSIsContainer) {
            $destinationNand = Join-Path $Destination 'nand'
            New-Item -ItemType Directory -Path $destinationNand -Force | Out-Null
            foreach ($nandEntry in Get-ChildItem -LiteralPath $entry.FullName -Force) {
                $destinationEntry = Join-Path $destinationNand $nandEntry.Name
                if (Test-Path -LiteralPath $destinationEntry) {
                    Remove-Item -LiteralPath $destinationEntry -Recurse -Force
                }
                Copy-Item -LiteralPath $nandEntry.FullName -Destination $destinationEntry -Recurse -Force
            }
            continue
        }

        $destinationEntry = Join-Path $Destination $entry.Name
        if (Test-Path -LiteralPath $destinationEntry) {
            Remove-Item -LiteralPath $destinationEntry -Recurse -Force
        }
        Copy-Item -LiteralPath $entry.FullName -Destination $destinationEntry -Recurse -Force
    }
}

$target = (Resolve-Path -LiteralPath $TargetDirectory -ErrorAction Stop).Path
$targetManifestPath = Join-Path $target 'game.json'
$targetManifest = Get-Content -LiteralPath $targetManifestPath -Raw | ConvertFrom-Json
if ($targetManifest.schema_version -ne 2 -or
    $targetManifest.key -ne 'brawl' -or
    $targetManifest.game_id -ne 'ID-vBrawl Netplay Launcher') {
    throw "Refusing to replace an unexpected GameConfig: $targetManifestPath"
}

$sevenZip = Resolve-SevenZip
$temporaryRoot = Join-Path ([System.IO.Path]::GetTempPath()) ('brawlback-vbrawl-sync-' + [guid]::NewGuid().ToString('N'))
$extractRoot = Join-Path $temporaryRoot 'extracted'
$candidate = Join-Path $temporaryRoot 'candidate'
$downloadedArchive = Join-Path $temporaryRoot 'gameconfig.7z'
New-Item -ItemType Directory -Path $extractRoot -Force | Out-Null
New-Item -ItemType Directory -Path $candidate -Force | Out-Null

try {
    $workingArchive = $ArchivePath
    if ([string]::IsNullOrWhiteSpace($workingArchive)) {
        Write-Host "Downloading current vBrawl GameConfig: $SourceUrl"
        Invoke-WebRequest -UseBasicParsing -Uri $SourceUrl -OutFile $downloadedArchive
        $workingArchive = $downloadedArchive
    }
    $workingArchive = (Resolve-Path -LiteralPath $workingArchive -ErrorAction Stop).Path
    $archiveHash = (Get-FileHash -LiteralPath $workingArchive -Algorithm SHA256).Hash.ToLowerInvariant()

    & $sevenZip x $workingArchive ("-o$extractRoot") -y -bb0 | Out-Null
    if ($LASTEXITCODE -ne 0) { throw "Could not extract vBrawl GameConfig (7-Zip exit code $LASTEXITCODE)." }

    $publishedManifests = @(Get-ChildItem -LiteralPath $extractRoot -Filter 'game.json' -File -Recurse)
    if ($publishedManifests.Count -ne 1) {
        throw "The vBrawl archive must contain exactly one game.json; found $($publishedManifests.Count)."
    }
    $sourceRoot = $publishedManifests[0].Directory.FullName
    $sourceManifest = Get-Content -LiteralPath $publishedManifests[0].FullName -Raw | ConvertFrom-Json
    if ($sourceManifest.schema_version -ne 1 -or
        $sourceManifest.game_id -ne 'ID-vBrawl Offline Launcher' -or
        $sourceManifest.sd_card -ne 'vBrawl_V4.raw' -or
        $sourceManifest.gecko_codes -ne 'codes.ini' -or
        $sourceManifest.save.type -ne 'wii_nand' -or
        $sourceManifest.save.path -ne 'nand') {
        throw 'The downloaded archive is not the expected vBrawl GameConfig release.'
    }
    foreach ($requiredPath in @('codes.ini', 'nand')) {
        if (-not (Test-Path -LiteralPath (Join-Path $sourceRoot $requiredPath))) {
            throw "The downloaded vBrawl GameConfig is missing $requiredPath."
        }
    }

    $publishedSdCard = Join-Path $sourceRoot ([string]$sourceManifest.sd_card)
    if (Test-Path -LiteralPath $publishedSdCard -PathType Leaf) {
        Write-Host "The vBrawl release includes $($sourceManifest.sd_card); synchronizing the SD image."
    }
    else {
        Write-Host "The vBrawl release does not include $($sourceManifest.sd_card); retaining the packaged SD image."
    }

    Get-ChildItem -LiteralPath $target -Force |
        Copy-Item -Destination $candidate -Recurse -Force
    Copy-UpstreamPayload -Source $sourceRoot -Destination $candidate

    $candidateSdCard = Join-Path $candidate ([string]$sourceManifest.sd_card)
    if (-not (Test-Path -LiteralPath $candidateSdCard -PathType Leaf)) {
        throw "The vBrawl release is missing $($sourceManifest.sd_card), and no existing SD image is available."
    }

    $currentDigest = Get-TreeDigest -Root $target
    $candidateDigest = Get-TreeDigest -Root $candidate
    if ($currentDigest -eq $candidateDigest) {
        Write-Host "vBrawl Netplay GameConfig is current (archive $archiveHash)."
        return
    }

    $targetParent = Split-Path $target -Parent
    $backup = Join-Path $targetParent ('.vbrawl-netplay-backup-' + [guid]::NewGuid().ToString('N'))
    Move-Item -LiteralPath $target -Destination $backup
    try {
        Move-Item -LiteralPath $candidate -Destination $target
    }
    catch {
        if (Test-Path -LiteralPath $target) {
            Remove-Item -LiteralPath $target -Recurse -Force
        }
        Move-Item -LiteralPath $backup -Destination $target
        throw
    }
    Remove-Item -LiteralPath $backup -Recurse -Force
    Write-Host "Updated vBrawl Netplay GameConfig from archive $archiveHash."
}
finally {
    if (Test-Path -LiteralPath $temporaryRoot) {
        Remove-Item -LiteralPath $temporaryRoot -Recurse -Force
    }
}
