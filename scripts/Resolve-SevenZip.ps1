# Shared by Sync-VBrawlNetplayGameConfig.ps1 and its test. Dot-source this file, then call
# Resolve-SevenZip. It reads $SevenZipPath from the dot-sourcing script when that script defines one.

function Resolve-SevenZip {
    if (-not [string]::IsNullOrWhiteSpace($SevenZipPath)) {
        return (Resolve-Path -LiteralPath $SevenZipPath -ErrorAction Stop).Path
    }
    $command = Get-Command 7z.exe -ErrorAction SilentlyContinue
    if ($null -ne $command) { return $command.Source }
    $command = Get-Command 7z -ErrorAction SilentlyContinue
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
