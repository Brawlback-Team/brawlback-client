//! Dolphin settings: Configure Dolphin.
//! The player can open Dolphin normally from the client to change its settings. While it is open,
//! the client locks its own copies of those settings and refuses to start a game.

use std::{process::Command, sync::atomic::Ordering, thread};

use tauri::{Emitter, Manager, State};

use super::{
    commands::read_all_startup_settings,
    gfx_ini::{dolphin_gfx_ini_path, read_gfx_graphics_settings},
    main_ini::dolphin_main_ini_path,
    post_processing::available_shaders,
};
use crate::{bundled_dolphin_path, DolphinConfigureState, DolphinProcessState};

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
    let mut child = Command::new(executable)
        .spawn()
        .map_err(|error| format!("Could not open Dolphin: {error}"))?;
    configure_state.0.store(true, Ordering::Release);
    drop(active);
    let _ = app.emit("dolphin-configure-open", true);
    thread::spawn(move || {
        let _ = child.wait();
        app.state::<DolphinConfigureState>()
            .0
            .store(false, Ordering::Release);
        let _ = app.emit("dolphin-configure-open", false);
        let (Ok(gfx_path), Ok(main_path)) = (dolphin_gfx_ini_path(), dolphin_main_ini_path())
        else {
            return;
        };
        if let Some(settings) = read_gfx_graphics_settings(&gfx_path, &available_shaders()) {
            let _ = app.emit("dolphin-settings", settings);
        }
        if let Some(settings) = read_all_startup_settings(&main_path, &gfx_path) {
            let _ = app.emit("dolphin-startup-settings", settings);
        }
    });
    Ok(())
}
