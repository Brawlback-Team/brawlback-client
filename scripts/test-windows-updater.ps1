$ErrorActionPreference = 'Stop'
$clientRoot = Split-Path -Parent $PSScriptRoot
$libPath = Join-Path $clientRoot 'src-tauri\src\lib.rs'
$source = Get-Content -LiteralPath $libPath -Raw
$match = [regex]::Match(
  $source,
  '(?s)const WINDOWS_CLIENT_UPDATER: &str = r#"\r?\n(?<script>.*?)\r?\n"#;'
)
if (-not $match.Success) {
  throw 'Could not extract the production Windows updater from lib.rs'
}

$testRoot = Join-Path ([System.IO.Path]::GetTempPath()) ('brawlback-updater-test-' + [guid]::NewGuid().ToString('N'))
$install = Join-Path $testRoot 'installed client'
$work = Join-Path $testRoot 'update work'
$payloadRoot = Join-Path $testRoot 'payload\Brawlback Client'
$archive = Join-Path $work 'update.zip'

function Write-TestFile {
  param([string]$Path, [string]$Value)
  New-Item -ItemType Directory -Path (Split-Path -Parent $Path) -Force | Out-Null
  [System.IO.File]::WriteAllText($Path, $Value)
}

function Assert-FileValue {
  param([string]$Path, [string]$Expected)
  if (-not (Test-Path -LiteralPath $Path -PathType Leaf)) {
    throw "Expected file was deleted: $Path"
  }
  $actual = Get-Content -LiteralPath $Path -Raw
  if ($actual -ne $Expected) {
    throw "Unexpected content in ${Path}: expected '$Expected', got '$actual'"
  }
}

try {
  New-Item -ItemType Directory -Path $install, $work, $payloadRoot -Force | Out-Null

  Write-TestFile (Join-Path $install 'Brawlback Client.exe') 'old-client'
  Write-TestFile (Join-Path $install 'Dolphin\Dolphin.exe') 'old-dolphin'
  Write-TestFile (Join-Path $install 'Dolphin\user\Config\Dolphin.ini') 'user-settings'
  Write-TestFile (Join-Path $install 'GameConfigs\custom-game\game.json') 'custom-game'
  Write-TestFile (Join-Path $install 'GameConfigs\official-game\game.json') 'old-official'
  Write-TestFile (Join-Path $install 'GameConfigs\official-game\custom-user-file.ini') 'custom-nested'
  New-Item -ItemType Directory -Path (Join-Path $install 'GameConfigs\empty-custom-folder') -Force | Out-Null
  Write-TestFile (Join-Path $install 'GameConfigs\vbrawl-netplay-launcher\game.json') 'retired-netplay'
  Write-TestFile (Join-Path $install 'GameConfigs\vbrawl-offline-launcher\game.json') 'retired-offline'

  Write-TestFile (Join-Path $payloadRoot 'Brawlback Client.exe') 'new-client'
  Write-TestFile (Join-Path $payloadRoot 'Dolphin\Dolphin.exe') 'new-dolphin'
  Write-TestFile (Join-Path $payloadRoot 'Dolphin\user\Config\Dolphin.ini') 'packaged-settings'
  Write-TestFile (Join-Path $payloadRoot 'GameConfigs\official-game\game.json') 'new-official'
  Write-TestFile (Join-Path $payloadRoot 'GameConfigs\new-official-game\game.json') 'new-game'

  Compress-Archive -LiteralPath $payloadRoot -DestinationPath $archive
  $updater = Join-Path $work 'install-update.ps1'
  [System.IO.File]::WriteAllText($updater, $match.Groups['script'].Value)
  $config = @{
    parentPid = $PID
    installDirectory = $install
    archivePath = $archive
    workDirectory = $work
    executableName = 'Brawlback Client.exe'
    transactionId = 'regression'
  }
  [System.IO.File]::WriteAllText(
    (Join-Path $work 'update.json'),
    ($config | ConvertTo-Json -Compress)
  )

  & powershell.exe -NoProfile -ExecutionPolicy Bypass -File $updater -Elevated -TestMode
  if ($LASTEXITCODE -ne 0) {
    throw "Production updater exited with code $LASTEXITCODE"
  }
  $errorFile = Join-Path $install '.brawlback-update-error.txt'
  if (Test-Path -LiteralPath $errorFile) {
    throw "Production updater reported an error: $(Get-Content -LiteralPath $errorFile -Raw)"
  }

  Assert-FileValue (Join-Path $install 'Brawlback Client.exe') 'new-client'
  Assert-FileValue (Join-Path $install 'Dolphin\Dolphin.exe') 'new-dolphin'
  Assert-FileValue (Join-Path $install 'Dolphin\user\Config\Dolphin.ini') 'user-settings'
  Assert-FileValue (Join-Path $install 'GameConfigs\custom-game\game.json') 'custom-game'
  Assert-FileValue (Join-Path $install 'GameConfigs\official-game\game.json') 'new-official'
  Assert-FileValue (Join-Path $install 'GameConfigs\official-game\custom-user-file.ini') 'custom-nested'
  Assert-FileValue (Join-Path $install 'GameConfigs\new-official-game\game.json') 'new-game'
  if (-not (Test-Path -LiteralPath (Join-Path $install 'GameConfigs\empty-custom-folder') -PathType Container)) {
    throw 'An empty custom GameConfigs directory was deleted'
  }
  foreach ($retiredConfig in @('vbrawl-netplay-launcher', 'vbrawl-offline-launcher')) {
    if (Test-Path -LiteralPath (Join-Path $install "GameConfigs\$retiredConfig")) {
      throw "The retired bundled config $retiredConfig survived the update"
    }
  }
  if (Get-ChildItem -LiteralPath $install -Force | Where-Object Name -Like '.brawlback-update-backup-*') {
    throw 'The updater left a transaction backup behind'
  }

  Write-Host 'Windows updater GameConfigs preservation test passed.'
} finally {
  Remove-Item -LiteralPath $testRoot -Recurse -Force -ErrorAction SilentlyContinue
}
