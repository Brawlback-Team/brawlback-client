//! Launcher updates from the latest stable GitHub release. Downloading never replaces the running installation.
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
use package::Prepared;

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

#[tauri::command]
pub fn previous_update_result(app: tauri::AppHandle) -> Result<Option<String>, String> {
    let path = app
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())?
        .join("pending-update.json");
    if !path.exists() {
        return Ok(None);
    }
    let expected: String = serde_json::from_slice(&fs::read(&path).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    fs::remove_file(path).map_err(|e| e.to_string())?;
    Ok(Some(verification_message(
        &expected,
        env!("CARGO_PKG_VERSION"),
    )))
}
fn verification_message(expected: &str, actual: &str) -> String {
    if expected == actual {
        format!("Updated Brawlback to {actual}.")
    } else {
        format!("The previous update to {expected} did not finish; running {actual}. Check for updates to retry.")
    }
}

#[tauri::command]
pub async fn check_client_update(app: tauri::AppHandle) -> Result<(), String> {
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
    let result = check_and_download(&app).await;
    if let Err(error) = &result {
        emit(&app, "error", "", 0, 0, Some(error.clone()));
    }
    result
}

async fn check_and_download(app: &tauri::AppHandle) -> Result<(), String> {
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        use std::io::Read;
        let repository = option_env!("BRAWLBACK_CLIENT_REPOSITORY").unwrap_or("Brawlback-Team/brawlback-client");
        if repository.split('/').count() != 2 || repository.split('/').any(|part| part.is_empty())
            || !repository.bytes().all(|b| b.is_ascii_alphanumeric() || b"/_.-".contains(&b)) {
            return Err("Invalid launcher release repository".into());
        }
        let client = reqwest::blocking::Client::builder()
            .user_agent(concat!("Brawlback/", env!("CARGO_PKG_VERSION")))
            .https_only(true).timeout(Duration::from_secs(30)).build().map_err(|e| e.to_string())?;
        let token = std::env::var("BRAWLBACK_CLIENT_GITHUB_TOKEN").ok().filter(|t| !t.trim().is_empty());
        let mut request = client.get(format!("https://api.github.com/repos/{repository}/releases/latest"));
        if let Some(token) = &token { request = request.bearer_auth(token); }
        let release: package::Release = request.send().map_err(|e| e.to_string())?
            .error_for_status().map_err(|_| "No accessible stable launcher release. Check repository access and release publication.".to_string())?
            .json().map_err(|e| e.to_string())?;
        let Some((version, asset, checksums)) = package::select(&release, env!("CARGO_PKG_VERSION"), std::env::consts::OS, std::env::consts::ARCH)? else {
            emit(&app, "current", "", 0, 0, None); return Ok(());
        };
        let mut text = String::new();
        package::asset_request(&client, repository, checksums, token.as_deref())?.send().map_err(|e| e.to_string())?
            .error_for_status().map_err(|e| e.to_string())?.take(64 * 1024 + 1).read_to_string(&mut text).map_err(|e| e.to_string())?;
        if text.len() > 64 * 1024 { return Err("Release checksum file is too large".into()); }
        let sha256 = package::checksum(&text, &asset.name)?;
        let cache = app.path().app_data_dir().map_err(|e| e.to_string())?.join("updates");
        fs::create_dir_all(&cache).map_err(|e| e.to_string())?;
        let directory = cache.join(format!("{version}-{sha256}"));
        fs::create_dir_all(&directory).map_err(|e| e.to_string())?;
        let lock = fs::OpenOptions::new().create(true).truncate(false).read(true).write(true).open(directory.join("download.lock")).map_err(|e| e.to_string())?;
        lock.try_lock().map_err(|_| "Another client is downloading this update; try again shortly")?;
        let prepared = Prepared { version: version.clone(), path: directory.join(&asset.name), size: asset.size, sha256 };
        // Reuse a complete download across restarts, including when install-on-quit is disabled.
        if package::verify(&prepared).is_err() {
            let work = tempfile::Builder::new().prefix("download-").tempdir_in(&directory).map_err(|e| e.to_string())?;
            let temporary = work.path().join(&asset.name);
            package::download(package::asset_request(&client, repository, asset, token.as_deref())?, &temporary, asset.size, &prepared.sha256, |downloaded| {
                emit(&app, "downloading", &version, downloaded, asset.size, None);
            })?;
            // Windows cannot rename over a corrupt cached file. Only remove it after a new
            // download has been fully verified.
            if prepared.path.exists() { fs::remove_file(&prepared.path).map_err(|e| e.to_string())?; }
            fs::rename(temporary, &prepared.path).map_err(|e| e.to_string())?;
        }
        *app.state::<UpdateState>().prepared.lock().map_err(|e| e.to_string())? = Some(prepared);
        emit(&app, "ready", &version, 0, 0, None);
        Ok(())
    }).await.map_err(|e| e.to_string())?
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
    // The NSIS installer owns relaunching on Windows; restarting now would run the old app.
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
        let _dolphin_idle = super::dolphin_setup::idle_guard()?;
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
    if super::dolphin_setup::idle_guard().is_err() {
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
    fn verifies_actual_version_after_restart() {
        assert_eq!(
            verification_message("1.2.0", "1.2.0"),
            "Updated Brawlback to 1.2.0."
        );
        assert!(verification_message("1.2.0", "1.1.0").contains("did not finish"));
    }
}
