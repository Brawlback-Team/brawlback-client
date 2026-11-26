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
#[cfg(target_os = "macos")]
const MAX_EXPANDED_PACKAGE: u64 = 4 * MAX_PACKAGE;

#[cfg(target_os = "macos")]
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

#[cfg(target_os = "macos")]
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
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PackageKind {
    Standard,
    WindowsPortableZip,
}

#[derive(Clone, Debug)]
pub(super) struct Prepared {
    pub version: String,
    pub path: PathBuf,
    pub size: u64,
    pub sha256: String,
    pub kind: PackageKind,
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

pub(super) fn package_name(version: &str, os: &str, arch: &str) -> Result<String, String> {
    if arch != "x86_64" {
        return Err(format!("Launcher updates do not support {arch}"));
    }
    let suffix = match os {
        "windows" => "exe",
        "linux" => "AppImage",
        "macos" => "zip",
        _ => return Err(format!("Unsupported update platform: {os}")),
    };
    Ok(format!("Brawlback-{version}-{os}-{arch}.{suffix}"))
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
#[cfg(unix)]
pub(super) fn replace_file(source: &Path, destination: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    let parent = destination
        .parent()
        .ok_or("Missing installation directory")?;
    let work = tempfile::Builder::new()
        .prefix(".brawlback-update-")
        .tempdir_in(parent)
        .map_err(|e| format!("The installation directory is not writable: {e}"))?;
    let staged = work.path().join("new.AppImage");
    fs::copy(source, &staged).map_err(|e| e.to_string())?;
    fs::set_permissions(&staged, fs::Permissions::from_mode(0o755)).map_err(|e| e.to_string())?;
    File::open(&staged)
        .and_then(|f| f.sync_all())
        .map_err(|e| e.to_string())?;
    // Never remove the current executable until the replacement is completely written.
    let backup = destination.with_extension("AppImage.previous");
    fs::copy(destination, &backup).map_err(|e| format!("Could not back up the launcher: {e}"))?;
    fs::rename(staged, destination)
        .map_err(|e| format!("Could not activate the launcher update: {e}"))
}

#[cfg(all(unix, any(target_os = "macos", test)))]
fn activate_bundle(staged: &Path, bundle: &Path, backup: &Path) -> Result<(), String> {
    if backup.exists() {
        return Err("A previous app update backup is still present".into());
    }
    fs::rename(bundle, backup).map_err(|e| format!("Could not back up the app: {e}"))?;
    if let Err(error) = fs::rename(staged, bundle) {
        fs::rename(backup, bundle).map_err(|restore| {
            format!(
                "Update failed: {error}; restore failed: {restore}. Previous app: {}",
                backup.display()
            )
        })?;
        return Err(format!("Could not activate the app update: {error}"));
    }
    Ok(())
}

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
$preservedUser = Join-Path $install ('.brawlback-update-user-' + $transaction)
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

function Copy-MissingTree {
  param([string]$Source, [string]$Destination)

  $sourceRoot = [System.IO.Path]::GetFullPath($Source).TrimEnd(
    [System.IO.Path]::DirectorySeparatorChar,
    [System.IO.Path]::AltDirectorySeparatorChar
  ) + [System.IO.Path]::DirectorySeparatorChar
  Get-ChildItem -LiteralPath $Source -Force -Recurse | ForEach-Object {
    $fullPath = [System.IO.Path]::GetFullPath($_.FullName)
    if (-not $fullPath.StartsWith($sourceRoot, [System.StringComparison]::OrdinalIgnoreCase)) {
      throw "GameConfigs entry is outside the source directory: $fullPath"
    }
    $relative = $fullPath.Substring($sourceRoot.Length)
    $target = Join-Path $Destination $relative
    if ($_.PSIsContainer) {
      New-Item -ItemType Directory -Path $target -Force | Out-Null
    } elseif (-not (Test-Path -LiteralPath $target)) {
      $parent = Split-Path -Parent $target
      New-Item -ItemType Directory -Path $parent -Force | Out-Null
      Copy-Item -LiteralPath $_.FullName -Destination $target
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

  if ((Test-Path -LiteralPath $backup) -or (Test-Path -LiteralPath $preservedUser)) {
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
      -not (Test-Path -LiteralPath (Join-Path $payload 'Dolphin\.brawlback-release.json') -PathType Leaf) -or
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
  $currentUser = Join-Path $currentDolphin 'user'
  try {
    if (Test-Path -LiteralPath $currentUser -PathType Container) {
      Move-DirectoryWithRetry -Source $currentUser -Destination $preservedUser
    }
    if (Test-Path -LiteralPath $targetExecutable -PathType Leaf) {
      Move-Item -LiteralPath $targetExecutable -Destination (Join-Path $backup $executableName)
    }
    if (Test-Path -LiteralPath $currentMarker -PathType Leaf) {
      Move-Item -LiteralPath $currentMarker -Destination (Join-Path $backup '.brawlback-release.json')
    }
    if (Test-Path -LiteralPath $currentDolphin) {
      Move-Item -LiteralPath $currentDolphin -Destination (Join-Path $backup 'Dolphin')
    }
    if (Test-Path -LiteralPath $currentGameConfigs) {
      Move-Item -LiteralPath $currentGameConfigs -Destination (Join-Path $backup 'GameConfigs')
    }

    Move-Item -LiteralPath (Join-Path $payload 'Dolphin') -Destination $currentDolphin
    Move-Item -LiteralPath (Join-Path $payload 'GameConfigs') -Destination $currentGameConfigs
    $previousGameConfigs = Join-Path $backup 'GameConfigs'
    if (Test-Path -LiteralPath $previousGameConfigs -PathType Container) {
      Copy-MissingTree -Source $previousGameConfigs -Destination $currentGameConfigs
    }
    # Earlier releases bundled vanilla Brawl under these folders. Carry over files the new
    # brawl folder lacks, such as a locally installed SD image, then delete the old folder.
    $brawlGameConfig = Join-Path $currentGameConfigs 'brawl'
    foreach ($retiredConfig in @('vbrawl', 'vbrawl-netplay-launcher', 'vbrawl-offline-launcher')) {
      $retiredPath = Join-Path $currentGameConfigs $retiredConfig
      if (Test-Path -LiteralPath $retiredPath) {
        if (Test-Path -LiteralPath $brawlGameConfig -PathType Container) {
          Copy-MissingTree -Source $retiredPath -Destination $brawlGameConfig
        }
        Remove-Item -LiteralPath $retiredPath -Recurse -Force
      }
    }
    # Earlier releases named the vanilla Brawl SD image vBrawl_V4.raw.
    $retiredSd = Join-Path $brawlGameConfig 'vBrawl_V4.raw'
    if (Test-Path -LiteralPath $retiredSd -PathType Leaf) {
      $brawlSd = Join-Path $brawlGameConfig 'Brawl_V4.raw'
      if (Test-Path -LiteralPath $brawlSd) {
        Remove-Item -LiteralPath $retiredSd -Force
      } else {
        Move-Item -LiteralPath $retiredSd -Destination $brawlSd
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
    if (Test-Path -LiteralPath $preservedUser -PathType Container) {
      $packagedUser = Join-Path $currentDolphin 'user'
      Remove-Item -LiteralPath $packagedUser -Recurse -Force -ErrorAction SilentlyContinue
      Move-Item -LiteralPath $preservedUser -Destination $packagedUser
    }
  } catch {
    if (Test-Path -LiteralPath (Join-Path $backup 'Dolphin')) {
      Remove-Item -LiteralPath $currentDolphin -Recurse -Force -ErrorAction SilentlyContinue
      Move-Item -LiteralPath (Join-Path $backup 'Dolphin') -Destination $currentDolphin
    }
    if (Test-Path -LiteralPath $preservedUser -PathType Container) {
      New-Item -ItemType Directory -Path $currentDolphin -Force | Out-Null
      Remove-Item -LiteralPath (Join-Path $currentDolphin 'user') -Recurse -Force -ErrorAction SilentlyContinue
      Move-Item -LiteralPath $preservedUser -Destination (Join-Path $currentDolphin 'user')
    }
    if (Test-Path -LiteralPath (Join-Path $backup 'GameConfigs')) {
      Remove-Item -LiteralPath $currentGameConfigs -Recurse -Force -ErrorAction SilentlyContinue
      Move-Item -LiteralPath (Join-Path $backup 'GameConfigs') -Destination $currentGameConfigs
    }
    if (Test-Path -LiteralPath (Join-Path $backup $executableName)) {
      Remove-Item -LiteralPath $targetExecutable -Force -ErrorAction SilentlyContinue
      Move-Item -LiteralPath (Join-Path $backup $executableName) -Destination $targetExecutable
    }
    Remove-Item -LiteralPath $currentMarker -Force -ErrorAction SilentlyContinue
    if (Test-Path -LiteralPath (Join-Path $backup '.brawlback-release.json')) {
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

pub(super) fn install(package: &Prepared, restart: bool) -> Result<(), String> {
    verify(package)?;
    #[cfg(target_os = "linux")]
    {
        let _ = restart;
        validate_appimage(&package.path)?;
        let image = std::env::var_os("APPIMAGE").map(PathBuf::from).ok_or("Automatic installation requires running the installed AppImage. Development builds can only check and download updates.")?;
        let image = image.canonicalize().map_err(|e| e.to_string())?;
        replace_file(&package.path, &image)
    }
    #[cfg(target_os = "windows")]
    {
        if package.kind == PackageKind::WindowsPortableZip {
            return install_windows_portable_zip(package, restart);
        }
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOW};
        let wide = |s: &std::ffi::OsStr| s.encode_wide().chain(Some(0)).collect::<Vec<u16>>();
        let file = wide(package.path.as_os_str());
        let args = wide(std::ffi::OsStr::new(if restart {
            "/P /UPDATE /R"
        } else {
            "/P /UPDATE"
        }));
        let verb = wide(std::ffi::OsStr::new("open"));
        let result = unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                verb.as_ptr(),
                file.as_ptr(),
                args.as_ptr(),
                std::ptr::null(),
                SW_SHOW,
            )
        };
        if result as isize <= 32 {
            return Err(format!(
                "Could not start the update installer (Windows error {})",
                result as isize
            ));
        }
        Ok(())
    }
    #[cfg(target_os = "macos")]
    {
        let _ = restart;
        let executable = std::env::current_exe().map_err(|e| e.to_string())?;
        let bundle = executable
            .ancestors()
            .find(|p| p.extension().is_some_and(|e| e == "app"))
            .ok_or("Automatic installation requires an installed Brawlback.app")?;
        let parent = bundle
            .parent()
            .ok_or("Missing app installation directory")?;
        let work = tempfile::Builder::new()
            .prefix(".brawlback-update-")
            .tempdir_in(parent)
            .map_err(|e| format!("The application directory is not writable: {e}"))?;
        extract_package(&package.path, work.path(), "Brawlback.app")?;
        let staged = work.path().join("Brawlback.app");
        let new_executable = staged
            .join("Contents/MacOS")
            .join(executable.file_name().ok_or("Missing executable name")?);
        if !new_executable.is_file() || !staged.join("Contents/Info.plist").is_file() {
            return Err("The update does not contain a complete Brawlback.app".into());
        }
        let backup = parent.join(format!(".Brawlback-previous-{}", std::process::id()));
        let plist = staged.join("Contents/Info.plist");
        for (key, expected) in [
            ("CFBundleIdentifier", "gg.brawlback.client"),
            ("CFBundleShortVersionString", package.version.as_str()),
        ] {
            let output = std::process::Command::new("/usr/libexec/PlistBuddy")
                .args(["-c", &format!("Print :{key}")])
                .arg(&plist)
                .output()
                .map_err(|e| e.to_string())?;
            if !output.status.success()
                || String::from_utf8_lossy(&output.stdout).trim() != expected
            {
                return Err(format!("The app update has an unexpected {key}"));
            }
        }
        activate_bundle(&staged, bundle, &backup)?;
        Ok(())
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
            ("windows", ".exe"),
            ("linux", ".AppImage"),
            ("macos", ".zip"),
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
            kind: PackageKind::Standard,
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
    #[cfg(unix)]
    #[test]
    fn file_replacement_preserves_backup_and_preparation_failure_leaves_current_intact() {
        let temp = tempfile::tempdir().unwrap();
        let current = temp.path().join("Brawlback.AppImage");
        let source = temp.path().join("download");
        fs::write(&current, "old").unwrap();
        assert!(replace_file(&source, &current).is_err());
        assert_eq!(fs::read(&current).unwrap(), b"old");
        fs::write(&source, "new").unwrap();
        replace_file(&source, &current).unwrap();
        assert_eq!(fs::read(&current).unwrap(), b"new");
        assert_eq!(
            fs::read(current.with_extension("AppImage.previous")).unwrap(),
            b"old"
        );
    }
    #[cfg(unix)]
    #[test]
    fn bundle_activation_rolls_back_on_failure_and_retains_previous_bundle_on_success() {
        let temp = tempfile::tempdir().unwrap();
        let current = temp.path().join("Brawlback.app");
        let staged = temp.path().join("new.app");
        let backup = temp.path().join("previous.app");
        fs::create_dir(&current).unwrap();
        fs::write(current.join("file"), "old").unwrap();
        assert!(activate_bundle(&staged, &current, &backup).is_err());
        assert_eq!(fs::read(current.join("file")).unwrap(), b"old");
        assert!(!backup.exists());
        fs::create_dir(&staged).unwrap();
        fs::write(staged.join("file"), "new").unwrap();
        activate_bundle(&staged, &current, &backup).unwrap();
        assert_eq!(fs::read(current.join("file")).unwrap(), b"new");
        assert_eq!(fs::read(backup.join("file")).unwrap(), b"old");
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
