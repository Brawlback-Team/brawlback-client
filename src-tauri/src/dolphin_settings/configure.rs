//! Dolphin settings: Configure Dolphin.
//! The player can open Dolphin normally from the client to change its settings. While it is open,
//! the client locks its own copies of those settings and refuses to start a game. The volume is the
//! exception: Dolphin polls a control file for it, as it does during a game.

use std::{
    fs,
    process::Command,
    sync::{atomic::Ordering, Arc, Mutex},
    thread,
};

use tauri::{Emitter, Manager, State};

use super::{
    commands::{read_all_live_settings, read_all_startup_settings},
    control::create_dolphin_control,
    gfx_ini::dolphin_gfx_ini_path,
    main_ini::dolphin_main_ini_path,
};
use crate::{bundled_dolphin_path, DolphinConfigureState, DolphinControl, DolphinProcessState};

/// The control file of the Dolphin opened through Configure Dolphin, while it is open.
#[derive(Default)]
pub(crate) struct DolphinConfigureControl(pub(super) Mutex<Option<Arc<DolphinControl>>>);

pub(crate) fn ensure_dolphin_configure_closed(state: &DolphinConfigureState) -> Result<(), String> {
    if state.0.load(Ordering::Acquire) {
        return Err("Close Dolphin before starting a game".into());
    }
    Ok(())
}

#[tauri::command]
pub(crate) fn configure_dolphin(
    app: tauri::AppHandle,
    process_state: State<'_, DolphinProcessState>,
    configure_state: State<'_, DolphinConfigureState>,
) -> Result<(), String> {
    // Held across the spawn so a match cannot start between the check and Dolphin opening.
    let active = process_state
        .0
        .lock()
        .map_err(|_| "Dolphin process state is unavailable".to_string())?;
    if active.is_some() {
        return Err("Dolphin is already running a game".into());
    }
    if configure_state.0.load(Ordering::Acquire) {
        return Err("Dolphin is already open".into());
    }
    let executable = bundled_dolphin_path()?;
    let control_dir = app
        .path()
        .app_cache_dir()
        .map_err(|error| error.to_string())?
        .join("tickets");
    fs::create_dir_all(&control_dir).map_err(|error| error.to_string())?;
    let control = create_dolphin_control(&control_dir, "configure", "configure");
    let mut child = Command::new(executable)
        .arg("--brawlback-settings-control")
        .arg(&control.path)
        .spawn()
        .map_err(|error| format!("Could not open Dolphin: {error}"))?;
    if let Ok(mut configure_control) = app.state::<DolphinConfigureControl>().0.lock() {
        *configure_control = Some(control);
    }
    configure_state.0.store(true, Ordering::Release);
    drop(active);
    let _ = app.emit("dolphin-configure-open", true);
    thread::spawn(move || {
        let _ = child.wait();
        app.state::<DolphinConfigureState>()
            .0
            .store(false, Ordering::Release);
        if let Ok(mut configure_control) = app.state::<DolphinConfigureControl>().0.lock() {
            if let Some(control) = configure_control.take() {
                let _ = fs::remove_file(&control.path);
            }
        }
        let _ = app.emit("dolphin-configure-open", false);
        let (Ok(gfx_path), Ok(main_path)) = (dolphin_gfx_ini_path(), dolphin_main_ini_path())
        else {
            return;
        };
        if let Some(settings) = read_all_live_settings(&gfx_path, &main_path) {
            let _ = app.emit("dolphin-settings", settings);
        }
        if let Some(settings) = read_all_startup_settings(&main_path, &gfx_path) {
            let _ = app.emit("dolphin-startup-settings", settings);
        }
    });
    Ok(())
}
