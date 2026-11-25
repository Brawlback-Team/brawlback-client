//! Access to the Dolphin runtime shipped inside every Brawlback package.
//!
//! Dolphin is a required application component. CI and local packaging place a complete Dolphin
//! distribution beside the portable client or in the native application's resource directory.
//! Completeness is enforced while packaging, not by a runtime setup or repair experience.

use std::{
    fs::{self, File, OpenOptions},
    path::{Path, PathBuf},
    process::Command,
    sync::OnceLock,
    thread,
};
use tauri::Manager;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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

struct RuntimePaths {
    executable: PathBuf,
    user: PathBuf,
    launchers: PathBuf,
    lock_root: PathBuf,
}

static PATHS: OnceLock<RuntimePaths> = OnceLock::new();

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

fn package_is_complete(package: &Path, platform: Platform) -> bool {
    package.join(platform.executable()).is_file()
        && platform
            .system_directory()
            .map_or(true, |system| package.join(system).is_dir())
        && package_user_dir(package)
            .join("Launcher/Project+ Netplay Launcher.dol")
            .is_file()
}

fn select_package(adjacent: &Path, resource: &Path, platform: Platform) -> (PathBuf, bool) {
    if package_is_complete(adjacent, platform) {
        (adjacent.to_path_buf(), true)
    } else {
        // Native bundles always place Dolphin in the resource directory. CI validates that package
        // before publication, so a missing resource is a broken artifact rather than a runtime
        // installation state the client should ask the player to repair.
        (resource.to_path_buf(), false)
    }
}

fn uses_portable_profile(
    platform: Platform,
    adjacent_package: bool,
    test_player: bool,
    release_marker: bool,
) -> bool {
    platform == Platform::Windows && adjacent_package && (test_player || release_marker)
}

fn has_release_marker(executable_directory: &Path, package: &Path) -> bool {
    executable_directory
        .join(".brawlback-release.json")
        .is_file()
        || package.join(".brawlback-release.json").is_file()
}

pub(crate) fn initialize_command_line() -> Result<(), String> {
    let platform = Platform::current()?;
    let executable_directory = super::executable_directory()?;
    let context: tauri::Context<tauri::Wry> = tauri::generate_context!();
    let resource_directory =
        tauri::utils::platform::resource_dir(context.package_info(), &tauri::utils::Env::default())
            .map_err(|error| format!("Could not locate bundled application resources: {error}"))?;
    let (package, _) = select_package(
        &executable_directory.join("Dolphin"),
        &resource_directory.join("Dolphin"),
        platform,
    );
    if !package_is_complete(&package, platform) {
        return Err(format!(
            "The bundled Dolphin runtime is incomplete: {}",
            package.display()
        ));
    }
    PATHS
        .set(RuntimePaths {
            executable: package.join(platform.executable()),
            launchers: package_user_dir(&package).join("Launcher"),
            user: package_user_dir(&package),
            lock_root: executable_directory,
        })
        .map_err(|_| "Bundled Dolphin was already initialized".to_string())
}

pub fn initialize(app: &tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    let platform = Platform::current().map_err(std::io::Error::other)?;
    let executable_directory = super::executable_directory().map_err(std::io::Error::other)?;
    let adjacent = executable_directory.join("Dolphin");
    let resource = app.path().resource_dir()?.join("Dolphin");
    let (package, adjacent_package) = select_package(&adjacent, &resource, platform);
    let data_root = app.path().app_local_data_dir()?.join("Dolphin");
    fs::create_dir_all(&data_root)?;
    // Windows portable ZIPs carry a release marker beside the client. Test players are portable by
    // definition. Native installers keep user data out of replaceable application resources.
    let portable_profile = uses_portable_profile(
        platform,
        adjacent_package,
        super::test_player_number_from_args(std::env::args()).is_some(),
        has_release_marker(&executable_directory, &package),
    );
    let user = if portable_profile {
        package_user_dir(&package)
    } else {
        let user = data_root.join("User");
        copy_missing(&package_user_dir(&package), &user).map_err(std::io::Error::other)?;
        user
    };
    fs::create_dir_all(&user)?;
    PATHS
        .set(RuntimePaths {
            executable: package.join(platform.executable()),
            launchers: package_user_dir(&package).join("Launcher"),
            user,
            lock_root: data_root,
        })
        .map_err(|_| std::io::Error::other("Bundled Dolphin was already initialized"))?;
    Ok(())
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
    let root = &paths().map_err(std::io::Error::other)?.lock_root;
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
    fn complete_adjacent_package_is_preferred() {
        let temporary = tempfile::tempdir().unwrap();
        let adjacent = temporary.path().join("portable Dolphin");
        let resource = temporary.path().join("installed Dolphin");
        package(&adjacent, Platform::Windows);
        package(&resource, Platform::Windows);
        assert_eq!(
            select_package(&adjacent, &resource, Platform::Windows),
            (adjacent, true)
        );
    }

    #[test]
    fn installed_resource_package_supports_unicode_paths() {
        let temporary = tempfile::tempdir().unwrap();
        let adjacent = temporary.path().join("missing");
        let resource = temporary.path().join("バンドル Dolphin");
        package(&resource, Platform::Windows);
        assert_eq!(
            select_package(&adjacent, &resource, Platform::Windows),
            (resource, false)
        );
    }

    #[test]
    fn incomplete_portable_package_uses_the_ci_bundled_resource_without_setup_ui() {
        let temporary = tempfile::tempdir().unwrap();
        let resource = temporary.path().join("installed");
        assert_eq!(
            select_package(
                &temporary.path().join("portable"),
                &resource,
                Platform::Windows,
            ),
            (resource, false)
        );
    }

    #[test]
    fn native_installers_keep_user_data_outside_application_resources() {
        assert!(!uses_portable_profile(
            Platform::Windows,
            true,
            false,
            false
        ));
        assert!(!uses_portable_profile(Platform::Linux, true, true, true));
        assert!(!uses_portable_profile(Platform::Mac, true, true, true));
        assert!(uses_portable_profile(Platform::Windows, true, true, false));
        assert!(uses_portable_profile(Platform::Windows, true, false, true));
    }

    #[test]
    fn portable_release_marker_may_travel_inside_the_dolphin_directory() {
        let temporary = tempfile::tempdir().unwrap();
        let executable_directory = temporary.path().join("Brawlback Client");
        let package = executable_directory.join("Dolphin");
        fs::create_dir_all(&package).unwrap();
        assert!(!has_release_marker(&executable_directory, &package));
        fs::write(package.join(".brawlback-release.json"), b"{}").unwrap();
        assert!(has_release_marker(&executable_directory, &package));
    }
}
