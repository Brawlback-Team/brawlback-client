param(
    [string]$SdPath = (Join-Path $PSScriptRoot "test-clients\sd1.raw")
)

$ErrorActionPreference = "Stop"
$resolvedSd = (Resolve-Path -LiteralPath $SdPath).Path
$file = Get-Item -LiteralPath $resolvedSd
$hash = (Get-FileHash -LiteralPath $resolvedSd -Algorithm SHA256).Hash.ToLowerInvariant()
$manifestPath = Join-Path $PSScriptRoot "src-tauri\resources\project-plus-sd.json"
$manifest = [ordered]@{
    name = "the supported Project+ SD card"
    size_bytes = $file.Length
    sha256 = $hash
}
$manifest | ConvertTo-Json | Set-Content -LiteralPath $manifestPath -Encoding utf8
Write-Host "Updated Project+ SD manifest:"
Write-Host "  Source: $resolvedSd"
Write-Host "  Size:   $($file.Length) bytes"
Write-Host "  SHA256: $hash"
