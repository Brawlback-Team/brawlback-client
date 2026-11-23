//! First-run Dolphin installation from the complete Brawlback client release. Initial downloads
//! require consent; later startups follow the client release and retain a working installation on
//! failure. The VPS package is a fallback, not a second release channel.
use reqwest::blocking::Client;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    fs::{self, File, OpenOptions},
    io::{Read, Seek, SeekFrom, Write},
    path::{Component, Path, PathBuf},
    process::{Command, Stdio},
    sync::{Mutex, OnceLock},
    thread,
    time::{Duration, Instant, SystemTime},
};
use tauri::{Emitter, Manager};

const REPOSITORY: &str = "Brawlback-Team/brawlback-client";
const MAX_PACKAGE: u64 = 2 * 1024 * 1024 * 1024;
const MAX_EXPANDED: u64 = 4 * MAX_PACKAGE;
static ROOT: OnceLock<PathBuf> = OnceLock::new();

#[derive(Clone, Copy, Debug, PartialEq)]
enum Platform {
    Windows,
    Linux,
    Mac,
}

impl Platform {
    fn current() -> Result<Self, String> {
        match std::env::consts::OS {
            "windows" => Ok(Self::Windows),
            "linux" => Ok(Self::Linux),
            "macos" => Ok(Self::Mac),
            os => Err(format!("Dolphin setup is not available for {os}")),
        }
    }
    fn label(self) -> &'static str {
        match self {
            Self::Windows => "Windows",
            Self::Linux => "Linux",
            Self::Mac => "macOS",
        }
    }
    fn release_name(self) -> &'static str {
        match self {
            Self::Windows => "windows",
            Self::Linux => "linux",
            Self::Mac => "macos",
        }
    }
    fn executable(self) -> &'static str {
        match self {
            Self::Windows => "Dolphin.exe",
            Self::Linux => "Dolphin.AppImage",
            Self::Mac => "Dolphin.app/Contents/MacOS/Dolphin",
        }
    }
    fn application(self) -> &'static str {
        if self == Self::Mac {
            "Dolphin.app"
        } else {
            self.executable()
        }
    }
    fn picker_options(self) -> PickerOptions {
        PickerOptions {
            title: format!("Select the Brawlback Dolphin {} release ZIP", self.label()),
            filters: vec![PickerFilter {
                name: "Dolphin release ZIP",
                extensions: vec!["zip"],
            }],
        }
    }
}

#[derive(Serialize)]
pub struct PickerOptions {
    title: String,
    filters: Vec<PickerFilter>,
}

#[derive(Serialize)]
struct PickerFilter {
    name: &'static str,
    extensions: Vec<&'static str>,
}

#[tauri::command]
pub fn dolphin_picker_options() -> Result<PickerOptions, String> {
    Ok(Platform::current()?.picker_options())
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    phase: &'static str,
    downloaded: u64,
    total: u64,
}

fn report(progress: &impl Fn(Progress), phase: &'static str) {
    progress(Progress {
        phase,
        downloaded: 0,
        total: 0,
    });
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    id: u64,
    name: String,
    size: u64,
    digest: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct Installed {
    tag: String,
    #[serde(default)]
    asset_id: u64,
    #[serde(default)]
    sha256: String,
    #[serde(default)]
    from_local_archive: bool,
    #[serde(default)]
    pinned: Option<bool>,
}

impl Installed {
    fn is_pinned(&self) -> bool {
        // Existing manually imported ZIPs should stay selected after a launcher upgrade.
        self.pinned.unwrap_or(self.from_local_archive)
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Initial,
    Update,
    LatestStable,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SetupStatus {
    ready: bool,
    version: Option<String>,
    problem: Option<String>,
    update_mode: &'static str,
    application_path: PathBuf,
    user_directory: PathBuf,
}

struct Paths {
    executable: PathBuf,
    user: PathBuf,
    launchers: PathBuf,
}

fn package_user_dir(package: &Path) -> PathBuf {
    let upper = package.join("User");
    if upper.is_dir() {
        return upper;
    }
    let lower = package.join("user");
    if lower.is_dir() {
        return lower;
    }
    upper
}

fn paths_at(root: &Path, platform: Platform) -> Result<Paths, String> {
    let package = root.join("install");
    Ok(Paths {
        executable: package.join(platform.executable()),
        user: root.join("User"),
        launchers: package_user_dir(&package).join("Launcher"),
    })
}

fn paths() -> Result<Paths, String> {
    let platform = Platform::current()?;
    match ROOT.get() {
        Some(root) => paths_at(root, platform),
        None => {
            let package = super::executable_directory()?.join("Dolphin");
            let user = package_user_dir(&package);
            Ok(Paths {
                executable: package.join(platform.executable()),
                launchers: user.join("Launcher"),
                user,
            })
        }
    }
}

fn status_at(root: &Path, platform: Platform) -> SetupStatus {
    let mut status = SetupStatus {
        ready: installed(root, platform),
        version: None,
        problem: None,
        update_mode: if read_record(root).is_some_and(|record| record.is_pinned()) {
            "manual"
        } else {
            "latest"
        },
        application_path: root.join("install").join(platform.application()),
        user_directory: root.join("User"),
    };
    let executable = root.join("install").join(platform.executable());
    if status.ready {
        // Do not inspect an executable while another client replaces it.
        let result = runtime_lock(root)
            .map_err(|e| e.to_string())
            .and_then(|lock| {
                lock.try_lock_shared().map_err(|_| {
                    "Dolphin setup is in progress in another client. Try again shortly.".to_string()
                })?;
                cached_version(&executable, &status.user_directory, platform)
            });
        match result {
            Ok(version) => status.version = version,
            Err(error) => {
                status.ready = false;
                status.problem = Some(error);
            }
        }
    } else if read_record(root).is_some() {
        status.problem = Some(if !executable.is_file() {
            format!(
                "Dolphin could not be found at {}. Set it up again to continue.",
                status.application_path.display()
            )
        } else {
            "Dolphin's installation is incomplete. Set it up again to continue.".into()
        });
    }
    status
}

fn has_bundled_dolphin_at(directory: &Path, platform: Platform) -> bool {
    validate_package(&directory.join("Dolphin"), platform).is_ok()
}

pub fn initialize(app: &tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    // Local multiplayer test clients and portable installs keep their own Dolphin beside the executable.
    let is_test_player = super::test_player_number_from_args(std::env::args()).is_some();
    let has_bundled = Platform::current()
        .ok()
        .zip(super::executable_directory().ok())
        .is_some_and(|(platform, dir)| has_bundled_dolphin_at(&dir, platform));
    if !is_test_player && !has_bundled {
        ROOT.set(app.path().app_local_data_dir()?.join("Dolphin"))
            .map_err(|_| "Dolphin setup was already initialized")?;
    }
    Ok(())
}

pub fn executable() -> Result<PathBuf, String> {
    let path = paths()?.executable;
    if !path.is_file() {
        return Err("Download Dolphin before continuing".into());
    }
    Ok(path)
}

pub fn user_directory() -> Result<PathBuf, String> {
    Ok(paths()?.user)
}

#[tauri::command]
pub fn open_dolphin_user_directory() -> Result<(), String> {
    let directory = user_directory()?;
    if !directory.is_dir() {
        return Err(format!(
            "Dolphin's user folder could not be found at {}",
            directory.display()
        ));
    }
    let opener = match Platform::current()? {
        Platform::Windows => "explorer.exe",
        Platform::Mac => "open",
        Platform::Linux => "xdg-open",
    };
    let mut child = Command::new(opener)
        .arg(&directory)
        .env_remove("BRAWLBACK_DOLPHIN_GITHUB_TOKEN")
        .env_remove("BRAWLBACK_CLIENT_GITHUB_TOKEN")
        .spawn()
        .map_err(|error| format!("Could not open Dolphin's user folder: {error}"))?;
    // Some file managers stay open; reap the launcher without making the UI wait for its window.
    thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

pub fn launcher_directory() -> Result<PathBuf, String> {
    Ok(paths()?.launchers)
}

// Keep a shared filesystem lock for each child's lifetime. A second client cannot replace the
// package while the GUI, a game, a replay, or a metadata scan is using it.
pub struct DolphinCommand {
    inner: Command,
    root: Option<PathBuf>,
}
pub struct DolphinChild {
    inner: std::process::Child,
    _lock: Option<LockFile>,
}
// Explicitly unlock on drop: a concurrently spawned process can briefly inherit the file
// descriptor before exec closes it. Closing our descriptor alone can leave that lock held.
pub struct LockFile(File);
impl std::ops::Deref for LockFile {
    type Target = File;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}
impl Drop for LockFile {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}
impl std::ops::Deref for DolphinChild {
    type Target = std::process::Child;
    fn deref(&self) -> &Self::Target {
        &self.inner
    }
}
impl std::ops::DerefMut for DolphinChild {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.inner
    }
}
impl DolphinCommand {
    pub fn arg(&mut self, arg: impl AsRef<std::ffi::OsStr>) -> &mut Self {
        self.inner.arg(arg);
        self
    }
    pub fn spawn(&mut self) -> std::io::Result<DolphinChild> {
        let lock = self
            .root
            .as_ref()
            .map(|root| {
                let file = runtime_lock(root)?;
                file.try_lock_shared().map_err(|_| {
                    std::io::Error::other("Dolphin is being updated; try again shortly")
                })?;
                Ok::<_, std::io::Error>(file)
            })
            .transpose()?;
        Ok(DolphinChild {
            inner: self.inner.spawn()?,
            _lock: lock,
        })
    }
    pub fn status(&mut self) -> std::io::Result<std::process::ExitStatus> {
        self.spawn()?.wait()
    }
}
fn runtime_lock(root: &Path) -> std::io::Result<LockFile> {
    fs::create_dir_all(root)?;
    OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(root.join("running.lock"))
        .map(LockFile)
}
fn idle_at(root: &Path) -> Result<LockFile, String> {
    let file = runtime_lock(root).map_err(|e| e.to_string())?;
    file.try_lock()
        .map_err(|_| "Dolphin is running. Its update will be retried on the next startup.")?;
    Ok(file)
}
pub fn idle_guard() -> Result<Option<LockFile>, String> {
    ROOT.get().map(|root| idle_at(root)).transpose()
}

pub fn command(executable: &Path) -> Result<DolphinCommand, String> {
    Ok(DolphinCommand {
        inner: command_with_user(executable, &user_directory()?, Platform::current()?),
        root: ROOT.get().cloned(),
    })
}

fn command_with_user(executable: &Path, user: &Path, platform: Platform) -> Command {
    let mut command = Command::new(executable);
    command
        .arg("--user")
        .arg(user)
        .env_remove("BRAWLBACK_DOLPHIN_GITHUB_TOKEN")
        .env_remove("BRAWLBACK_CLIENT_GITHUB_TOKEN");
    if platform == Platform::Linux {
        command.env("APPIMAGE_EXTRACT_AND_RUN", "1");
    }
    command
}

#[tauri::command]
pub async fn dolphin_setup_status() -> Result<SetupStatus, String> {
    tauri::async_runtime::spawn_blocking(setup_status)
        .await
        .map_err(|e| e.to_string())?
}

fn setup_status() -> Result<SetupStatus, String> {
    let platform = Platform::current()?;
    match ROOT.get() {
        Some(root) => Ok(status_at(root, platform)),
        None => Ok(SetupStatus {
            ready: executable().is_ok(),
            version: executable().ok().and_then(|path| {
                cached_version(&path, &user_directory().ok()?, platform)
                    .ok()
                    .flatten()
            }),
            problem: None,
            update_mode: "portable",
            application_path: super::executable_directory()?
                .join("Dolphin")
                .join(platform.application()),
            user_directory: user_directory()?,
        }),
    }
}

#[tauri::command]
pub async fn install_dolphin_archive(
    app: tauri::AppHandle,
    path: String,
) -> Result<SetupStatus, String> {
    let root = ROOT
        .get()
        .ok_or("Local test clients use their portable Dolphin installation")?
        .clone();
    tauri::async_runtime::spawn_blocking(move || {
        let platform = Platform::current()?;
        install_from_archive(&root, Path::new(&path), platform, &|progress| {
            let _ = app.emit("dolphin-setup-progress", progress);
        })?;
        Ok(status_at(&root, platform))
    })
    .await
    .map_err(|e| format!("Dolphin setup task failed: {e}"))?
}

#[tauri::command]
pub async fn dolphin_download_available(server_url: Option<String>) -> Result<bool, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let platform = Platform::current()?;
        let effective_server = server_url
            .filter(|value| !value.trim().is_empty())
            .or_else(super::configured_server_url);
        let client = Client::builder()
            .user_agent("Brawlback-Dolphin-Setup")
            .https_only(true)
            .connect_timeout(Duration::from_secs(15))
            .timeout(Duration::from_secs(30))
            .build()
            .map_err(|e| e.to_string())?;
        Ok(resolve_remote_dolphin(
            &client,
            platform,
            std::env::consts::ARCH,
            effective_server.as_deref(),
        )
        .is_some())
    })
    .await
    .map_err(|e| format!("Dolphin release check failed: {e}"))?
}

#[tauri::command]
pub async fn install_dolphin(
    app: tauri::AppHandle,
    server_url: Option<String>,
) -> Result<(), String> {
    let root = ROOT
        .get()
        .ok_or("Local test clients need a portable Dolphin installation")?
        .clone();
    let effective_server = server_url
        .filter(|value| !value.trim().is_empty())
        .or_else(super::configured_server_url);
    tauri::async_runtime::spawn_blocking(move || {
        install_mode_with_server(
            &root,
            Platform::current()?,
            std::env::consts::ARCH,
            Mode::LatestStable,
            effective_server.as_deref(),
            &|progress| {
                let _ = app.emit("dolphin-setup-progress", progress);
            },
        )
    })
    .await
    .map_err(|e| format!("Dolphin setup task failed: {e}"))?
}

#[tauri::command]
pub async fn update_dolphin(
    app: tauri::AppHandle,
    use_latest: Option<bool>,
    server_url: Option<String>,
) -> Result<Option<String>, String> {
    let Some(root) = ROOT.get().cloned() else {
        return Ok(None);
    };
    let effective_server = server_url
        .filter(|value| !value.trim().is_empty())
        .or_else(super::configured_server_url);
    tauri::async_runtime::spawn_blocking(move || {
        let platform = Platform::current()?;
        if !installed(&root, platform) {
            return Err("Dolphin needs first-time setup".into());
        }
        let result = install_mode_with_server(
            &root,
            platform,
            std::env::consts::ARCH,
            if use_latest.unwrap_or(false) {
                Mode::LatestStable
            } else {
                Mode::Update
            },
            effective_server.as_deref(),
            &|progress| {
                let _ = app.emit("dolphin-setup-progress", progress);
            },
        );
        update_result(result, installed(&root, platform))
    })
    .await
    .map_err(|e| format!("Dolphin update task failed: {e}"))?
}

fn update_result(result: Result<(), String>, usable: bool) -> Result<Option<String>, String> {
    match result {
        Ok(()) => Ok(None),
        Err(error) if usable => Ok(Some(format!("Using your installed Dolphin. {error}"))),
        Err(error) => Err(error),
    }
}

fn matches_release_identity(root: &Path, tag: &str, asset_id: u64, digest: &str) -> bool {
    read_record(root).is_some_and(|record| {
        record.sha256 == digest
            && (record.from_local_archive || (record.tag == tag && record.asset_id == asset_id))
    })
}

#[cfg(test)]
fn matches_release(root: &Path, release: &Release, asset: &Asset, digest: &str) -> bool {
    matches_release_identity(root, &release.tag_name, asset.id, digest)
}

fn read_record(root: &Path) -> Option<Installed> {
    fs::read(root.join("install/.brawlback-install.json"))
        .ok()
        .and_then(|data| serde_json::from_slice(&data).ok())
}

fn resume_latest(root: &Path) -> Result<(), String> {
    let mut record = read_record(root).ok_or("Dolphin's installation record is missing")?;
    record.pinned = Some(false);
    let mut file =
        tempfile::NamedTempFile::new_in(root.join("install")).map_err(|e| e.to_string())?;
    serde_json::to_writer(&mut file, &record).map_err(|e| e.to_string())?;
    file.as_file().sync_all().map_err(|e| e.to_string())?;
    file.persist(root.join("install/.brawlback-install.json"))
        .map_err(|e| e.to_string())?;
    Ok(())
}

fn installed(root: &Path, platform: Platform) -> bool {
    fs::read(root.join("install/.brawlback-install.json"))
        .ok()
        .and_then(|data| serde_json::from_slice::<Installed>(&data).ok())
        .is_some()
        && validate_package(&root.join("install"), platform).is_ok()
        && root
            .join("User/Launcher/Project+ Netplay Launcher.dol")
            .is_file()
}

fn select_asset<'a>(
    release: &'a Release,
    platform: Platform,
    arch: &str,
) -> Result<&'a Asset, String> {
    if release.draft || release.prerelease {
        return Err("A published stable Brawlback release is required".into());
    }
    let version = semver::Version::parse(
        release
            .tag_name
            .strip_prefix('v')
            .unwrap_or(&release.tag_name),
    )
    .map_err(|_| "The Brawlback release tag is not a stable version")?;
    if !version.pre.is_empty() || !version.build.is_empty() {
        return Err("A published stable Brawlback release is required".into());
    }
    // Current macOS distributions are Intel builds and run on Apple Silicon through Rosetta.
    let package_arch = if platform == Platform::Mac && arch == "aarch64" {
        "x86_64"
    } else {
        arch
    };
    if package_arch != "x86_64" {
        return Err(format!("No complete Brawlback package supports {arch}"));
    }
    let name = format!(
        "Brawlback-{version}-{}-{package_arch}-complete.zip",
        platform.release_name()
    );
    let matches: Vec<_> = release
        .assets
        .iter()
        .filter(|asset| asset.name == name)
        .collect();
    if matches.len() != 1 {
        return Err(format!(
            "The latest Brawlback release has no complete {} {arch} package",
            platform.label()
        ));
    }
    let asset = matches[0];
    if asset.size == 0 || asset.size > MAX_PACKAGE {
        return Err("Invalid Dolphin package size".into());
    }
    Ok(asset)
}

fn request(client: &Client, path: &str) -> reqwest::blocking::RequestBuilder {
    // Construct API URLs here; never send the optional private-repository token to arbitrary URLs.
    let request = client.get(format!("https://api.github.com/repos/{REPOSITORY}/{path}"));
    match std::env::var("BRAWLBACK_CLIENT_GITHUB_TOKEN")
        .ok()
        .filter(|value| !value.trim().is_empty())
    {
        Some(token) => request.bearer_auth(token),
        None => request,
    }
}

fn checksum(client: &Client, release: &Release, asset: &Asset) -> Result<String, String> {
    let value = if let Some(digest) = &asset.digest {
        digest
            .strip_prefix("sha256:")
            .ok_or("Unsupported Dolphin package checksum")?
            .to_string()
    } else {
        let name = "SHA256SUMS";
        let sidecar = release
            .assets
            .iter()
            .find(|a| a.name == name)
            .ok_or("Brawlback release checksums are missing")?;
        if sidecar.size == 0 || sidecar.size > 64 * 1024 {
            return Err("Invalid Brawlback checksum file".into());
        }
        let response = request(client, &format!("releases/assets/{}", sidecar.id))
            .header("Accept", "application/octet-stream")
            .timeout(Duration::from_secs(30))
            .send()
            .and_then(reqwest::blocking::Response::error_for_status)
            .map_err(|e| e.to_string())?;
        let mut text = String::new();
        response
            .take(64 * 1024 + 1)
            .read_to_string(&mut text)
            .map_err(|e| e.to_string())?;
        if text.len() > 64 * 1024 {
            return Err("Invalid Brawlback checksum file".into());
        }
        let matches: Vec<_> = text
            .lines()
            .filter_map(|line| {
                let (digest, file) = line.split_once(char::is_whitespace)?;
                (file.trim().trim_start_matches('*') == asset.name).then_some(digest)
            })
            .collect();
        if matches.len() != 1 {
            return Err("The checksum does not identify the complete Brawlback package".into());
        }
        matches[0].to_string()
    };
    if value.len() != 64 || !value.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("Invalid Dolphin SHA-256 checksum".into());
    }
    Ok(value.to_ascii_lowercase())
}

fn save_download(
    mut input: impl Read,
    output: &Path,
    size: u64,
    digest: &str,
    progress: &impl Fn(Progress),
) -> Result<(), String> {
    let mut file = File::create(output).map_err(|e| e.to_string())?;
    let mut hash = Sha256::new();
    let mut downloaded = 0;
    let mut buffer = [0; 64 * 1024];
    let mut last = Instant::now() - Duration::from_secs(1);
    loop {
        let count = input
            .read(&mut buffer)
            .map_err(|e| format!("Dolphin download interrupted: {e}"))?;
        if count == 0 {
            break;
        }
        downloaded += count as u64;
        if downloaded > size {
            return Err("Dolphin download exceeded its expected size".into());
        }
        file.write_all(&buffer[..count])
            .map_err(|e| e.to_string())?;
        hash.update(&buffer[..count]);
        if last.elapsed() >= Duration::from_millis(100) || downloaded == size {
            progress(Progress {
                phase: "downloading",
                downloaded,
                total: size,
            });
            last = Instant::now();
        }
    }
    if downloaded != size || format!("{:x}", hash.finalize()) != digest {
        return Err("Dolphin download failed its size or checksum check. Please try again.".into());
    }
    file.sync_all().map_err(|e| e.to_string())
}

#[cfg(test)]
fn install(
    root: &Path,
    platform: Platform,
    arch: &str,
    progress: &impl Fn(Progress),
) -> Result<(), String> {
    install_mode(root, platform, arch, Mode::Initial, progress)
}

fn setup_lock(root: &Path) -> Result<LockFile, String> {
    fs::create_dir_all(root).map_err(|e| e.to_string())?;
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(root.join("setup.lock"))
        .map(LockFile)
        .map_err(|e| e.to_string())?;
    lock.try_lock().map_err(|_| {
        "Dolphin setup is running in another client. Wait for it to finish, then retry."
    })?;
    Ok(lock)
}

enum RemoteDolphin {
    GitHub {
        tag: String,
        asset_id: u64,
        size: u64,
        sha256: String,
    },
    Vps(crate::vps_release::VpsRelease),
}

fn resolve_github_dolphin(
    client: &Client,
    platform: Platform,
    arch: &str,
) -> Option<RemoteDolphin> {
    let response = request(client, "releases/latest")
        .timeout(Duration::from_secs(30))
        .send()
        .ok()?;
    if !response.status().is_success() {
        return None;
    }
    let release: Release = response.json().ok()?;
    let asset = select_asset(&release, platform, arch).ok()?;
    let sha256 = checksum(client, &release, asset).ok()?;
    let asset_id = asset.id;
    let size = asset.size;
    Some(RemoteDolphin::GitHub {
        tag: release.tag_name,
        asset_id,
        size,
        sha256,
    })
}

fn resolve_remote_dolphin(
    client: &Client,
    platform: Platform,
    arch: &str,
    server_url: Option<&str>,
) -> Option<RemoteDolphin> {
    if let Some(github) = resolve_github_dolphin(client, platform, arch) {
        return Some(github);
    }
    // Windows falls back to the VPS latest release when GitHub CI/CD is unavailable.
    if platform == Platform::Windows && arch == "x86_64" {
        if let Some(url) = server_url.map(str::trim).filter(|value| !value.is_empty()) {
            if let Ok(Some(vps)) = crate::vps_release::fetch_latest_windows(url) {
                return Some(RemoteDolphin::Vps(vps));
            }
        }
    }
    None
}

fn matches_vps_release(root: &Path, digest: &str) -> bool {
    read_record(root).is_some_and(|record| record.sha256 == digest)
}

#[cfg(test)]
fn install_mode(
    root: &Path,
    platform: Platform,
    arch: &str,
    mode: Mode,
    progress: &impl Fn(Progress),
) -> Result<(), String> {
    install_mode_with_server(root, platform, arch, mode, None, progress)
}

fn install_mode_with_server(
    root: &Path,
    platform: Platform,
    arch: &str,
    mode: Mode,
    server_url: Option<&str>,
    progress: &impl Fn(Progress),
) -> Result<(), String> {
    with_install_work(root, |work| {
        if mode == Mode::Initial && installed(root, platform) {
            return Ok(());
        }
        if mode == Mode::Update && read_record(root).is_some_and(|record| record.is_pinned()) {
            return Ok(());
        }
        if mode != Mode::Update {
            report(progress, "resolving");
        }
        let client = Client::builder()
            .user_agent("Brawlback-Dolphin-Setup")
            .https_only(true)
            .connect_timeout(Duration::from_secs(15))
            .timeout(Duration::from_secs(1800))
            .build()
            .map_err(|e| e.to_string())?;
        let Some(remote) = resolve_remote_dolphin(&client, platform, arch, server_url) else {
            if mode == Mode::Update {
                return Ok(());
            }
            return Err(format!(
                "No Dolphin download is available for {} ({arch}) right now.",
                platform.label()
            ));
        };
        match remote {
            RemoteDolphin::GitHub {
                tag,
                asset_id,
                size,
                sha256,
            } => {
                let already_current = matches_release_identity(root, &tag, asset_id, &sha256);
                if installed(root, platform) && already_current && status_at(root, platform).ready {
                    if mode == Mode::LatestStable {
                        resume_latest(root)?;
                    }
                    return Ok(());
                }
                report(progress, "downloading");
                let response = request(&client, &format!("releases/assets/{asset_id}"))
                    .header("Accept", "application/octet-stream")
                    .send()
                    .and_then(reqwest::blocking::Response::error_for_status)
                    .map_err(|e| format!("Could not download Dolphin: {e}"))?;
                if response.content_length().is_some_and(|len| len != size) {
                    return Err("Dolphin download has an unexpected size".into());
                }
                let archive = work.join("Dolphin.zip");
                save_download(response, &archive, size, &sha256, progress)?;
                install_complete_archive(
                    root,
                    work,
                    &archive,
                    platform,
                    Installed {
                        tag,
                        asset_id,
                        sha256,
                        from_local_archive: false,
                        pinned: Some(false),
                    },
                    progress,
                )
            }
            RemoteDolphin::Vps(vps) => {
                if installed(root, platform)
                    && matches_vps_release(root, &vps.sha256)
                    && status_at(root, platform).ready
                {
                    if mode == Mode::LatestStable {
                        resume_latest(root)?;
                    }
                    return Ok(());
                }
                report(progress, "downloading");
                let parsed_url = reqwest::Url::parse(&vps.download_url)
                    .map_err(|e| format!("Invalid VPS download URL: {e}"))?;
                let vps_client =
                    crate::vps_release::client_for_url(&parsed_url, Duration::from_secs(1800))?;
                let response = vps_client
                    .get(parsed_url)
                    .send()
                    .and_then(reqwest::blocking::Response::error_for_status)
                    .map_err(|e| format!("Could not download Dolphin from VPS: {e}"))?;
                if response.content_length().is_some_and(|len| len != vps.size) {
                    return Err("Dolphin download has an unexpected size".into());
                }
                let archive = work.join("Brawlback-VPS.zip");
                save_download(response, &archive, vps.size, &vps.sha256, progress)?;
                install_vps_archive(
                    root,
                    work,
                    &archive,
                    platform,
                    Installed {
                        tag: format!("vps-{}", vps.version),
                        asset_id: 0,
                        sha256: vps.sha256,
                        from_local_archive: false,
                        pinned: Some(false),
                    },
                    progress,
                )
            }
        }
    })
}

// Both sources use this staging/recovery boundary, and the same installer below.
fn with_install_work(
    root: &Path,
    operation: impl FnOnce(&Path) -> Result<(), String>,
) -> Result<(), String> {
    let _setup = setup_lock(root)?;
    let work = root.join(".installing");
    if !root.join("install").exists() && work.join("previous").exists() {
        let _idle = idle_at(root)?;
        fs::rename(work.join("previous"), root.join("install")).map_err(|e| e.to_string())?;
    }
    if work.exists() {
        fs::remove_dir_all(&work).map_err(|e| e.to_string())?;
    }
    fs::create_dir_all(&work).map_err(|e| e.to_string())?;
    let result = operation(&work);
    // Keep the old installation for recovery if rollback failed.
    if root.join("install").exists() || !work.join("previous").exists() {
        let _ = fs::remove_dir_all(&work);
    }
    result
}

fn install_from_archive(
    root: &Path,
    archive: &Path,
    platform: Platform,
    progress: &impl Fn(Progress),
) -> Result<(), String> {
    if !archive
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"))
    {
        return Err("Select the Brawlback Dolphin release ZIP for your platform".into());
    }
    // Copy into private staging so the original ZIP can move or be deleted after installation.
    let mut input =
        File::open(archive).map_err(|e| format!("Could not open the Dolphin ZIP: {e}"))?;
    let metadata = input.metadata().map_err(|e| e.to_string())?;
    if !metadata.is_file() || metadata.len() == 0 || metadata.len() > MAX_PACKAGE {
        return Err("Invalid Dolphin ZIP size".into());
    }
    with_install_work(root, |work| {
        report(progress, "installing");
        let staged = work.join("Dolphin.zip");
        let mut output = File::create(&staged).map_err(|e| e.to_string())?;
        let mut hash = Sha256::new();
        let mut copied = 0;
        let mut buffer = [0; 64 * 1024];
        loop {
            let count = input.read(&mut buffer).map_err(|e| e.to_string())?;
            if count == 0 {
                break;
            }
            copied += count as u64;
            if copied > metadata.len() {
                return Err("The Dolphin ZIP changed while it was being read".into());
            }
            output
                .write_all(&buffer[..count])
                .map_err(|e| e.to_string())?;
            hash.update(&buffer[..count]);
        }
        if copied != metadata.len() {
            return Err("The Dolphin ZIP changed while it was being read".into());
        }
        output.sync_all().map_err(|e| e.to_string())?;
        drop(output);
        install_archive(
            root,
            work,
            &staged,
            platform,
            Installed {
                tag: "local archive".into(),
                asset_id: 0,
                sha256: format!("{:x}", hash.finalize()),
                from_local_archive: true,
                pinned: Some(true),
            },
            progress,
        )
    })
}

fn install_archive(
    root: &Path,
    work: &Path,
    archive: &Path,
    platform: Platform,
    record: Installed,
    progress: &impl Fn(Progress),
) -> Result<(), String> {
    report(progress, "installing");
    extract_zip(archive, &work.join("unpacked"))?;
    let package = work.join("unpacked/Dolphin");
    validate_package(&package, platform)?;
    let version = probe(&package, platform)?;
    let _idle = idle_at(root)?;
    activate_record(root, &package, platform, record)?;
    cache_version(&root.join("install").join(platform.executable()), version);
    Ok(())
}

fn install_vps_archive(
    root: &Path,
    work: &Path,
    archive: &Path,
    platform: Platform,
    record: Installed,
    progress: &impl Fn(Progress),
) -> Result<(), String> {
    report(progress, "installing");
    extract_vps_dolphin_zip(archive, &work.join("unpacked"))?;
    let package = work.join("unpacked/Dolphin");
    validate_package(&package, platform)?;
    let version = probe(&package, platform)?;
    let _idle = idle_at(root)?;
    activate_record(root, &package, platform, record)?;
    cache_version(&root.join("install").join(platform.executable()), version);
    Ok(())
}

fn install_complete_archive(
    root: &Path,
    work: &Path,
    archive: &Path,
    platform: Platform,
    record: Installed,
    progress: &impl Fn(Progress),
) -> Result<(), String> {
    report(progress, "installing");
    let unpacked = work.join("unpacked");
    extract_package(archive, &unpacked, "Brawlback Client")?;
    let package = unpacked.join("Brawlback Client/Dolphin");
    validate_package(&package, platform)?;
    let version = probe(&package, platform)?;
    let _idle = idle_at(root)?;
    activate_record(root, &package, platform, record)?;
    cache_version(&root.join("install").join(platform.executable()), version);
    Ok(())
}

fn validate_package(package: &Path, platform: Platform) -> Result<(), String> {
    if !package.join(platform.executable()).is_file() {
        return Err(format!(
            "The Dolphin package is missing {}",
            platform.executable()
        ));
    }
    let launcher = package_user_dir(package).join("Launcher/Project+ Netplay Launcher.dol");
    if !launcher.is_file() {
        return Err(
            "The Dolphin package is missing User/Launcher/Project+ Netplay Launcher.dol".into(),
        );
    }
    let sys = match platform {
        Platform::Windows => Some("Sys"),
        Platform::Mac => Some("Dolphin.app/Contents/Resources/Sys"),
        Platform::Linux => None,
    };
    if sys.is_some_and(|path| !package.join(path).is_dir()) {
        return Err("The Dolphin package is missing its system files".into());
    }
    Ok(())
}

#[cfg(test)]
fn activate(root: &Path, package: &Path, platform: Platform, tag: &str) -> Result<(), String> {
    activate_record(
        root,
        package,
        platform,
        Installed {
            tag: tag.into(),
            asset_id: 0,
            sha256: String::new(),
            from_local_archive: false,
            pinned: Some(false),
        },
    )
}
fn activate_record(
    root: &Path,
    package: &Path,
    platform: Platform,
    record: Installed,
) -> Result<(), String> {
    validate_package(package, platform)?;
    copy_missing(&package_user_dir(package), &root.join("User"))?;
    fs::write(
        package.join(".brawlback-install.json"),
        serde_json::to_vec(&record).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    let destination = root.join("install");
    let backup = root.join(".installing/previous");
    let had_previous = destination.exists();
    if had_previous {
        fs::rename(&destination, &backup).map_err(|e| e.to_string())?;
    }
    if let Err(error) = fs::rename(package, &destination) {
        if had_previous {
            let _ = fs::rename(&backup, &destination);
        }
        return Err(format!("Could not finish Dolphin setup: {error}"));
    }
    Ok(())
}

pub(crate) fn copy_missing(source: &Path, destination: &Path) -> Result<(), String> {
    if !source.is_dir() {
        return Ok(());
    }
    fs::create_dir_all(destination).map_err(|e| e.to_string())?;
    for entry in fs::read_dir(source).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let target = destination.join(entry.file_name());
        let kind = entry.file_type().map_err(|e| e.to_string())?;
        if kind.is_dir() {
            copy_missing(&entry.path(), &target)?;
        } else if kind.is_file() && !target.exists() {
            fs::copy(entry.path(), target).map_err(|e| e.to_string())?;
        } else if kind.is_symlink() {
            return Err("Unexpected link in Dolphin user defaults".into());
        }
    }
    Ok(())
}

fn probe(package: &Path, platform: Platform) -> Result<Option<String>, String> {
    let executable = package.join(platform.executable());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&executable, fs::Permissions::from_mode(0o755))
            .map_err(|e| e.to_string())?;
    }
    probe_executable(&executable, &package_user_dir(package), platform)
}

fn probe_executable(
    executable: &Path,
    user: &Path,
    platform: Platform,
) -> Result<Option<String>, String> {
    // Files avoid pipe-buffer deadlocks with noisy wrappers; only read a bounded amount.
    let mut output = tempfile::tempfile().map_err(|e| e.to_string())?;
    let mut command = command_with_user(executable, user, platform);
    command
        .arg("--version")
        .stdout(Stdio::from(output.try_clone().map_err(|e| e.to_string())?))
        .stderr(Stdio::from(output.try_clone().map_err(|e| e.to_string())?));
    // A concurrent fork can briefly retain a write handle to the just-extracted executable.
    let deadline = Instant::now() + Duration::from_secs(1);
    let child = loop {
        match command.spawn() {
            Ok(child) => break child,
            Err(error)
                if error.kind() == std::io::ErrorKind::ExecutableFileBusy
                    && Instant::now() < deadline =>
            {
                thread::sleep(Duration::from_millis(10))
            }
            Err(error) => return Err(format!("Dolphin could not start on this computer: {error}")),
        }
    };
    wait_for_setup_child(child, Duration::from_secs(30), "Dolphin's startup check")?;
    output.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    output
        .take(64 * 1024)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    Ok(parse_version(&String::from_utf8_lossy(&bytes)))
}

fn parse_version(output: &str) -> Option<String> {
    output.lines().find_map(|line| {
        let version = line
            .trim()
            .strip_prefix("Brawlback Dolphin ")
            .or_else(|| line.trim().strip_prefix("Dolphin "))?;
        let identifier = version
            .strip_prefix("DebugFast ")
            .or_else(|| version.strip_prefix("Debug "))
            .unwrap_or(version);
        let plausible = identifier.bytes().any(|b| b.is_ascii_digit())
            || (identifier.len() >= 7 && identifier.bytes().all(|b| b.is_ascii_hexdigit()));
        (identifier.len() <= 128
            && plausible
            && identifier
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b".-+_".contains(&b)))
        .then(|| version.to_string())
    })
}

struct CachedVersion {
    size: u64,
    modified: SystemTime,
    version: Option<String>,
}
static VERSIONS: OnceLock<Mutex<HashMap<PathBuf, CachedVersion>>> = OnceLock::new();

fn cache_version(executable: &Path, version: Option<String>) {
    if let Ok(metadata) = executable.metadata() {
        if let Ok(modified) = metadata.modified() {
            if let Ok(mut cache) = VERSIONS.get_or_init(Default::default).lock() {
                cache.insert(
                    executable.to_path_buf(),
                    CachedVersion {
                        size: metadata.len(),
                        modified,
                        version,
                    },
                );
            }
        }
    }
}

fn cached_version(
    executable: &Path,
    user: &Path,
    platform: Platform,
) -> Result<Option<String>, String> {
    let metadata = executable.metadata().map_err(|e| e.to_string())?;
    let modified = metadata.modified().map_err(|e| e.to_string())?;
    if let Ok(cache) = VERSIONS.get_or_init(Default::default).lock() {
        if let Some(cached) = cache
            .get(executable)
            .filter(|v| v.size == metadata.len() && v.modified == modified)
        {
            return Ok(cached.version.clone());
        }
    }
    let version = probe_executable(executable, user, platform)?;
    cache_version(executable, version.clone());
    Ok(version)
}

fn wait_for_setup_child(
    mut child: std::process::Child,
    timeout: Duration,
    operation: &str,
) -> Result<(), String> {
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Ok(()),
            Ok(Some(status)) => return Err(format!("{operation} failed ({status})")),
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(50)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("{operation} did not finish"));
            }
        }
    }
}

fn safe_relative(name: &str) -> Result<PathBuf, String> {
    if name.contains('\\') || name.contains(':') || name.starts_with('/') {
        return Err("The Dolphin archive contains an unsafe path".into());
    }
    let path = PathBuf::from(name);
    if path.as_os_str().is_empty() || !path.components().all(|c| matches!(c, Component::Normal(_)))
    {
        return Err("The Dolphin archive contains an unsafe path".into());
    }
    Ok(path)
}

fn extract_vps_dolphin_zip(archive: &Path, destination: &Path) -> Result<(), String> {
    let mut zip = zip::ZipArchive::new(File::open(archive).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    if zip.len() > 100_000 {
        return Err("The Dolphin archive contains too many files".into());
    }
    fs::create_dir_all(destination).map_err(|e| e.to_string())?;
    let mut expanded = 0u64;
    let mut extracted_any = false;
    for index in 0..zip.len() {
        let mut entry = zip.by_index(index).map_err(|e| e.to_string())?;
        // PowerShell Compress-Archive on Windows writes backslash separators in ZIP headers.
        let normalized = entry.name().map_err(|e| e.to_string())?.replace('\\', "/");
        let trimmed = normalized.trim_end_matches('/');
        if trimmed.is_empty() {
            continue;
        }
        let dolphin_relative = if let Some(rest) = trimmed.strip_prefix("Brawlback Client/") {
            if rest == "Dolphin" || rest.starts_with("Dolphin/") {
                rest
            } else {
                continue;
            }
        } else if trimmed == "Dolphin" || trimmed.starts_with("Dolphin/") {
            trimmed
        } else {
            continue;
        };
        let relative = safe_relative(dolphin_relative)?;
        let path = destination.join(&relative);
        expanded = expanded
            .checked_add(entry.size())
            .ok_or("Dolphin archive is too large")?;
        if expanded > MAX_EXPANDED {
            return Err("Dolphin archive is too large".into());
        }
        if entry.is_symlink() {
            return Err("Unexpected symbolic link in Windows package".into());
        }
        if entry.is_dir() {
            fs::create_dir_all(path).map_err(|e| e.to_string())?;
            extracted_any = true;
            continue;
        }
        fs::create_dir_all(path.parent().ok_or("Missing archive parent")?)
            .map_err(|e| e.to_string())?;
        let mut output = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .map_err(|e| e.to_string())?;
        let expected = entry.size();
        let copied = std::io::copy(&mut (&mut entry).take(expected + 1), &mut output)
            .map_err(|e| e.to_string())?;
        if copied != expected {
            return Err("Dolphin archive entry is incomplete".into());
        }
        extracted_any = true;
    }
    if !extracted_any {
        return Err("The fallback release archive does not contain a Dolphin directory".into());
    }
    Ok(())
}

fn extract_zip(archive: &Path, destination: &Path) -> Result<(), String> {
    extract_package(archive, destination, "Dolphin")
}
pub(crate) fn extract_package(
    archive: &Path,
    destination: &Path,
    root_name: &str,
) -> Result<(), String> {
    let mut zip = zip::ZipArchive::new(File::open(archive).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    if zip.len() > 100_000 {
        return Err("The Dolphin archive contains too many files".into());
    }
    fs::create_dir_all(destination).map_err(|e| e.to_string())?;
    let mut expanded = 0u64;
    let mut links = Vec::new();
    for index in 0..zip.len() {
        let mut entry = zip.by_index(index).map_err(|e| e.to_string())?;
        let relative = safe_relative(
            entry
                .name()
                .map_err(|e| e.to_string())?
                .trim_end_matches('/'),
        )?;
        if !relative.starts_with(root_name) {
            return Err(format!("The package must contain a {root_name} directory"));
        }
        let path = destination.join(&relative);
        expanded = expanded
            .checked_add(entry.size())
            .ok_or("Dolphin archive is too large")?;
        if expanded > MAX_EXPANDED {
            return Err("Dolphin archive is too large".into());
        }
        if entry.is_dir() {
            fs::create_dir_all(path).map_err(|e| e.to_string())?;
            continue;
        }
        if entry.is_symlink() {
            let mut target = String::new();
            entry
                .take(4097)
                .read_to_string(&mut target)
                .map_err(|e| e.to_string())?;
            if target.len() > 4096
                || target.contains('\\')
                || target.contains(':')
                || Path::new(&target).is_absolute()
            {
                return Err("The Dolphin archive contains an unsafe symbolic link".into());
            }
            let mut depth = relative.parent().map_or(0, |p| p.components().count());
            for component in Path::new(&target).components() {
                match component {
                    Component::Normal(_) => depth += 1,
                    Component::ParentDir if depth > 1 => depth -= 1,
                    Component::CurDir => {}
                    _ => {
                        return Err("The Dolphin archive contains an escaping symbolic link".into())
                    }
                }
            }
            links.push((path, target));
            continue;
        }
        fs::create_dir_all(path.parent().ok_or("Missing archive parent")?)
            .map_err(|e| e.to_string())?;
        let mut output = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .map_err(|e| e.to_string())?;
        let expected = entry.size();
        let copied = std::io::copy(&mut (&mut entry).take(expected + 1), &mut output)
            .map_err(|e| e.to_string())?;
        if copied != expected {
            return Err("Dolphin archive entry is incomplete".into());
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(
                &path,
                fs::Permissions::from_mode((entry.unix_mode().unwrap_or(0o644) & 0o777) | 0o600),
            )
            .map_err(|e| e.to_string())?;
        }
    }
    // macOS frameworks need relative symlinks. Create them last to avoid extracting through links.
    for (path, target) in &links {
        fs::create_dir_all(path.parent().ok_or("Missing link parent")?)
            .map_err(|e| e.to_string())?;
        #[cfg(unix)]
        std::os::unix::fs::symlink(target, path).map_err(|e| e.to_string())?;
        #[cfg(not(unix))]
        {
            let _ = target;
            return Err("Unexpected symbolic link in Windows package".into());
        }
    }
    let canonical_root = destination
        .join(root_name)
        .canonicalize()
        .map_err(|e| e.to_string())?;
    for (path, _) in links {
        if !path
            .canonicalize()
            .map_err(|e| e.to_string())?
            .starts_with(&canonical_root)
        {
            return Err("The Dolphin archive contains an escaping symbolic link".into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
