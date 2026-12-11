//! Launcher updates from the latest stable GitHub release, with a Windows-only VPS fallback
//! when GitHub CI/CD releases are unavailable. Downloading never replaces the running installation.
use semver::Version;
use serde::Serialize;
use std::{
    fs,
    sync::{
        atomic::{AtomicBool, Ordering},
        Mutex,
    },
    time::Duration,
};
use tauri::{Emitter, Manager, State};
mod package;
use package::{PlatformRelease, Prepared};

#[derive(Default)]
pub struct UpdateState {
    prepared: Mutex<Option<Prepared>>,
    checking: AtomicBool,
    installing: AtomicBool,
    install_failed: AtomicBool,
    busy: AtomicBool,
    auto_install: AtomicBool,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    phase: &'static str,
    version: String,
    downloaded: u64,
    total: u64,
    message: Option<String>,
}
fn emit(
    app: &tauri::AppHandle,
    phase: &'static str,
    version: &str,
    downloaded: u64,
    total: u64,
    message: Option<String>,
) {
    let _ = app.emit(
        "launcher-update",
        Status {
            phase,
            version: version.into(),
            downloaded,
            total,
            message,
        },
    );
}

#[tauri::command]
pub fn update_policy(state: State<'_, UpdateState>, busy: bool) {
    state.busy.store(busy, Ordering::SeqCst);
    state.auto_install.store(
        !cfg!(debug_assertions) && super::test_player_number_from_args(std::env::args()).is_none(),
        Ordering::SeqCst,
    );
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviousUpdate {
    message: String,
    version: String,
    succeeded: bool,
}

#[tauri::command]
pub fn previous_update_result(app: tauri::AppHandle) -> Result<Option<PreviousUpdate>, String> {
    let data_directory = app
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())?;
    let path = data_directory.join("pending-update.json");
    if !path.exists() {
        return Ok(None);
    }
    let expected: String = serde_json::from_slice(&fs::read(&path).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    fs::remove_file(path).map_err(|e| e.to_string())?;
    let succeeded = expected == env!("CARGO_PKG_VERSION");
    if succeeded {
        cleanup_update_cache(&data_directory);
    }
    Ok(Some(PreviousUpdate {
        message: verification_message(&expected, env!("CARGO_PKG_VERSION")),
        version: expected,
        succeeded,
    }))
}

fn cleanup_update_cache(data_directory: &std::path::Path) {
    let _ = fs::remove_dir_all(data_directory.join("updates"));
}
fn verification_message(expected: &str, actual: &str) -> String {
    if expected == actual {
        format!("Updated Brawlback to {actual}.")
    } else {
        format!("The previous update to {expected} did not finish; running {actual}. Check for updates to retry.")
    }
}

#[tauri::command]
pub async fn check_client_update(
    app: tauri::AppHandle,
    server_url: Option<String>,
) -> Result<(), String> {
    let state = app.state::<UpdateState>();
    if state.checking.swap(true, Ordering::SeqCst) {
        return Ok(());
    }
    struct Reset<'a>(&'a AtomicBool);
    impl Drop for Reset<'_> {
        fn drop(&mut self) {
            self.0.store(false, Ordering::SeqCst);
        }
    }
    let _reset = Reset(&state.checking);
    if let Some(update) = state.prepared.lock().map_err(|e| e.to_string())?.as_ref() {
        emit(&app, "ready", &update.version, 0, 0, None);
        return Ok(());
    }
    emit(&app, "checking", "", 0, 0, None);
    let result = check_and_download(&app, server_url).await;
    if let Err(error) = &result {
        emit(&app, "error", "", 0, 0, Some(error.clone()));
    }
    result
}

enum ResolvedUpdate {
    Current,
    Unavailable,
    Download {
        version: String,
        filename: String,
        size: u64,
        sha256: String,
        request: reqwest::blocking::RequestBuilder,
    },
}

fn client_repository() -> &'static str {
    option_env!("BRAWLBACK_CLIENT_REPOSITORY").unwrap_or("Brawlback-Team/brawlback-client")
}

/// Fetches one release from the GitHub API. `path` is "latest" or "tags/<tag>".
fn fetch_github_release(
    repository: &str,
    path: &str,
) -> Option<(package::Release, reqwest::blocking::Client, Option<String>)> {
    if repository.split('/').count() != 2
        || repository.split('/').any(|part| part.is_empty())
        || !repository
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"/_.-".contains(&b))
    {
        return None;
    }
    let client = reqwest::blocking::Client::builder()
        .user_agent(concat!("Brawlback/", env!("CARGO_PKG_VERSION")))
        .https_only(true)
        .timeout(Duration::from_secs(30))
        .build()
        .ok()?;
    let token = std::env::var("BRAWLBACK_CLIENT_GITHUB_TOKEN")
        .ok()
        .filter(|t| !t.trim().is_empty());
    let mut request = client.get(format!(
        "https://api.github.com/repos/{repository}/releases/{path}"
    ));
    if let Some(token) = &token {
        request = request.bearer_auth(token);
    }
    let response = request.send().ok()?;
    if !response.status().is_success() {
        return None;
    }
    let release = response.json().ok()?;
    Some((release, client, token))
}

/// The markdown notes from a version's GitHub release, if it has any.
#[tauri::command]
pub async fn release_notes(version: String) -> Result<Option<String>, String> {
    // Versions only ever look like 1.2.3, so anything else shouldn't end up in the URL.
    if Version::parse(&version).is_err() {
        return Err("Invalid version".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        fetch_github_release(client_repository(), &format!("tags/v{version}"))
            .and_then(|(release, _, _)| release.body)
            .map(|notes| notes.trim().replace("\r\n", "\n"))
            .filter(|notes| !notes.is_empty())
    })
    .await
    .map_err(|e| e.to_string())
}

fn try_github_update(
    repository: &str,
    current_version: &str,
    os: &str,
    arch: &str,
) -> Option<ResolvedUpdate> {
    use std::io::Read;
    let (release, client, token) = fetch_github_release(repository, "latest")?;
    match package::select_for_platform(&release, current_version, os, arch) {
        PlatformRelease::Current => Some(ResolvedUpdate::Current),
        PlatformRelease::Unavailable => None,
        PlatformRelease::Available {
            version,
            asset,
            checksums,
        } => {
            let mut text = String::new();
            package::asset_request(&client, repository, checksums, token.as_deref())
                .ok()?
                .send()
                .ok()?
                .error_for_status()
                .ok()?
                .take(64 * 1024 + 1)
                .read_to_string(&mut text)
                .ok()?;
            if text.len() > 64 * 1024 {
                return None;
            }
            let sha256 = package::checksum(&text, &asset.name).ok()?;
            let download_request =
                package::asset_request(&client, repository, asset, token.as_deref()).ok()?;
            Some(ResolvedUpdate::Download {
                version,
                filename: asset.name.clone(),
                size: asset.size,
                sha256,
                request: download_request,
            })
        }
    }
}

fn try_vps_windows_update(
    server_url: Option<&str>,
    current_version: &str,
    os: &str,
    arch: &str,
) -> Option<ResolvedUpdate> {
    if os != "windows" || arch != "x86_64" {
        return None;
    }
    let url = server_url.map(str::trim).filter(|value| !value.is_empty())?;
    let vps = crate::vps_release::fetch_latest_windows(url).ok()??;
    let candidate = Version::parse(&vps.version).ok()?;
    let current = Version::parse(current_version).ok()?;
    if candidate <= current {
        return Some(ResolvedUpdate::Current);
    }
    crate::vps_release::verify_signature(&vps, crate::vps_release::UPDATE_PUBLIC_KEY).ok()?;
    let parsed_url = reqwest::Url::parse(&vps.download_url).ok()?;
    let client = crate::vps_release::client_for_url(&parsed_url, Duration::from_secs(600)).ok()?;
    Some(ResolvedUpdate::Download {
        version: vps.version,
        filename: vps.filename,
        size: vps.size,
        sha256: vps.sha256,
        request: client.get(parsed_url),
    })
}

async fn check_and_download(
    app: &tauri::AppHandle,
    server_url: Option<String>,
) -> Result<(), String> {
    let app = app.clone();
    let effective_server = server_url
        .filter(|value| !value.trim().is_empty())
        .or_else(super::configured_server_url);
    tauri::async_runtime::spawn_blocking(move || {
        let repository = client_repository();
        let current_version = env!("CARGO_PKG_VERSION");
        let os = std::env::consts::OS;
        let arch = std::env::consts::ARCH;

        let resolved = try_github_update(repository, current_version, os, arch)
            .or_else(|| {
                try_vps_windows_update(effective_server.as_deref(), current_version, os, arch)
            })
            .unwrap_or(ResolvedUpdate::Unavailable);

        let (version, filename, size, sha256, download_request) = match resolved {
            ResolvedUpdate::Current => {
                emit(&app, "current", "", 0, 0, None);
                return Ok(());
            }
            ResolvedUpdate::Unavailable => {
                emit(&app, "unavailable", "", 0, 0, None);
                return Ok(());
            }
            ResolvedUpdate::Download {
                version,
                filename,
                size,
                sha256,
                request,
            } => (version, filename, size, sha256, request),
        };

        let cache = app
            .path()
            .app_data_dir()
            .map_err(|e| e.to_string())?
            .join("updates");
        fs::create_dir_all(&cache).map_err(|e| e.to_string())?;
        let directory = cache.join(format!("{version}-{sha256}"));
        fs::create_dir_all(&directory).map_err(|e| e.to_string())?;
        let lock = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(directory.join("download.lock"))
            .map_err(|e| e.to_string())?;
        lock.try_lock()
            .map_err(|_| "Another client is downloading this update; try again shortly")?;
        let prepared = Prepared {
            version: version.clone(),
            path: directory.join(&filename),
            size,
            sha256,
        };
        // Reuse a complete download across restarts, including when install-on-quit is disabled.
        if package::verify(&prepared).is_err() {
            emit(&app, "downloading", &version, 0, size, None);
            let work = tempfile::Builder::new()
                .prefix("download-")
                .tempdir_in(&directory)
                .map_err(|e| e.to_string())?;
            let temporary = work.path().join(&filename);
            package::download(download_request, &temporary, size, &prepared.sha256, |downloaded| {
                emit(&app, "downloading", &version, downloaded, size, None);
            })?;
            // Windows cannot rename over a corrupt cached file. Only remove it after a new
            // download has been fully verified.
            if prepared.path.exists() {
                fs::remove_file(&prepared.path).map_err(|e| e.to_string())?;
            }
            fs::rename(temporary, &prepared.path).map_err(|e| e.to_string())?;
        }
        *app.state::<UpdateState>()
            .prepared
            .lock()
            .map_err(|e| e.to_string())? = Some(prepared);
        emit(&app, "ready", &version, 0, 0, None);
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn install_client_update(app: tauri::AppHandle, restart: bool) -> Result<(), String> {
    if cfg!(debug_assertions) || super::test_player_number_from_args(std::env::args()).is_some() {
        return Err("Automatic installation is available in packaged builds; development builds can check and download updates.".into());
    }
    let state = app.state::<UpdateState>();
    if state.busy.load(Ordering::SeqCst)
        || app
            .state::<super::DolphinProcessState>()
            .0
            .lock()
            .map_err(|e| e.to_string())?
            .is_some()
    {
        return Err(
            "Finish the current game, matchmaking, or file operation before updating.".into(),
        );
    }
    if state.installing.swap(true, Ordering::SeqCst) {
        return Err("An update is already installing".into());
    }
    let result = install(&app, restart).await;
    if result.is_err() {
        state.installing.store(false, Ordering::SeqCst);
        // A failed install must never trap the user in a retry loop when they close the client.
        state.install_failed.store(true, Ordering::SeqCst);
    }
    result?;
    #[cfg(not(target_os = "windows"))]
    if restart {
        app.restart();
    }
    app.exit(0);
    Ok(())
}
async fn install(app: &tauri::AppHandle, restart: bool) -> Result<(), String> {
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let _dolphin_idle = super::bundled_dolphin::idle_guard()?;
        let state = app.state::<UpdateState>();
        let mut prepared = state.prepared.lock().map_err(|e| e.to_string())?;
        let update = prepared.as_ref().ok_or("No verified update is ready")?;
        if let Err(error) = package::verify(update) {
            prepared.take();
            return Err(error);
        }
        let directory = app.path().app_data_dir().map_err(|e| e.to_string())?;
        fs::create_dir_all(&directory).map_err(|e| e.to_string())?;
        fs::write(
            directory.join("pending-update.json"),
            serde_json::to_vec(&update.version).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
        emit(&app, "installing", &update.version, 0, 0, None);
        if let Err(error) = package::install(update, restart) {
            let _ = fs::remove_file(directory.join("pending-update.json"));
            return Err(error);
        }
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
}

fn eligible_on_quit(auto_install: bool, busy: bool, failed: bool) -> bool {
    auto_install && !busy && !failed
}

pub fn install_on_close(app: &tauri::AppHandle) -> bool {
    let state = app.state::<UpdateState>();
    if state.installing.load(Ordering::SeqCst) {
        return true;
    }
    if !eligible_on_quit(
        state.auto_install.load(Ordering::SeqCst),
        state.busy.load(Ordering::SeqCst),
        state.install_failed.load(Ordering::SeqCst),
    ) {
        return false;
    }
    if app
        .state::<super::DolphinProcessState>()
        .0
        .lock()
        .map(|p| p.is_some())
        .unwrap_or(true)
    {
        return false;
    }
    if super::bundled_dolphin::idle_guard().is_err() {
        return false;
    }
    let ready = state.prepared.lock().map(|p| p.is_some()).unwrap_or(false);
    if ready {
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            if let Err(error) = install_client_update(app.clone(), false).await {
                emit(&app, "error", "", 0, 0, Some(error));
            }
        });
    }
    ready
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn quit_policy_respects_activity_and_allows_exit_after_install_failure() {
        assert!(eligible_on_quit(true, false, false));
        assert!(!eligible_on_quit(true, true, false));
        assert!(!eligible_on_quit(false, false, false));
        assert!(!eligible_on_quit(false, true, false));
        assert!(!eligible_on_quit(true, false, true));
    }

    #[test]
    fn successful_update_cleanup_removes_downloaded_packages() {
        let data = tempfile::tempdir().unwrap();
        let cached = data.path().join("updates/0.2.0-hash/update.zip");
        fs::create_dir_all(cached.parent().unwrap()).unwrap();
        fs::write(&cached, b"large update").unwrap();

        cleanup_update_cache(data.path());

        assert!(!data.path().join("updates").exists());
    }
    #[test]
    fn verifies_actual_version_after_restart() {
        assert_eq!(
            verification_message("1.2.0", "1.2.0"),
            "Updated Brawlback to 1.2.0."
        );
        assert!(verification_message("1.2.0", "1.1.0").contains("did not finish"));
    }
    #[test]
    fn vps_fallback_applies_only_to_windows_x64_and_compares_versions() {
        use std::{
            io::{Read, Write},
            net::TcpListener,
            thread,
        };
        let hash = "c".repeat(64);
        let body = format!(
            r#"{{"version":"0.2.0","filename":"brawlback-latest-windows-x64.zip","sha256":"{hash}","size":4096,"downloadUrl":"/downloads/brawlback-latest-windows-x64.zip"}}"#
        );
        let serve = |count: usize, body: String| {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let addr = listener.local_addr().unwrap();
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let handle = thread::spawn(move || {
                for _ in 0..count {
                    let (mut stream, _) = listener.accept().unwrap();
                    let mut req = [0u8; 4096];
                    let _ = stream.read(&mut req);
                    let _ = stream.write_all(response.as_bytes());
                }
            });
            (format!("ws://{addr}"), handle)
        };

        let (server_url, handle) = serve(2, body);
        assert!(try_vps_windows_update(Some(&server_url), "0.1.40", "linux", "x86_64").is_none());
        assert!(try_vps_windows_update(Some(&server_url), "0.1.40", "macos", "x86_64").is_none());
        assert!(
            try_vps_windows_update(Some(&server_url), "0.1.40", "windows", "aarch64").is_none()
        );
        // This manifest isn't signed, so the client must refuse to download it.
        assert!(
            try_vps_windows_update(Some(&server_url), "0.1.40", "windows", "x86_64").is_none()
        );
        assert!(matches!(
            try_vps_windows_update(Some(&server_url), "0.2.0", "windows", "x86_64"),
            Some(ResolvedUpdate::Current)
        ));
        handle.join().unwrap();
    }
}
