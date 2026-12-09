[CmdletBinding()]
param(
    # The vBrawl release as GitHub's API returns it (gh api repos/djpvstv/vBrawl/releases/latest).
    [Parameter(Mandatory = $true)][string]$ReleaseJsonPath,
    [string]$SdCardName = 'vBrawl_V4.raw',
    [string]$ManifestPath
)

# Compares the SD card the client expects players to bring (src-tauri/resources/brawl-sd.json,
# updated by hand when vBrawl ships a new SD card) with the size and SHA-256 digest GitHub
# publishes for the release's SD image. A difference is only a warning: the build goes on with the
# checked-in values. Returns $true when they match.

$ErrorActionPreference = 'Stop'

if ([string]::IsNullOrWhiteSpace($ManifestPath)) {
    $ManifestPath = Join-Path (Split-Path $PSScriptRoot -Parent) 'src-tauri/resources/brawl-sd.json'
}

function Write-SdWarning([string]$Message) {
    if ($env:GITHUB_ACTIONS -eq 'true') { Write-Host "::warning title=Brawl SD card::$Message" }
    else { Write-Warning $Message }
}

$expected = Get-Content -LiteralPath $ManifestPath -Raw | ConvertFrom-Json
$release = Get-Content -LiteralPath $ReleaseJsonPath -Raw | ConvertFrom-Json
$asset = @($release.assets | Where-Object { $_.name -eq $SdCardName })
if ($asset.Count -ne 1 -or [string]$asset[0].digest -notmatch '^sha256:([0-9a-f]{64})$') {
    Write-SdWarning "The vBrawl release $($release.tag_name) publishes no $SdCardName with a SHA-256 digest, so brawl-sd.json ($($expected.name)) could not be checked."
    return $false
}
$sha256 = $Matches[1]
$size = [long]$asset[0].size

if ($size -eq [long]$expected.size_bytes -and $sha256 -eq ([string]$expected.sha256).ToLowerInvariant()) {
    Write-Host "brawl-sd.json matches $SdCardName in the vBrawl release $($release.tag_name)."
    return $true
}
Write-SdWarning "brawl-sd.json expects $($expected.name), but the vBrawl release $($release.tag_name) publishes a different $SdCardName (size $size, sha256 $sha256). Update brawl-sd.json if players should use the new SD card."
return $false
