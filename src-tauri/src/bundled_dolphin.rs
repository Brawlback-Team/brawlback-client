//! Resolves Dolphin and its writable user profile in the installed runtime.

use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File, OpenOptions},
    path::{Path, PathBuf},
    process::Command,
    sync::OnceLock,
    thread,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Platform {
    Windows,
    Linux,
    Mac,
}

impl Platform {
    fn client_path(self, executable: &Path, appimage: Option<PathBuf>) -> PathBuf {
        if self == Self::Linux {
            if let Some(image) = appimage.filter(|path| path.is_absolute()) {
                return image;
            }
        }
        if self == Self::Mac {
            if let Some(bundle) = executable
                .parent()
                .filter(|p| p.ends_with("Contents/MacOS"))
                .and_then(Path::parent)
                .and_then(Path::parent)
                .filter(|p| p.extension().is_some_and(|ext| ext == "app"))
            {
                return bundle.to_path_buf();
            }
        }
        executable.to_path_buf()
    }

    fn current() -> Result<Self, String> {
        match std::env::consts::OS {
            "windows" => Ok(Self::Windows),
            "linux" => Ok(Self::Linux),
            "macos" => Ok(Self::Mac),
            os => Err(format!("Brawlback does not support {os}")),
        }
    }

    fn executable(self) -> &'static str {
        match self {
            Self::Windows => "Dolphin.exe",
            Self::Linux => "Dolphin.AppImage",
            Self::Mac => "Dolphin.app/Contents/MacOS/Dolphin",
        }
    }

    fn system_directory(self) -> Option<&'static str> {
        match self {
            Self::Windows => Some("Sys"),
            Self::Linux => None,
            Self::Mac => Some("Dolphin.app/Contents/Resources/Sys"),
        }
    }
}

pub(crate) fn client_path() -> Result<PathBuf, String> {
    let executable = std::env::current_exe().map_err(|error| error.to_string())?;
    Ok(Platform::current()?
        .client_path(&executable, std::env::var_os("APPIMAGE").map(PathBuf::from)))
}

struct RuntimePaths {
    executable: PathBuf,
    user: PathBuf,
    launchers: PathBuf,
    lock_root: PathBuf,
}

static PATHS: OnceLock<RuntimePaths> = OnceLock::new();

pub(crate) fn package_user_dir(package: &Path) -> PathBuf {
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

fn package_is_complete(package: &Path, platform: Platform) -> bool {
    package.join(platform.executable()).is_file()
        && platform
            .system_directory()
            .map_or(true, |system| package.join(system).is_dir())
        && package_user_dir(package)
            .join("Launcher/Project+ Netplay Launcher.dol")
            .is_file()
}

fn portable_paths(directory: &Path, platform: Platform) -> Result<RuntimePaths, String> {
    let package = directory.join("Dolphin");
    if !package_is_complete(&package, platform) {
        return Err(format!(
            "Could not find a complete Dolphin folder at {}. Extract the entire Brawlback ZIP before starting the client.",
            package.display()
        ));
    }
    let user = package_user_dir(&package);
    Ok(RuntimePaths {
        executable: package.join(platform.executable()),
        launchers: user.join("Launcher"),
        user,
        lock_root: directory.to_owned(),
    })
}

pub fn initialize(directory: &Path, lock_root: &Path) -> Result<(), String> {
    let mut paths = portable_paths(directory, Platform::current()?)?;
    paths.lock_root = lock_root.to_owned();
    PATHS
        .set(paths)
        .map_err(|_| "Dolphin was already initialized".to_string())
}

#[cfg(unix)]
pub(crate) fn portable_user_directory(directory: &Path) -> Result<PathBuf, String> {
    Ok(portable_paths(directory, Platform::current()?)?.user)
}

fn paths() -> Result<&'static RuntimePaths, String> {
    PATHS
        .get()
        .ok_or_else(|| "Bundled Dolphin was not initialized".to_string())
}

pub fn executable() -> Result<PathBuf, String> {
    Ok(paths()?.executable.clone())
}

pub fn user_directory() -> Result<PathBuf, String> {
    Ok(paths()?.user.clone())
}

pub fn launcher_directory() -> Result<PathBuf, String> {
    Ok(paths()?.launchers.clone())
}

#[tauri::command]
pub fn open_dolphin_user_directory() -> Result<(), String> {
    let directory = user_directory()?;
    let opener = match Platform::current()? {
        Platform::Windows => "explorer.exe",
        Platform::Mac => "open",
        Platform::Linux => "xdg-open",
    };
    let mut child = Command::new(opener)
        .arg(&directory)
        .spawn()
        .map_err(|error| format!("Could not open Dolphin's user folder: {error}"))?;
    thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

pub struct DolphinCommand {
    inner: Command,
}

/// A client renderer selection encoded for a Managed Launch V1 ticket.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub(crate) enum VideoBackend {
    #[serde(rename = "D3D")]
    Direct3D11,
    #[serde(rename = "D3D12")]
    Direct3D12,
    // Dolphin 49df249 accepts D3D in V1 tickets. Since macOS has no D3D renderer,
    // it keeps the Metal renderer selected on the command line.
    #[cfg(target_os = "macos")]
    #[serde(rename(serialize = "D3D"))]
    Metal,
    Vulkan,
    #[serde(rename = "OGL")]
    OpenGl,
}

impl VideoBackend {
    pub(crate) fn is_supported(self) -> bool {
        cfg!(target_os = "windows") || !matches!(self, Self::Direct3D11 | Self::Direct3D12)
    }
}

pub struct DolphinChild {
    inner: std::process::Child,
    _lock: LockFile,
}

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
    pub(crate) fn with_ticket(mut self, path: &Path, backend: VideoBackend) -> Self {
        debug_assert!(backend.is_supported());
        self.arg("--batch");
        #[cfg(target_os = "macos")]
        if backend == VideoBackend::Metal {
            self.arg("--video_backend=Metal");
        }
        self.arg("--brawlback-ticket").arg(path);
        self
    }

    pub fn arg(&mut self, arg: impl AsRef<std::ffi::OsStr>) -> &mut Self {
        self.inner.arg(arg);
        self
    }

    pub fn spawn(&mut self) -> std::io::Result<DolphinChild> {
        let lock = runtime_lock()?;
        lock.try_lock_shared()
            .map_err(|_| std::io::Error::other("Brawlback is being updated; try again shortly"))?;
        Ok(DolphinChild {
            inner: self.inner.spawn()?,
            _lock: lock,
        })
    }

    pub fn status(&mut self) -> std::io::Result<std::process::ExitStatus> {
        self.spawn()?.wait()
    }
}

fn runtime_lock() -> std::io::Result<LockFile> {
    lock_in(&paths().map_err(std::io::Error::other)?.lock_root)
}

pub(crate) fn lock_in(root: &Path) -> std::io::Result<LockFile> {
    fs::create_dir_all(root)?;
    OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(root.join("running.lock"))
        .map(LockFile)
}

pub fn idle_guard() -> Result<LockFile, String> {
    let file = runtime_lock().map_err(|error| error.to_string())?;
    file.try_lock()
        .map_err(|_| "Dolphin is running. Close it before updating Brawlback.".to_string())?;
    Ok(file)
}

pub fn command(executable: &Path) -> Result<DolphinCommand, String> {
    let mut command = Command::new(executable);
    command.arg("--user").arg(user_directory()?);
    if Platform::current()? == Platform::Linux {
        command.env("APPIMAGE_EXTRACT_AND_RUN", "1");
    }
    Ok(DolphinCommand { inner: command })
}

pub(crate) fn copy_missing(source: &Path, destination: &Path) -> Result<(), String> {
    if !source.is_dir() {
        return Ok(());
    }
    fs::create_dir_all(destination).map_err(|error| error.to_string())?;
    for entry in fs::read_dir(source).map_err(|error| error.to_string())? {
        let entry = entry.map_err(|error| error.to_string())?;
        let target = destination.join(entry.file_name());
        let kind = entry.file_type().map_err(|error| error.to_string())?;
        if kind.is_dir() {
            copy_missing(&entry.path(), &target)?;
        } else if kind.is_file() && !target.exists() {
            fs::copy(entry.path(), target).map_err(|error| error.to_string())?;
        } else if kind.is_symlink() {
            return Err("Unexpected link in bundled Dolphin defaults".into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(target_os = "macos")]
    fn macos_renderer_selection_matches_the_ticket_and_command_line() {
        let ticket = Path::new("launch ticket.json");
        for (selection, wire_id, extra_arg) in [
            ("Metal", "D3D", Some("--video_backend=Metal")),
            ("Vulkan", "Vulkan", None),
            ("OGL", "OGL", None),
        ] {
            let backend: VideoBackend = serde_json::from_value(selection.into()).unwrap();
            assert!(backend.is_supported());
            assert_eq!(serde_json::to_value(backend).unwrap(), wire_id);
            let command = DolphinCommand {
                inner: Command::new("Dolphin"),
            }
            .with_ticket(ticket, backend);
            let mut expected = vec!["--batch"];
            expected.extend(extra_arg);
            expected.extend(["--brawlback-ticket", "launch ticket.json"]);
            assert!(command.inner.get_args().eq(expected));
        }
        assert!(!VideoBackend::Direct3D11.is_supported());
        assert!(!VideoBackend::Direct3D12.is_supported());
    }

    fn package(root: &Path, platform: Platform) {
        let executable = root.join(platform.executable());
        fs::create_dir_all(executable.parent().unwrap()).unwrap();
        fs::write(executable, b"dolphin").unwrap();
        if let Some(system) = platform.system_directory() {
            fs::create_dir_all(root.join(system)).unwrap();
        }
        let launcher = root.join("User/Launcher/Project+ Netplay Launcher.dol");
        fs::create_dir_all(launcher.parent().unwrap()).unwrap();
        fs::write(launcher, b"launcher").unwrap();
    }

    #[test]
    fn portable_clients_find_their_sibling_dolphin_and_profile() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("バンドル Brawlback");
        for (platform, binary, appimage, client) in [
            (
                Platform::Windows,
                root.join("Brawlback Client.exe"),
                None,
                root.join("Brawlback Client.exe"),
            ),
            (
                Platform::Linux,
                root.join("mount/usr/bin/client"),
                Some(root.join("Brawlback.AppImage")),
                root.join("Brawlback.AppImage"),
            ),
            (
                Platform::Mac,
                root.join("Brawlback.app/Contents/MacOS/client"),
                None,
                root.join("Brawlback.app"),
            ),
        ] {
            assert_eq!(platform.client_path(&binary, appimage), client);
            let directory = client.parent().unwrap();
            assert!(portable_paths(directory, platform).is_err());
            let dolphin = directory.join("Dolphin");
            package(&dolphin, platform);
            let paths = portable_paths(directory, platform).unwrap();
            assert_eq!(paths.executable, dolphin.join(platform.executable()));
            assert_eq!(paths.user, dolphin.join("User"));
            assert_eq!(paths.lock_root, directory);
            fs::remove_dir_all(dolphin).unwrap();
        }
    }
}
