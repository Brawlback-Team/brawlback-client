//! GitHub release selection, downloads, and platform installation.
use reqwest::blocking::Client;
use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

const MAX_PACKAGE: u64 = 2 * 1024 * 1024 * 1024;
#[cfg(unix)]
const MAX_EXPANDED_PACKAGE: u64 = 4 * MAX_PACKAGE;

#[cfg(unix)]
fn safe_archive_path(name: &str) -> Result<PathBuf, String> {
    use std::path::Component;
    if name.contains('\\') || name.contains(':') || name.starts_with('/') {
        return Err("The update contains an unsafe path".into());
    }
    let path = PathBuf::from(name);
    if path.as_os_str().is_empty()
        || !path
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
    {
        return Err("The update contains an unsafe path".into());
    }
    Ok(path)
}

#[cfg(unix)]
fn extract_package(archive: &Path, destination: &Path, root_name: &str) -> Result<(), String> {
    use std::path::Component;
    let mut archive = zip::ZipArchive::new(File::open(archive).map_err(|error| error.to_string())?)
        .map_err(|error| error.to_string())?;
    if archive.len() > 100_000 {
        return Err("The update contains too many files".into());
    }
    fs::create_dir_all(destination).map_err(|error| error.to_string())?;
    let mut expanded = 0u64;
    let mut links = Vec::new();
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).map_err(|error| error.to_string())?;
        let relative = safe_archive_path(
            entry
                .name()
                .map_err(|error| error.to_string())?
                .trim_end_matches('/'),
        )?;
        if !relative.starts_with(root_name) {
            return Err(format!("The update must contain a {root_name} directory"));
        }
        let path = destination.join(&relative);
        expanded = expanded
            .checked_add(entry.size())
            .ok_or("The update is too large")?;
        if expanded > MAX_EXPANDED_PACKAGE {
            return Err("The update is too large".into());
        }
        if entry.is_dir() {
            fs::create_dir_all(path).map_err(|error| error.to_string())?;
            continue;
        }
        if entry.is_symlink() {
            let mut target = String::new();
            entry
                .take(4097)
                .read_to_string(&mut target)
                .map_err(|error| error.to_string())?;
            if target.len() > 4096
                || target.contains('\\')
                || target.contains(':')
                || Path::new(&target).is_absolute()
            {
                return Err("The update contains an unsafe symbolic link".into());
            }
            let mut depth = relative
                .parent()
                .map_or(0, |parent| parent.components().count());
            for component in Path::new(&target).components() {
                match component {
                    Component::Normal(_) => depth += 1,
                    Component::ParentDir if depth > 1 => depth -= 1,
                    Component::CurDir => {}
                    _ => return Err("The update contains an escaping symbolic link".into()),
                }
            }
            links.push((path, target));
            continue;
        }
        fs::create_dir_all(path.parent().ok_or("Missing update parent")?)
            .map_err(|error| error.to_string())?;
        let mut output = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .map_err(|error| error.to_string())?;
        let expected = entry.size();
        let copied = std::io::copy(&mut (&mut entry).take(expected + 1), &mut output)
            .map_err(|error| error.to_string())?;
        if copied != expected {
            return Err("The update entry is incomplete".into());
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(
                &path,
                fs::Permissions::from_mode((entry.unix_mode().unwrap_or(0o644) & 0o777) | 0o600),
            )
            .map_err(|error| error.to_string())?;
        }
    }
    for (path, target) in &links {
        fs::create_dir_all(path.parent().ok_or("Missing link parent")?)
            .map_err(|error| error.to_string())?;
        #[cfg(unix)]
        std::os::unix::fs::symlink(target, path).map_err(|error| error.to_string())?;
        #[cfg(not(unix))]
        {
            let _ = target;
            return Err("Unexpected symbolic link in Windows update".into());
        }
    }
    let canonical_root = destination
        .join(root_name)
        .canonicalize()
        .map_err(|error| error.to_string())?;
    for (path, _) in links {
        if !path
            .canonicalize()
            .map_err(|error| error.to_string())?
            .starts_with(&canonical_root)
        {
            return Err("The update contains an escaping symbolic link".into());
        }
    }
    Ok(())
}
#[derive(Debug, Deserialize)]
pub(super) struct Release {
    pub tag_name: String,
    pub draft: bool,
    pub prerelease: bool,
    pub assets: Vec<Asset>,
}
#[derive(Clone, Debug, Deserialize)]
pub(super) struct Asset {
    pub id: u64,
    pub name: String,
    pub size: u64,
    pub browser_download_url: String,
}
#[derive(Clone, Debug)]
pub(super) struct Prepared {
    pub version: String,
    pub path: PathBuf,
    pub size: u64,
    pub sha256: String,
}

pub(super) enum PlatformRelease<'a> {
    Current,
    Unavailable,
    Available {
        version: String,
        asset: &'a Asset,
        checksums: &'a Asset,
    },
}

fn package_architecture(os: &str, arch: &str) -> Result<&'static str, String> {
    match (os, arch) {
        ("macos", "aarch64" | "x86_64") => Ok("universal"),
        ("windows" | "linux", "x86_64") => Ok("x86_64"),
        _ => Err(format!("Unsupported update platform: {os}-{arch}")),
    }
}

pub(super) fn package_name(version: &str, os: &str, arch: &str) -> Result<String, String> {
    let arch = package_architecture(os, arch)?;
    Ok(format!("Brawlback-{version}-{os}-{arch}-portable.zip"))
}

#[cfg(test)]
pub(super) fn select<'a>(
    release: &'a Release,
    current: &str,
    os: &str,
    arch: &str,
) -> Result<Option<(String, &'a Asset, &'a Asset)>, String> {
    if release.draft || release.prerelease {
        return Err("Launcher updates require a published stable release".into());
    }
    let version = Version::parse(
        release
            .tag_name
            .strip_prefix('v')
            .unwrap_or(&release.tag_name),
    )
    .map_err(|_| "Invalid launcher release version")?;
    if !version.pre.is_empty() || !version.build.is_empty() {
        return Err("Launcher releases must have a stable version".into());
    }
    if version <= Version::parse(current).map_err(|e| e.to_string())? {
        return Ok(None);
    }
    let name = package_name(&version.to_string(), os, arch)?;
    let asset = unique_asset(release, &name)?;
    let checksums = unique_asset(release, "SHA256SUMS")?;
    if asset.size == 0
        || asset.size > MAX_PACKAGE
        || checksums.size == 0
        || checksums.size > 64 * 1024
    {
        return Err("Invalid release asset size".into());
    }
    Ok(Some((version.to_string(), asset, checksums)))
}

pub(super) fn select_for_platform<'a>(
    release: &'a Release,
    current: &str,
    os: &str,
    arch: &str,
) -> PlatformRelease<'a> {
    if release.draft || release.prerelease {
        return PlatformRelease::Unavailable;
    }
    let Ok(version) = Version::parse(
        release
            .tag_name
            .strip_prefix('v')
            .unwrap_or(&release.tag_name),
    ) else {
        return PlatformRelease::Unavailable;
    };
    if !version.pre.is_empty() || !version.build.is_empty() {
        return PlatformRelease::Unavailable;
    }
    let Ok(current_version) = Version::parse(current) else {
        return PlatformRelease::Unavailable;
    };
    let Ok(name) = package_name(&version.to_string(), os, arch) else {
        return PlatformRelease::Unavailable;
    };
    let Ok(asset) = unique_asset(release, &name) else {
        return PlatformRelease::Unavailable;
    };
    let Ok(checksums) = unique_asset(release, "SHA256SUMS") else {
        return PlatformRelease::Unavailable;
    };
    if asset.size == 0
        || asset.size > MAX_PACKAGE
        || checksums.size == 0
        || checksums.size > 64 * 1024
    {
        return PlatformRelease::Unavailable;
    }
    if version <= current_version {
        return PlatformRelease::Current;
    }
    PlatformRelease::Available {
        version: version.to_string(),
        asset,
        checksums,
    }
}
fn unique_asset<'a>(release: &'a Release, name: &str) -> Result<&'a Asset, String> {
    let mut assets = release.assets.iter().filter(|a| a.name == name);
    let asset = assets.next().ok_or_else(|| {
        format!("The release is not ready: missing {name}. Retry after publication finishes.")
    })?;
    if assets.next().is_some() {
        return Err(format!("The release contains duplicate {name} assets"));
    }
    Ok(asset)
}
pub(super) fn checksum(text: &str, name: &str) -> Result<String, String> {
    let matches: Vec<_> = text
        .lines()
        .filter_map(|line| {
            let (digest, file) = line.split_once(char::is_whitespace)?;
            (file.trim().trim_start_matches('*') == name).then_some(digest)
        })
        .collect();
    if matches.len() != 1
        || matches[0].len() != 64
        || !matches[0].bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Err(format!("Missing or invalid SHA-256 checksum for {name}"));
    }
    Ok(matches[0].to_ascii_lowercase())
}
pub(super) fn asset_request(
    client: &Client,
    repository: &str,
    asset: &Asset,
    token: Option<&str>,
) -> Result<reqwest::blocking::RequestBuilder, String> {
    if let Some(token) = token {
        Ok(client
            .get(format!(
                "https://api.github.com/repos/{repository}/releases/assets/{}",
                asset.id
            ))
            .bearer_auth(token)
            .header("Accept", "application/octet-stream"))
    } else {
        let prefix = format!("https://github.com/{repository}/releases/download/");
        if !asset.browser_download_url.starts_with(&prefix) {
            return Err("Release asset URL is outside the configured GitHub repository".into());
        }
        Ok(client.get(&asset.browser_download_url))
    }
}

pub(super) fn download(
    request: reqwest::blocking::RequestBuilder,
    path: &Path,
    size: u64,
    digest: &str,
    mut progress: impl FnMut(u64),
) -> Result<(), String> {
    let result = (|| {
        let mut response = request
            .timeout(Duration::from_secs(600))
            .send()
            .map_err(|e| e.to_string())?
            .error_for_status()
            .map_err(|e| e.to_string())?;
        if response
            .content_length()
            .is_some_and(|length| length != size)
        {
            return Err("The update download size does not match its release".into());
        }
        let mut output = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
            .map_err(|e| e.to_string())?;
        let mut hasher = Sha256::new();
        let mut downloaded = 0;
        let mut buffer = [0; 64 * 1024];
        let mut last = Instant::now() - Duration::from_secs(1);
        loop {
            let count = response.read(&mut buffer).map_err(|e| e.to_string())?;
            if count == 0 {
                break;
            }
            downloaded += count as u64;
            if downloaded > size {
                return Err("Update exceeded its declared size".into());
            }
            output
                .write_all(&buffer[..count])
                .map_err(|e| e.to_string())?;
            hasher.update(&buffer[..count]);
            if last.elapsed() >= Duration::from_millis(100) || downloaded == size {
                progress(downloaded);
                last = Instant::now();
            }
        }
        if downloaded != size || format!("{:x}", hasher.finalize()) != digest {
            return Err("Update failed its size or SHA-256 verification".into());
        }
        output.sync_all().map_err(|e| e.to_string())
    })();
    if result.is_err() {
        let _ = fs::remove_file(path);
    }
    result
}
pub(super) fn verify(package: &Prepared) -> Result<(), String> {
    let mut file = File::open(&package.path).map_err(|e| e.to_string())?;
    if file.metadata().map_err(|e| e.to_string())?.len() != package.size {
        return Err("The downloaded update is incomplete".into());
    }
    let mut hasher = Sha256::new();
    let mut buffer = [0; 64 * 1024];
    loop {
        let count = file.read(&mut buffer).map_err(|e| e.to_string())?;
        if count == 0 {
            break;
        }
        hasher.update(&buffer[..count]);
    }
    if format!("{:x}", hasher.finalize()) != package.sha256 {
        return Err("The downloaded update has changed; check for updates again".into());
    }
    Ok(())
}

// Same-directory staging and backup preserve the running installation on preparation failure.
#[cfg(target_os = "linux")]
fn validate_appimage(path: &Path) -> Result<(), String> {
    let mut header = [0; 12];
    File::open(path)
        .and_then(|mut f| f.read_exact(&mut header))
        .map_err(|e| e.to_string())?;
    if &header[..4] != b"\x7fELF"
        || header[4] != 2
        || &header[8..10] != b"AI"
        || ![1, 2].contains(&header[10])
    {
        return Err("The update package is not an x86_64 AppImage".into());
    }
    Ok(())
}

#[cfg(target_os = "windows")]
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct WindowsPortableUpdaterConfig {
    parent_pid: u32,
    install_directory: String,
    archive_path: String,
    work_directory: String,
    executable_name: String,
    transaction_id: String,
    restart: bool,
}

#[cfg(target_os = "windows")]
const WINDOWS_CLIENT_UPDATER: &str = r#"
param([switch]$Elevated, [switch]$TestMode)
$ErrorActionPreference = 'Stop'
$configPath = Join-Path $PSScriptRoot 'update.json'
$config = Get-Content -LiteralPath $configPath -Raw | ConvertFrom-Json
$install = [System.IO.Path]::GetFullPath([string]$config.installDirectory)
$work = [System.IO.Path]::GetFullPath([string]$config.workDirectory)
$archive = [System.IO.Path]::GetFullPath([string]$config.archivePath)
$executableName = [string]$config.executableName
$transaction = [string]$config.transactionId
$shouldRestart = [bool]$config.restart
$targetExecutable = Join-Path $install $executableName
$backup = Join-Path $install ('.brawlback-update-backup-' + $transaction)
$expanded = Join-Path $work 'expanded'
$errorFile = Join-Path $install '.brawlback-update-error.txt'
$handedOff = $false

function Test-InstallWriteAccess {
  $probe = Join-Path $install ('.brawlback-update-probe-' + $PID)
  try {
    [System.IO.File]::WriteAllText($probe, 'probe')
    Remove-Item -LiteralPath $probe -Force
    return $true
  } catch {
    return $false
  }
}

function Start-InstalledClient {
  if ($TestMode -or -not $shouldRestart) {
    return
  }
  if (Test-Path -LiteralPath $targetExecutable -PathType Leaf) {
    Start-Process -FilePath $targetExecutable -WorkingDirectory $install
  }
}

function Remove-UpdateFiles {
  Remove-Item -LiteralPath $expanded -Recurse -Force -ErrorAction SilentlyContinue
}

function Remove-DownloadedPackage {
  $archiveDirectory = Split-Path -Parent $archive
  Remove-Item -LiteralPath $archive -Force -ErrorAction SilentlyContinue
  Remove-Item -LiteralPath (Join-Path $archiveDirectory 'download.lock') -Force -ErrorAction SilentlyContinue
  if ((Test-Path -LiteralPath $archiveDirectory -PathType Container) -and
      $null -eq (Get-ChildItem -LiteralPath $archiveDirectory -Force | Select-Object -First 1)) {
    [System.IO.Directory]::Delete($archiveDirectory)
  }
}

function Move-DirectoryWithRetry {
  param([string]$Source, [string]$Destination)

  for ($attempt = 1; $attempt -le 20; $attempt++) {
    try {
      Move-Item -LiteralPath $Source -Destination $Destination
      return
    } catch {
      if ($attempt -eq 20) {
        throw
      }
      Start-Sleep -Milliseconds 250
    }
  }
}

function Get-Sha256Hash {
  param([string]$Path)

  # Get-FileHash is unavailable when Windows PowerShell inherits PowerShell 7's PSModulePath.
  $stream = [System.IO.File]::OpenRead($Path)
  $sha256 = [System.Security.Cryptography.SHA256]::Create()
  try {
    return [System.BitConverter]::ToString($sha256.ComputeHash($stream)).Replace('-', '')
  } finally {
    $sha256.Dispose()
    $stream.Dispose()
  }
}

function Merge-SavedFiles {
  param([string]$Source, [string]$Destination, [switch]$PlayerProfile)

  $sourceRoot = [System.IO.Path]::GetFullPath($Source).TrimEnd(
    [System.IO.Path]::DirectorySeparatorChar,
    [System.IO.Path]::AltDirectorySeparatorChar
  ) + [System.IO.Path]::DirectorySeparatorChar
  Get-ChildItem -LiteralPath $Source -Force -Recurse | ForEach-Object {
    $fullPath = [System.IO.Path]::GetFullPath($_.FullName)
    if (-not $fullPath.StartsWith($sourceRoot, [System.StringComparison]::OrdinalIgnoreCase)) {
      throw "Saved file is outside the source directory: $fullPath"
    }
    $relative = $fullPath.Substring($sourceRoot.Length)
    $target = Join-Path $Destination $relative
    if ($_.PSIsContainer) {
      New-Item -ItemType Directory -Path $target -Force | Out-Null
    } elseif (-not (Test-Path -LiteralPath $target) -or ($PlayerProfile -and $relative -notlike 'Launcher\*')) {
      $parent = Split-Path -Parent $target
      New-Item -ItemType Directory -Path $parent -Force | Out-Null
      Copy-Item -LiteralPath $_.FullName -Destination $target -Force
    }
  }
}

try {
  if (-not $TestMode -and -not $Elevated -and -not (Test-InstallWriteAccess)) {
    $arguments = '-NoProfile -ExecutionPolicy Bypass -File "' + $PSCommandPath + '" -Elevated'
    Start-Process -FilePath 'powershell.exe' -Verb RunAs -ArgumentList $arguments
    $handedOff = $true
    exit 0
  }

  if (-not $TestMode) {
    Wait-Process -Id ([int]$config.parentPid) -Timeout 30 -ErrorAction SilentlyContinue

    $remainingParent = Get-Process -Id ([int]$config.parentPid) -ErrorAction SilentlyContinue
    if ($remainingParent) {
      Stop-Process -Id $remainingParent.Id -Force -ErrorAction SilentlyContinue
      Wait-Process -Id $remainingParent.Id -Timeout 5 -ErrorAction SilentlyContinue
    }

    $clientProcessName = [System.IO.Path]::GetFileNameWithoutExtension($executableName)
    Get-Process -Name $clientProcessName -ErrorAction SilentlyContinue |
      Where-Object {
        try {
          $_.Path -and
          [System.IO.Path]::GetFullPath($_.Path).Equals($targetExecutable, [System.StringComparison]::OrdinalIgnoreCase)
        } catch {
          $false
        }
      } |
      ForEach-Object { Stop-Process -Id $_.Id -Force -ErrorAction SilentlyContinue }

    $dolphinProcesses = @(Get-Process -Name 'Dolphin' -ErrorAction SilentlyContinue |
      Where-Object {
        try {
          $_.Path -and
          [System.IO.Path]::GetFullPath($_.Path).StartsWith($install + [System.IO.Path]::DirectorySeparatorChar, [System.StringComparison]::OrdinalIgnoreCase)
        } catch {
          $false
        }
      })
    $dolphinProcesses | ForEach-Object {
      Stop-Process -Id $_.Id -Force -ErrorAction SilentlyContinue
    }
    $dolphinProcesses | ForEach-Object {
      Wait-Process -Id $_.Id -Timeout 10 -ErrorAction SilentlyContinue
    }
  }

  if (Test-Path -LiteralPath $backup) {
    throw 'A previous update transaction is still present in the installation directory'
  }

  Expand-Archive -LiteralPath $archive -DestinationPath $expanded -Force
  $payload = Join-Path $expanded 'Brawlback Client'
  if (-not (Test-Path -LiteralPath $payload -PathType Container)) {
    $payload = $expanded
  }
  $payloadExecutable = Join-Path $payload 'Brawlback Client.exe'
  $payloadMarker = Join-Path $payload '.brawlback-release.json'
  if (-not (Test-Path -LiteralPath $payloadExecutable -PathType Leaf) -or
      -not (Test-Path -LiteralPath $payloadMarker -PathType Leaf) -or
      -not (Test-Path -LiteralPath (Join-Path $payload 'Dolphin\Dolphin.exe') -PathType Leaf) -or
      -not (Test-Path -LiteralPath (Join-Path $payload 'Dolphin\Sys') -PathType Container) -or
      -not (Test-Path -LiteralPath (Join-Path $payload 'Dolphin\qt.conf') -PathType Leaf) -or
      -not (Test-Path -LiteralPath (Join-Path $payload 'Dolphin\user\Launcher\Project+ Netplay Launcher.dol') -PathType Leaf) -or
      -not (Test-Path -LiteralPath (Join-Path $payload 'GameConfigs') -PathType Container)) {
    throw 'The downloaded archive does not contain a complete Brawlback release'
  }

  New-Item -ItemType Directory -Path $backup | Out-Null
  $currentDolphin = Join-Path $install 'Dolphin'
  $currentGameConfigs = Join-Path $install 'GameConfigs'
  $currentMarker = Join-Path $install '.brawlback-release.json'
  try {
    if (Test-Path -LiteralPath $targetExecutable -PathType Leaf) {
      Move-Item -LiteralPath $targetExecutable -Destination (Join-Path $backup $executableName)
    }
    if (Test-Path -LiteralPath $currentMarker -PathType Leaf) {
      Move-Item -LiteralPath $currentMarker -Destination (Join-Path $backup '.brawlback-release.json')
    }
    if (Test-Path -LiteralPath $currentDolphin) {
      Move-DirectoryWithRetry -Source $currentDolphin -Destination (Join-Path $backup 'Dolphin')
    }
    if (Test-Path -LiteralPath $currentGameConfigs) {
      Move-Item -LiteralPath $currentGameConfigs -Destination (Join-Path $backup 'GameConfigs')
    }

    Move-Item -LiteralPath (Join-Path $payload 'Dolphin') -Destination $currentDolphin
    Move-Item -LiteralPath (Join-Path $payload 'GameConfigs') -Destination $currentGameConfigs
    $previousGameConfigs = Join-Path $backup 'GameConfigs'
    if (Test-Path -LiteralPath $previousGameConfigs -PathType Container) {
      Merge-SavedFiles -Source $previousGameConfigs -Destination $currentGameConfigs
    }
    foreach ($retiredConfig in @('vbrawl-netplay-launcher', 'vbrawl-offline-launcher')) {
      $retiredPath = Join-Path $currentGameConfigs $retiredConfig
      if (Test-Path -LiteralPath $retiredPath) {
        Remove-Item -LiteralPath $retiredPath -Recurse -Force
      }
    }
    $payloadHash = Get-Sha256Hash $payloadExecutable
    Move-Item -LiteralPath $payloadExecutable -Destination $targetExecutable
    Move-Item -LiteralPath $payloadMarker -Destination $currentMarker
    $archiveExecutable = Join-Path $payload 'Brawlback Client.exe'
    if (Test-Path -LiteralPath $archiveExecutable -PathType Leaf) {
      throw 'The update executable was not moved into the installation directory'
    }
    if (-not (Test-Path -LiteralPath $targetExecutable -PathType Leaf) -or
        (Get-Item -LiteralPath $targetExecutable).Length -le 0) {
      throw 'The installed update executable is missing or empty'
    }
    $installedHash = Get-Sha256Hash $targetExecutable
    if ($installedHash -ne $payloadHash) {
      throw 'The installed update executable failed verification'
    }
    $previousUser = Join-Path $backup 'Dolphin/User'
    if (Test-Path -LiteralPath $previousUser -PathType Container) {
      Merge-SavedFiles -Source $previousUser -Destination (Join-Path $currentDolphin 'User') -PlayerProfile
    }
  } catch {
    if (Test-Path -LiteralPath (Join-Path $backup 'Dolphin')) {
      Remove-Item -LiteralPath $currentDolphin -Recurse -Force -ErrorAction SilentlyContinue
      Move-Item -LiteralPath (Join-Path $backup 'Dolphin') -Destination $currentDolphin
    }
    if (Test-Path -LiteralPath (Join-Path $backup 'GameConfigs')) {
      Remove-Item -LiteralPath $currentGameConfigs -Recurse -Force -ErrorAction SilentlyContinue
      Move-Item -LiteralPath (Join-Path $backup 'GameConfigs') -Destination $currentGameConfigs
    }
    if (Test-Path -LiteralPath (Join-Path $backup $executableName)) {
      Remove-Item -LiteralPath $targetExecutable -Force -ErrorAction SilentlyContinue
      Move-Item -LiteralPath (Join-Path $backup $executableName) -Destination $targetExecutable
    }
    if (Test-Path -LiteralPath (Join-Path $backup '.brawlback-release.json')) {
      Remove-Item -LiteralPath $currentMarker -Force -ErrorAction SilentlyContinue
      Move-Item -LiteralPath (Join-Path $backup '.brawlback-release.json') -Destination $currentMarker
    }
    throw
  }

  Remove-Item -LiteralPath $backup -Recurse -Force
  Remove-Item -LiteralPath $errorFile -Force -ErrorAction SilentlyContinue
  Remove-UpdateFiles
  Remove-DownloadedPackage
  Start-InstalledClient
} catch {
  try { [System.IO.File]::WriteAllText($errorFile, $_.Exception.ToString()) } catch {}
  Remove-UpdateFiles
  Start-InstalledClient
} finally {
  if (-not $handedOff) {
    Remove-Item -LiteralPath $configPath -Force -ErrorAction SilentlyContinue
    Remove-Item -LiteralPath $PSCommandPath -Force -ErrorAction SilentlyContinue
    Remove-Item -LiteralPath $work -Recurse -Force -ErrorAction SilentlyContinue
  }
}
"#;

#[cfg(target_os = "windows")]
fn install_windows_portable_zip(package: &Prepared, restart: bool) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    use std::time::{SystemTime, UNIX_EPOCH};

    const CREATE_NO_WINDOW: u32 = 0x08000000;
    let executable = std::env::current_exe()
        .map_err(|error| format!("Could not locate the running client: {error}"))?;
    let install_directory = executable
        .parent()
        .ok_or_else(|| "Could not locate the client installation directory".to_string())?;
    let executable_name = executable
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| "The client executable name is invalid".to_string())?;
    let transaction_id = format!(
        "{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |duration| duration.as_millis())
    );
    let work_directory = std::env::temp_dir().join(format!("brawlback-update-{transaction_id}"));
    fs::create_dir_all(&work_directory)
        .map_err(|error| format!("Could not prepare the update directory: {error}"))?;
    let updater_path = work_directory.join("install-update.ps1");
    let config_path = work_directory.join("update.json");
    fs::write(&updater_path, WINDOWS_CLIENT_UPDATER)
        .map_err(|error| format!("Could not create the update helper: {error}"))?;
    let config = WindowsPortableUpdaterConfig {
        parent_pid: std::process::id(),
        install_directory: install_directory.to_string_lossy().into_owned(),
        archive_path: package.path.to_string_lossy().into_owned(),
        work_directory: work_directory.to_string_lossy().into_owned(),
        executable_name: executable_name.to_string(),
        transaction_id,
        restart,
    };
    fs::write(
        &config_path,
        serde_json::to_vec(&config)
            .map_err(|error| format!("Could not serialize the update instructions: {error}"))?,
    )
    .map_err(|error| format!("Could not save the update instructions: {error}"))?;

    std::process::Command::new("powershell.exe")
        .env_remove("PSModulePath")
        .args([
            "-NoProfile",
            "-ExecutionPolicy",
            "Bypass",
            "-File",
            updater_path
                .to_str()
                .ok_or_else(|| "The update helper path is invalid".to_string())?,
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|error| format!("Could not start the update helper: {error}"))?;
    Ok(())
}

#[cfg(unix)]
fn merge_saved_files(
    previous: &Path,
    staged: &Path,
    prefer_previous: &dyn Fn(&Path) -> bool,
) -> std::io::Result<()> {
    for entry in fs::read_dir(previous)? {
        let entry = entry?;
        let target = staged.join(entry.file_name());
        let source_type = entry.file_type()?;
        let target_type = match fs::symlink_metadata(&target) {
            Ok(meta) => Some(meta.file_type()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(e),
        };
        if source_type.is_dir() {
            if target_type.is_none() {
                fs::create_dir(&target)?;
            } else if !target_type.is_some_and(|t| t.is_dir()) {
                continue;
            }
            merge_saved_files(&entry.path(), &target, prefer_previous)?;
        } else {
            if let Some(kind) = target_type {
                if kind.is_dir() || !prefer_previous(&target) {
                    continue;
                }
                fs::remove_file(&target)?;
            }
            if source_type.is_symlink() {
                std::os::unix::fs::symlink(fs::read_link(entry.path())?, &target)?;
            } else if source_type.is_file() {
                #[cfg(target_os = "linux")]
                if fs::hard_link(entry.path(), &target).is_ok() {
                    continue;
                }
                fs::copy(entry.path(), &target)?;
            }
        }
    }
    Ok(())
}

#[cfg(unix)]
fn preserve_runtime_data(previous: &Path, staged: &Path) -> Result<(), String> {
    use crate::bundled_dolphin;

    let incoming = bundled_dolphin::portable_user_directory(staged)?;
    let existing = bundled_dolphin::package_user_dir(&previous.join("Dolphin"));
    if existing.is_dir() {
        let launchers = incoming.join("Launcher");
        merge_saved_files(&existing, &incoming, &|path| !path.starts_with(&launchers))
            .map_err(|e| format!("Could not preserve Dolphin/User: {e}"))?;
    }
    if previous.join("GameConfigs").is_dir() {
        merge_saved_files(
            &previous.join("GameConfigs"),
            &staged.join("GameConfigs"),
            &|_| false,
        )
        .map_err(|e| format!("Could not preserve GameConfigs: {e}"))?;
    }
    Ok(())
}

/// Installs the signed app's embedded runtime in a writable, stable location.
#[cfg(target_os = "macos")]
pub(crate) fn prepare_mac_runtime(
    archive: &Path,
    data: &Path,
    legacy: Option<&Path>,
    version: &str,
) -> Result<PathBuf, Box<dyn std::error::Error>> {
    use crate::bundled_dolphin;

    fs::create_dir_all(data)?;
    let install_lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(data.join("runtime-install.lock"))?;
    install_lock.lock()?;
    let runtime = data.join("Runtime");
    let backup = data.join("Runtime.previous");
    if !runtime.exists() && backup.is_dir() {
        fs::rename(&backup, &runtime)?;
    }
    let marker = ".brawlback-runtime-version";
    if fs::read_to_string(runtime.join(marker)).ok().as_deref() == Some(version)
        && bundled_dolphin::portable_user_directory(&runtime).is_ok()
        && runtime.join("GameConfigs/vbrawl/vBrawl_V4.raw").is_file()
    {
        return Ok(runtime);
    }

    let running = bundled_dolphin::lock_in(data)?;
    running
        .try_lock()
        .map_err(|_| "Close Dolphin to update the Brawlback runtime.")?;
    let work = tempfile::tempdir_in(data)?;
    extract_package(archive, work.path(), "Runtime")?;
    let staged = work.path().join("Runtime");
    bundled_dolphin::portable_user_directory(&staged)?;
    if !staged.join("GameConfigs/vbrawl/vBrawl_V4.raw").is_file() {
        return Err("The bundled runtime is missing the vBrawl SD image".into());
    }
    if runtime.is_dir() {
        preserve_runtime_data(&runtime, &staged)?;
    } else if let Some(legacy) = legacy {
        preserve_runtime_data(legacy, &staged)?;
    }
    fs::write(staged.join(marker), version)?;
    // Keep the previous runtime recoverable across a quit between the two renames.
    if backup.exists() {
        fs::remove_dir_all(&backup)?;
    }
    if runtime.is_dir() {
        fs::rename(&runtime, &backup)?;
    }
    if let Err(error) = fs::rename(staged, &runtime) {
        if backup.is_dir() {
            fs::rename(&backup, &runtime)?;
        }
        return Err(error.into());
    }
    if backup.is_dir() {
        let _ = fs::remove_dir_all(backup);
    }
    Ok(runtime)
}

#[cfg(unix)]
fn install_portable_zip(package: &Prepared, client: &Path) -> Result<(), String> {
    let directory = client.parent().ok_or("Missing installation directory")?;
    let work = tempfile::Builder::new()
        .prefix(".brawlback-update-")
        .tempdir_in(directory)
        .map_err(|e| format!("Could not stage an update in {}: {e}", directory.display()))?;
    extract_package(&package.path, work.path(), "Brawlback Client")?;
    let staged = work.path().join("Brawlback Client");
    let marker = ".brawlback-release.json";
    let metadata: serde_json::Value = serde_json::from_slice(
        &fs::read(staged.join(marker)).map_err(|e| format!("Missing release metadata: {e}"))?,
    )
    .map_err(|e| e.to_string())?;
    if metadata["version"] != package.version
        || metadata["platform"] != std::env::consts::OS
        || metadata["architecture"] != package_architecture(std::env::consts::OS, std::env::consts::ARCH)?
    {
        return Err("Update metadata does not match the selected release".into());
    }
    #[cfg(target_os = "macos")]
    {
        let client_name = "Brawlback.app";
        let bundle = staged.join(client_name).join("Contents");
        if !bundle.join("MacOS/brawlback-client").is_file() {
            return Err("The update is missing the client executable".into());
        }
        if !bundle.join("Resources/brawlback-runtime.zip").is_file() {
            return Err("The update is missing the embedded Dolphin runtime".into());
        }
        for (key, expected) in [
            ("CFBundleIdentifier", "gg.brawlback.client"),
            ("CFBundleShortVersionString", package.version.as_str()),
        ] {
            let output = std::process::Command::new("/usr/libexec/PlistBuddy")
                .args(["-c", &format!("Print :{key}")])
                .arg(bundle.join("Info.plist"))
                .output()
                .map_err(|e| e.to_string())?;
            if !output.status.success()
                || String::from_utf8_lossy(&output.stdout).trim() != expected
            {
                return Err(format!("The app update has an unexpected {key}"));
            }
        }
        activate_package(work, &[(staged.join(client_name), client.to_owned())])
    }
    #[cfg(target_os = "linux")]
    {
        let app = staged.join("Brawlback.AppImage");
        validate_appimage(&app)?;
        crate::bundled_dolphin::portable_user_directory(directory)?;
        let configs = staged.join("GameConfigs");
        if !configs.is_dir() {
            return Err("The update is missing GameConfigs".into());
        }
        preserve_runtime_data(directory, &staged)?;
        let entries = [
            (staged.join("Dolphin"), directory.join("Dolphin")),
            (configs, directory.join("GameConfigs")),
            (staged.join(marker), directory.join(marker)),
            (app, client.to_owned()),
        ];
        activate_package(work, &entries)
    }
}

#[cfg(unix)]
fn activate_package(work: tempfile::TempDir, entries: &[(PathBuf, PathBuf)]) -> Result<(), String> {
    let mut moves = Vec::new();
    let result = (|| -> std::io::Result<()> {
        for (i, (new, installed)) in entries.iter().enumerate() {
            if installed.try_exists()? {
                let backup = work.path().join(format!("previous-{i}"));
                fs::rename(installed, &backup)?;
                moves.push((backup, installed.clone()));
            }
            fs::rename(new, installed)?;
            moves.push((installed.clone(), new.clone()));
        }
        Ok(())
    })();
    if let Err(error) = result {
        for (from, to) in moves.into_iter().rev() {
            if let Err(restore) = fs::rename(from, to) {
                return Err(format!("Update failed: {error}. Could not restore files: {restore}. Recovery files: {}", work.keep().display()));
            }
        }
        return Err(format!("Could not install the update: {error}"));
    }
    Ok(())
}

pub(super) fn install(package: &Prepared, restart: bool) -> Result<(), String> {
    verify(package)?;
    #[cfg(windows)]
    {
        install_windows_portable_zip(package, restart)
    }
    #[cfg(unix)]
    {
        let _ = restart;
        install_portable_zip(package, &crate::bundled_dolphin::client_path()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{net::TcpListener, thread};
    fn release(version: &str) -> Release {
        let mut assets: Vec<_> = ["windows", "linux", "macos"]
            .into_iter()
            .enumerate()
            .map(|(index, os)| Asset {
                id: index as u64 + 1,
                name: package_name(version, os, "x86_64").unwrap(),
                size: 100,
                browser_download_url: format!(
                    "https://github.com/test/repo/releases/download/v{version}/package"
                ),
            })
            .collect();
        assets.push(Asset {
            id: 4,
            name: "SHA256SUMS".into(),
            size: 100,
            browser_download_url:
                "https://github.com/test/repo/releases/download/v1.0.0/SHA256SUMS".into(),
        });
        Release {
            tag_name: format!("v{version}"),
            draft: false,
            prerelease: false,
            assets,
        }
    }
    #[test]
    fn stable_release_selection_matches_platform_and_compares_semver() {
        let r = release("1.10.0");
        for (os, suffix) in [
            ("windows", "-windows-x86_64-portable.zip"),
            ("linux", "-linux-x86_64-portable.zip"),
            ("macos", "-macos-universal-portable.zip"),
        ] {
            let (version, asset, sums) = select(&r, "1.9.0", os, "x86_64").unwrap().unwrap();
            assert_eq!(version, "1.10.0");
            assert!(asset.name.ends_with(suffix));
            assert_eq!(sums.name, "SHA256SUMS");
        }
        assert!(select(&r, "1.10.0", "linux", "x86_64").unwrap().is_none());
        assert!(select(&r, "2.0.0", "linux", "x86_64").unwrap().is_none());
        assert!(select(&r, "1.9.0", "linux", "aarch64").is_err());
    }
    #[test]
    fn excludes_prereleases_drafts_and_unfinished_publications() {
        let mut r = release("1.0.0");
        r.prerelease = true;
        assert!(select(&r, "0.1.0", "linux", "x86_64").is_err());
        r.prerelease = false;
        r.draft = true;
        assert!(select(&r, "0.1.0", "linux", "x86_64").is_err());
        r.draft = false;
        r.tag_name = "v1.0.0-beta.1".into();
        assert!(select(&r, "0.1.0", "linux", "x86_64").is_err());
        r.tag_name = "v1.0.0".into();
        r.assets.pop();
        assert!(select(&r, "0.1.0", "linux", "x86_64")
            .unwrap_err()
            .contains("SHA256SUMS"));
        r.assets.clear();
        assert!(select(&r, "1.0.0", "linux", "x86_64").unwrap().is_none());
    }
    #[test]
    fn checksum_file_must_identify_exactly_one_package() {
        let sum = "a".repeat(64);
        assert_eq!(
            checksum(&format!("{sum}  package.exe\n"), "package.exe").unwrap(),
            sum
        );
        assert!(checksum(&format!("{sum}  other.exe"), "package.exe").is_err());
        assert!(checksum("bad  package.exe", "package.exe").is_err());
        assert!(checksum(
            &format!("{sum}  package.exe\n{sum}  package.exe"),
            "package.exe"
        )
        .is_err());
    }
    #[test]
    fn download_urls_stay_in_the_release_repository_and_private_tokens_use_asset_api() {
        let client = Client::new();
        let mut asset = release("1.0.0").assets.remove(0);
        let request = asset_request(&client, "test/repo", &asset, None)
            .unwrap()
            .build()
            .unwrap();
        assert!(!request.headers().contains_key("authorization"));
        asset.browser_download_url = "https://example.invalid/package".into();
        assert!(asset_request(&client, "test/repo", &asset, None).is_err());
        let request = asset_request(&client, "test/repo", &asset, Some("test-token"))
            .unwrap()
            .build()
            .unwrap();
        assert_eq!(
            request.url().as_str(),
            "https://api.github.com/repos/test/repo/releases/assets/1"
        );
        assert!(request.headers()["authorization"].is_sensitive());
    }
    fn serve(bytes: Vec<u8>, declared: usize) -> (String, thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let thread = thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let mut request = [0; 4096];
            let _ = socket.read(&mut request);
            let _ = write!(
                socket,
                "HTTP/1.1 200 OK\r\nContent-Length: {declared}\r\nConnection: close\r\n\r\n"
            );
            let _ = socket.write_all(&bytes);
        });
        (url, thread)
    }
    #[test]
    fn interrupted_or_corrupt_download_can_be_retried_and_cached_bytes_are_rechecked() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("package");
        let data = b"complete update";
        let digest = format!("{:x}", Sha256::digest(data));
        for bytes in [
            b"short".to_vec(),
            b"corrupted bytes".to_vec(),
            data.to_vec(),
        ] {
            let (url, server) = serve(bytes.clone(), data.len());
            let result = download(
                Client::new().get(url),
                &path,
                data.len() as u64,
                &digest,
                |_| {},
            );
            server.join().unwrap();
            if bytes == data {
                assert!(result.is_ok());
            } else {
                assert!(result.is_err());
                assert!(!path.exists());
            }
        }
        let p = Prepared {
            version: "1.0.0".into(),
            path: path.clone(),
            size: data.len() as u64,
            sha256: digest,
        };
        verify(&p).unwrap();
        fs::write(path, b"corrupted bytes").unwrap();
        assert!(verify(&p).is_err());
    }
    #[test]
    fn platform_selection_distinguishes_available_current_and_unavailable() {
        let mut r = release("1.10.0");
        assert!(matches!(
            select_for_platform(&r, "1.9.0", "windows", "x86_64"),
            PlatformRelease::Available { .. }
        ));
        assert!(matches!(
            select_for_platform(&r, "1.10.0", "linux", "x86_64"),
            PlatformRelease::Current
        ));
        assert!(matches!(
            select_for_platform(&r, "1.9.0", "linux", "aarch64"),
            PlatformRelease::Unavailable
        ));
        for arch in ["aarch64", "x86_64"] {
            let PlatformRelease::Available { asset, .. } =
                select_for_platform(&r, "1.9.0", "macos", arch)
            else {
                panic!("missing universal update for {arch}");
            };
            assert_eq!(asset.name, "Brawlback-1.10.0-macos-universal-portable.zip");
        }
        // A release missing the current OS's asset is unavailable for that platform.
        r.assets.retain(|a| !a.name.contains("windows"));
        assert!(matches!(
            select_for_platform(&r, "1.9.0", "windows", "x86_64"),
            PlatformRelease::Unavailable
        ));
        assert!(matches!(
            select_for_platform(&r, "1.10.0", "windows", "x86_64"),
            PlatformRelease::Unavailable
        ));
        assert!(matches!(
            select_for_platform(&r, "1.9.0", "linux", "x86_64"),
            PlatformRelease::Available { .. }
        ));
    }
    #[test]
    fn a_windows_installer_only_release_allows_the_zip_fallback() {
        let mut release = release("1.10.0");
        let windows_zip = "Brawlback-1.10.0-windows-x86_64-portable.zip";
        let asset = release.assets.iter_mut().find(|asset| asset.name == windows_zip)
            .expect("Windows portable ZIP");
        asset.name = "Brawlback-1.10.0-windows-x86_64.exe".into();
        assert!(matches!(
            select_for_platform(&release, "1.9.0", "windows", "x86_64"),
            PlatformRelease::Unavailable
        ));
    }
    #[cfg(target_os = "windows")]
    #[test]
    fn portable_update_preserves_user_data_custom_configs_and_release_markers() {
        use zip::{write::SimpleFileOptions, ZipWriter};

        let temporary = tempfile::tempdir().unwrap();
        let install = temporary.path().join("Installed Brawlback");
        let payload = temporary.path().join("Brawlback Client");
        let work = temporary.path().join("update work");
        fs::create_dir_all(install.join("Dolphin/user/Config")).unwrap();
        fs::create_dir_all(install.join("GameConfigs/custom-game")).unwrap();
        fs::write(install.join("Brawlback Client.exe"), b"old client").unwrap();
        fs::write(install.join(".brawlback-release.json"), b"old marker").unwrap();
        fs::write(install.join("Dolphin/Dolphin.exe"), b"old dolphin").unwrap();
        fs::write(
            install.join("Dolphin/user/Config/Dolphin.ini"),
            b"player settings",
        )
        .unwrap();
        fs::write(
            install.join("GameConfigs/custom-game/game.json"),
            b"custom config",
        )
        .unwrap();

        let files: [(&str, &[u8]); 9] = [
            ("Brawlback Client.exe", b"new client"),
            (".brawlback-release.json", b"new root marker"),
            ("Dolphin/.brawlback-release.json", b"new nested marker"),
            ("Dolphin/Dolphin.exe", b"new dolphin"),
            ("Dolphin/Sys/GC/font_ansi.bin", b"system data"),
            ("Dolphin/qt.conf", b"qt config"),
            (
                "Dolphin/user/Launcher/Project+ Netplay Launcher.dol",
                b"launcher",
            ),
            ("Dolphin/user/Config/Dolphin.ini", b"packaged defaults"),
            ("GameConfigs/README.md", b"packaged configs"),
        ];
        for (relative, contents) in files {
            let path = payload.join(relative);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, contents).unwrap();
        }

        let archive = temporary.path().join("update.zip");
        let mut zip = ZipWriter::new(File::create(&archive).unwrap());
        for (relative, _) in files {
            zip.start_file(
                format!("Brawlback Client/{}", relative.replace('\\', "/")),
                SimpleFileOptions::default(),
            )
            .unwrap();
            zip.write_all(&fs::read(payload.join(relative)).unwrap())
                .unwrap();
        }
        zip.finish().unwrap();

        fs::create_dir_all(&work).unwrap();
        let updater = work.join("install-update.ps1");
        fs::write(&updater, WINDOWS_CLIENT_UPDATER).unwrap();
        let config = WindowsPortableUpdaterConfig {
            parent_pid: std::process::id(),
            install_directory: install.to_string_lossy().into_owned(),
            archive_path: archive.to_string_lossy().into_owned(),
            work_directory: work.to_string_lossy().into_owned(),
            executable_name: "Brawlback Client.exe".into(),
            transaction_id: "test-transaction".into(),
            restart: false,
        };
        fs::write(
            work.join("update.json"),
            serde_json::to_vec(&config).unwrap(),
        )
        .unwrap();
        let output = std::process::Command::new("powershell.exe")
            .env_remove("PSModulePath")
            .args([
                "-NoProfile",
                "-ExecutionPolicy",
                "Bypass",
                "-File",
                updater.to_str().unwrap(),
                "-TestMode",
            ])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "stdout={} stderr={}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(fs::read(install.join("Brawlback Client.exe")).unwrap(), b"new client");
        assert_eq!(
            fs::read(install.join(".brawlback-release.json")).unwrap(),
            b"new root marker"
        );
        assert_eq!(
            fs::read(install.join("Dolphin/.brawlback-release.json")).unwrap(),
            b"new nested marker"
        );
        assert_eq!(
            fs::read(install.join("Dolphin/user/Config/Dolphin.ini")).unwrap(),
            b"player settings"
        );
        assert_eq!(
            fs::read(install.join("GameConfigs/custom-game/game.json")).unwrap(),
            b"custom config"
        );
        assert_eq!(
            fs::read(install.join("GameConfigs/README.md")).unwrap(),
            b"packaged configs"
        );
        let error_file = install.join(".brawlback-update-error.txt");
        assert!(
            !error_file.exists(),
            "updater reported an error: {}",
            fs::read_to_string(&error_file).unwrap_or_default()
        );
        assert!(!archive.exists(), "successful update must delete its downloaded archive");
    }
    #[cfg(target_os = "linux")]
    #[test]
    fn portable_update_replaces_endpoints_and_keeps_player_files() {
        use zip::{write::SimpleFileOptions, ZipWriter};
        let temp = tempfile::tempdir().unwrap();
        let install = temp.path().join("Brawlback Client");
        let archive = temp.path().join("update.zip");
        let mut zip = ZipWriter::new(File::create(&archive).unwrap());
        let mut add = |name: &str, bytes: &[u8]| {
            zip.start_file(
                format!("Brawlback Client/{name}"),
                SimpleFileOptions::default().unix_permissions(0o755),
            )
            .unwrap();
            zip.write_all(bytes).unwrap();
        };
        let (app, dolphin) = ("Brawlback.AppImage", "Dolphin/Dolphin.AppImage");
        add(app, b"\x7fELF\x02\x01\x01\0AI\x02\0");
        let metadata = serde_json::json!({
            "version": "2.0.0", "platform": "linux", "architecture": "x86_64"
        });
        add(".brawlback-release.json", metadata.to_string().as_bytes());
        add(dolphin, b"new dolphin");
        let launcher = "Dolphin/User/Launcher/Project+ Netplay Launcher.dol";
        let config = "Dolphin/User/Config/Dolphin.ini";
        add(launcher, b"new launcher");
        add(config, b"defaults");
        add("GameConfigs/vbrawl/game.json", b"new config");
        zip.finish().unwrap();

        for (name, contents) in [
            (dolphin, "old dolphin"),
            (launcher, "old launcher"),
            (config, "player settings"),
            ("GameConfigs/vbrawl/vBrawl_V4.raw", "personal SD"),
            ("Dolphin/User/Wii/save", "save"),
        ] {
            let path = install.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, contents).unwrap();
        }
        let client = install.join(app);
        let update = Prepared {
            version: "2.0.0".into(),
            path: archive,
            size: 0,
            sha256: String::new(),
        };
        install_portable_zip(&update, &client).unwrap();
        assert!(client.exists());
        for (name, expected) in [
            (dolphin, "new dolphin"),
            (launcher, "new launcher"),
            (config, "player settings"),
            ("GameConfigs/vbrawl/vBrawl_V4.raw", "personal SD"),
            ("Dolphin/User/Wii/save", "save"),
        ] {
            assert_eq!(fs::read_to_string(install.join(name)).unwrap(), expected);
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn standalone_mac_app_installs_and_updates_its_runtime(
    ) -> Result<(), Box<dyn std::error::Error>> {
        use zip::{write::SimpleFileOptions, ZipWriter};

        fn write_zip(
            path: &Path,
            root: &str,
            files: &[(&str, &[u8])],
        ) -> zip::result::ZipResult<()> {
            let mut zip = ZipWriter::new(File::create(path)?);
            for (name, bytes) in files {
                zip.start_file(
                    format!("{root}/{name}"),
                    SimpleFileOptions::default().unix_permissions(0o755),
                )?;
                zip.write_all(bytes)?;
            }
            zip.finish()?;
            Ok(())
        }

        let temp = tempfile::tempdir()?;
        let app = temp.path().join("Brawlback.app");
        let archive = app.join("Contents/Resources/brawlback-runtime.zip");
        fs::create_dir_all(archive.parent().expect("runtime resource directory"))?;
        let launcher = "Dolphin/User/Launcher/Project+ Netplay Launcher.dol";
        let settings = "Dolphin/User/Config/Dolphin.ini";
        let sd = "GameConfigs/vbrawl/vBrawl_V4.raw";
        write_zip(
            &archive,
            "Runtime",
            &[
                ("Dolphin/Dolphin.app/Contents/MacOS/Dolphin", b"dolphin"),
                (
                    "Dolphin/Dolphin.app/Contents/Resources/Sys/default",
                    b"default",
                ),
                (launcher, b"shipped launcher"),
                (settings, b"defaults"),
                (sd, b"sd"),
            ],
        )?;
        let data = temp.path().join("Application Support");
        let runtime = prepare_mac_runtime(&archive, &data, None, "1.0.0")?;
        fs::write(runtime.join(settings), b"player settings")?;
        fs::write(runtime.join(launcher), b"old launcher")?;
        fs::write(runtime.join("GameConfigs/personal.raw"), b"personal SD")?;
        let missing = temp.path().join("missing.zip");
        assert_eq!(
            prepare_mac_runtime(&missing, &data, None, "1.0.0")?,
            runtime
        );
        assert!(prepare_mac_runtime(&missing, &data, None, "2.0.0").is_err());

        let payload = fs::read(&archive)?;
        let update = Prepared {
            version: "2.0.0".into(),
            path: temp.path().join("update.zip"),
            size: 0,
            sha256: String::new(),
        };
        let plist = br#"<plist version="1.0"><dict>
            <key>CFBundleIdentifier</key><string>gg.brawlback.client</string>
            <key>CFBundleShortVersionString</key><string>2.0.0</string>
            </dict></plist>"#;
        write_zip(
            &update.path,
            "Brawlback Client",
            &[
                (
                    ".brawlback-release.json",
                    br#"{"version":"2.0.0","platform":"macos","architecture":"universal"}"#,
                ),
                ("Brawlback.app/Contents/Info.plist", plist),
                ("Brawlback.app/Contents/MacOS/brawlback-client", b"client"),
                (
                    "Brawlback.app/Contents/Resources/brawlback-runtime.zip",
                    &payload,
                ),
            ],
        )?;
        install_portable_zip(&update, &app)?;
        fs::rename(&runtime, data.join("Runtime.previous"))?;
        assert_eq!(
            prepare_mac_runtime(&archive, &data, None, "2.0.0")?,
            runtime
        );
        assert_eq!(fs::read(runtime.join(settings))?, b"player settings");
        assert_eq!(fs::read(runtime.join(launcher))?, b"shipped launcher");
        assert_eq!(
            fs::read(runtime.join("GameConfigs/personal.raw"))?,
            b"personal SD"
        );
        assert!(!temp.path().join("Dolphin").exists());
        let migrated = prepare_mac_runtime(
            &archive,
            &temp.path().join("Migrated"),
            Some(&runtime),
            "2.0.0",
        )?;
        assert_eq!(fs::read(migrated.join(settings))?, b"player settings");
        fs::write(migrated.join(settings), b"edited after import")?;
        assert_eq!(fs::read(runtime.join(settings))?, b"player settings");
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn failed_portable_activation_restores_every_replaced_component() {
        let temp = tempfile::tempdir().unwrap();
        let work = tempfile::tempdir_in(temp.path()).unwrap();
        let staged = work.path().join("new");
        let existing = temp.path().join("old");
        let second = temp.path().join("second");
        fs::write(&staged, "new").unwrap();
        fs::write(&existing, "old").unwrap();
        fs::write(&second, "original").unwrap();
        let missing = work.path().join("missing");
        assert!(activate_package(
            work,
            &[(staged, existing.clone()), (missing, second.clone())]
        )
        .is_err());
        assert_eq!(fs::read_to_string(existing).unwrap(), "old");
        assert_eq!(fs::read_to_string(second).unwrap(), "original");
    }
    #[cfg(target_os = "linux")]
    #[test]
    fn rejects_non_appimage_downloads_before_replacement() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("image");
        fs::write(&path, b"not an appimage file").unwrap();
        assert!(validate_appimage(&path).is_err());
        fs::write(&path, b"\x7fELF\x02\x01\x01\0AI\x02\0").unwrap();
        validate_appimage(&path).unwrap();
    }
}
