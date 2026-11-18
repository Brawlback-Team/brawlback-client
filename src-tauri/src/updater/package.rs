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
        super::super::dolphin_setup::extract_package(&package.path, work.path(), "Brawlback.app")?;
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
        };
        verify(&p).unwrap();
        fs::write(path, b"corrupted bytes").unwrap();
        assert!(verify(&p).is_err());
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
