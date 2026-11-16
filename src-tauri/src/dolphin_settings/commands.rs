//! Dolphin settings: what the UI calls.
//! The commands read and change settings through whichever path fits: the control file during a
//! game, or the INI files when no game is running. The watcher reports INI saves made outside a game.

use std::{fs, path::Path, sync::atomic::Ordering, thread, time::Duration};

use tauri::{Emitter, Manager, State};

use super::{configure::DolphinConfigureControl, MAX_VOLUME};
use super::{
    control::write_dolphin_control,
    gfx_ini::{
        dolphin_gfx_ini_path, parse_gfx_custom_textures, parse_gfx_wait_for_shaders,
        read_gfx_graphics_settings, set_gfx_anti_aliasing, set_gfx_aspect_ratio,
        set_gfx_custom_textures, set_gfx_internal_resolution, set_gfx_on_screen_display,
        set_gfx_post_processing_shader, set_gfx_shader_compilation_mode, set_gfx_texture_filtering,
        set_gfx_wait_for_shaders,
    },
    ini::edit_config_file,
    main_ini::{
        dolphin_main_ini_path, is_supported_audio_backend, is_supported_video_backend,
        parse_volume, read_startup_settings, set_audio_backend, set_start_fullscreen,
        set_video_backend, set_volume,
    },
    post_processing::available_shaders,
    AntiAliasing, DolphinGraphicsSettings, DolphinStartupSettings, OnScreenDisplayToggle,
    TextureFiltering, MAX_ASPECT_RATIO, MAX_SHADER_COMPILATION_MODE,
};
use crate::{DolphinConfigureState, DolphinProcessState, MAX_INTERNAL_RESOLUTION};

/// Most live settings are in GFX.ini, but the volume is in Dolphin.ini. Returns None only when
/// neither file can be read.
pub(super) fn read_all_live_settings(
    gfx_path: &Path,
    main_path: &Path,
) -> Option<DolphinGraphicsSettings> {
    let volume = fs::read_to_string(main_path)
        .ok()
        .map(|contents| parse_volume(&contents));
    let mut settings = match read_gfx_graphics_settings(gfx_path, &available_shaders()) {
        Some(settings) => settings,
        None if volume.is_some() => DolphinGraphicsSettings::default(),
        None => return None,
    };
    if let Some(volume) = volume {
        settings.volume = volume;
    }
    Some(settings)
}

#[tauri::command]
pub(crate) fn read_dolphin_graphics_settings() -> Result<Option<DolphinGraphicsSettings>, String> {
    Ok(read_all_live_settings(
        &dolphin_gfx_ini_path()?,
        &dolphin_main_ini_path()?,
    ))
}

#[tauri::command]
pub(crate) fn list_dolphin_post_processing_shaders() -> Vec<String> {
    available_shaders()
}

/// A running managed Dolphin applies the change live and saves GFX.ini itself; it would overwrite a
/// direct edit. With no Dolphin running, GFX.ini is the place to change.
fn change_graphics_setting(
    process_state: &DolphinProcessState,
    configure_state: &DolphinConfigureState,
    settings: DolphinGraphicsSettings,
    edit: impl FnOnce(&str) -> String,
) -> Result<(), String> {
    if configure_state.0.load(Ordering::Acquire) {
        return Err("Close Dolphin to change this here".into());
    }
    let active = process_state
        .0
        .lock()
        .map_err(|_| "Dolphin process state is unavailable".to_string())?
        .clone();
    if let Some(active) = active {
        return write_dolphin_control(&active.control, settings);
    }
    edit_config_file(&dolphin_gfx_ini_path()?, edit)
}

#[tauri::command]
pub(crate) fn set_dolphin_internal_resolution(
    process_state: State<'_, DolphinProcessState>,
    configure_state: State<'_, DolphinConfigureState>,
    internal_resolution: u8,
) -> Result<(), String> {
    if internal_resolution > MAX_INTERNAL_RESOLUTION {
        return Err("The selected internal resolution is invalid".into());
    }
    let settings = DolphinGraphicsSettings {
        internal_resolution: Some(internal_resolution),
        ..Default::default()
    };
    change_graphics_setting(&process_state, &configure_state, settings, |contents| {
        set_gfx_internal_resolution(contents, internal_resolution)
    })
}

#[tauri::command]
pub(crate) fn set_dolphin_aspect_ratio(
    process_state: State<'_, DolphinProcessState>,
    configure_state: State<'_, DolphinConfigureState>,
    aspect_ratio: u8,
) -> Result<(), String> {
    if aspect_ratio > MAX_ASPECT_RATIO {
        return Err("The selected aspect ratio is invalid".into());
    }
    let settings = DolphinGraphicsSettings {
        aspect_ratio: Some(aspect_ratio),
        ..Default::default()
    };
    change_graphics_setting(&process_state, &configure_state, settings, |contents| {
        set_gfx_aspect_ratio(contents, aspect_ratio)
    })
}

#[tauri::command]
pub(crate) fn set_dolphin_shader_compilation_mode(
    process_state: State<'_, DolphinProcessState>,
    configure_state: State<'_, DolphinConfigureState>,
    shader_compilation_mode: u8,
) -> Result<(), String> {
    if shader_compilation_mode > MAX_SHADER_COMPILATION_MODE {
        return Err("The selected shader compilation mode is invalid".into());
    }
    let settings = DolphinGraphicsSettings {
        shader_compilation_mode: Some(shader_compilation_mode),
        ..Default::default()
    };
    change_graphics_setting(&process_state, &configure_state, settings, |contents| {
        set_gfx_shader_compilation_mode(contents, shader_compilation_mode)
    })
}

#[tauri::command]
pub(crate) fn set_dolphin_anti_aliasing(
    process_state: State<'_, DolphinProcessState>,
    configure_state: State<'_, DolphinConfigureState>,
    anti_aliasing: AntiAliasing,
) -> Result<(), String> {
    if !anti_aliasing.is_representable() {
        return Err("The selected anti-aliasing is invalid".into());
    }
    let settings = DolphinGraphicsSettings {
        anti_aliasing: Some(anti_aliasing),
        ..Default::default()
    };
    change_graphics_setting(&process_state, &configure_state, settings, |contents| {
        set_gfx_anti_aliasing(contents, anti_aliasing)
    })
}

#[tauri::command]
pub(crate) fn set_dolphin_texture_filtering(
    process_state: State<'_, DolphinProcessState>,
    configure_state: State<'_, DolphinConfigureState>,
    texture_filtering: TextureFiltering,
) -> Result<(), String> {
    if !texture_filtering.is_representable() {
        return Err("The selected texture filtering is invalid".into());
    }
    let settings = DolphinGraphicsSettings {
        texture_filtering: Some(texture_filtering),
        ..Default::default()
    };
    change_graphics_setting(&process_state, &configure_state, settings, |contents| {
        set_gfx_texture_filtering(contents, texture_filtering)
    })
}

/// An empty name turns post-processing off.
#[tauri::command]
pub(crate) fn set_dolphin_post_processing_shader(
    process_state: State<'_, DolphinProcessState>,
    configure_state: State<'_, DolphinConfigureState>,
    post_processing_shader: String,
) -> Result<(), String> {
    if !post_processing_shader.is_empty() && !available_shaders().contains(&post_processing_shader)
    {
        return Err("The selected post-processing effect is unavailable".into());
    }
    let settings = DolphinGraphicsSettings {
        post_processing_shader: Some(post_processing_shader.clone()),
        ..Default::default()
    };
    change_graphics_setting(&process_state, &configure_state, settings, |contents| {
        set_gfx_post_processing_shader(contents, &post_processing_shader)
    })
}

#[tauri::command]
pub(crate) fn set_dolphin_on_screen_display(
    process_state: State<'_, DolphinProcessState>,
    configure_state: State<'_, DolphinConfigureState>,
    toggle: OnScreenDisplayToggle,
    enabled: bool,
) -> Result<(), String> {
    let mut settings = DolphinGraphicsSettings::default();
    *settings.on_screen_display_mut(toggle) = Some(enabled);
    change_graphics_setting(&process_state, &configure_state, settings, |contents| {
        set_gfx_on_screen_display(contents, toggle, enabled)
    })
}

/// Unlike the other live settings, Configure Dolphin applies this one too, through its own control
/// file.
#[tauri::command]
pub(crate) fn set_dolphin_volume(
    process_state: State<'_, DolphinProcessState>,
    configure_state: State<'_, DolphinConfigureState>,
    configure_control: State<'_, DolphinConfigureControl>,
    volume: u8,
) -> Result<(), String> {
    if volume > MAX_VOLUME {
        return Err("The selected volume is invalid".into());
    }
    let settings = DolphinGraphicsSettings {
        volume: Some(volume),
        ..Default::default()
    };
    if configure_state.0.load(Ordering::Acquire) {
        let control = configure_control
            .0
            .lock()
            .map_err(|_| "Dolphin's control file is unavailable".to_string())?
            .clone();
        return match control {
            Some(control) => write_dolphin_control(&control, settings),
            None => Err("Close Dolphin to change this here".into()),
        };
    }
    let active = process_state
        .0
        .lock()
        .map_err(|_| "Dolphin process state is unavailable".to_string())?
        .clone();
    if let Some(active) = active {
        return write_dolphin_control(&active.control, settings);
    }
    edit_config_file(&dolphin_main_ini_path()?, |contents| {
        set_volume(contents, volume)
    })
}

/// Most startup settings are in Dolphin.ini, but a few are in GFX.ini. Returns None only when
/// neither file can be read.
pub(super) fn read_all_startup_settings(
    main_path: &Path,
    gfx_path: &Path,
) -> Option<DolphinStartupSettings> {
    let gfx_contents = fs::read_to_string(gfx_path).ok();
    let mut settings = match read_startup_settings(main_path) {
        Some(settings) => settings,
        None if gfx_contents.is_some() => DolphinStartupSettings::default(),
        None => return None,
    };
    if let Some(contents) = gfx_contents {
        settings.wait_for_shaders_before_starting = parse_gfx_wait_for_shaders(&contents);
        settings.load_custom_textures = parse_gfx_custom_textures(&contents);
    }
    Some(settings)
}

#[tauri::command]
pub(crate) fn read_dolphin_startup_settings() -> Result<Option<DolphinStartupSettings>, String> {
    Ok(read_all_startup_settings(
        &dolphin_main_ini_path()?,
        &dolphin_gfx_ini_path()?,
    ))
}

/// Refused while any Dolphin is open, because it would overwrite the edit when it saves.
fn edit_startup_setting(
    process_state: &DolphinProcessState,
    configure_state: &DolphinConfigureState,
    path: &Path,
    edit: impl FnOnce(&str) -> String,
) -> Result<(), String> {
    if configure_state.0.load(Ordering::Acquire) {
        return Err("Close Dolphin to change this here".into());
    }
    // Held across the edit so a match cannot start between the check and the write.
    let active = process_state
        .0
        .lock()
        .map_err(|_| "Dolphin process state is unavailable".to_string())?;
    if active.is_some() {
        return Err("Can't be changed during a game".into());
    }
    edit_config_file(path, edit)
}

#[tauri::command]
pub(crate) fn set_dolphin_start_fullscreen(
    process_state: State<'_, DolphinProcessState>,
    configure_state: State<'_, DolphinConfigureState>,
    start_fullscreen: bool,
) -> Result<(), String> {
    edit_startup_setting(
        &process_state,
        &configure_state,
        &dolphin_main_ini_path()?,
        |contents| set_start_fullscreen(contents, start_fullscreen),
    )
}

#[tauri::command]
pub(crate) fn set_dolphin_wait_for_shaders(
    process_state: State<'_, DolphinProcessState>,
    configure_state: State<'_, DolphinConfigureState>,
    wait_for_shaders: bool,
) -> Result<(), String> {
    edit_startup_setting(
        &process_state,
        &configure_state,
        &dolphin_gfx_ini_path()?,
        |contents| set_gfx_wait_for_shaders(contents, wait_for_shaders),
    )
}

#[tauri::command]
pub(crate) fn set_dolphin_load_custom_textures(
    process_state: State<'_, DolphinProcessState>,
    configure_state: State<'_, DolphinConfigureState>,
    load_custom_textures: bool,
) -> Result<(), String> {
    edit_startup_setting(
        &process_state,
        &configure_state,
        &dolphin_gfx_ini_path()?,
        |contents| set_gfx_custom_textures(contents, load_custom_textures),
    )
}

#[tauri::command]
pub(crate) fn set_dolphin_video_backend(
    process_state: State<'_, DolphinProcessState>,
    configure_state: State<'_, DolphinConfigureState>,
    video_backend: String,
) -> Result<(), String> {
    if !is_supported_video_backend(&video_backend) {
        return Err("The selected video backend is invalid".into());
    }
    edit_startup_setting(
        &process_state,
        &configure_state,
        &dolphin_main_ini_path()?,
        |contents| set_video_backend(contents, &video_backend),
    )
}

#[tauri::command]
pub(crate) fn set_dolphin_audio_backend(
    process_state: State<'_, DolphinProcessState>,
    configure_state: State<'_, DolphinConfigureState>,
    audio_backend: String,
) -> Result<(), String> {
    if !is_supported_audio_backend(&audio_backend) {
        return Err("The selected audio backend is invalid".into());
    }
    edit_startup_setting(
        &process_state,
        &configure_state,
        &dolphin_main_ini_path()?,
        |contents| set_audio_backend(contents, &audio_backend),
    )
}

/// Picks up saves from a Dolphin the client has no channel to. A managed session reports through
/// its status file instead, so the baseline stays put until it exits and its final save is seen.
pub(crate) fn watch_dolphin_settings(app: tauri::AppHandle) {
    let (Ok(gfx_path), Ok(main_path)) = (dolphin_gfx_ini_path(), dolphin_main_ini_path()) else {
        return;
    };
    let modified = |path: &Path| fs::metadata(path).and_then(|file| file.modified()).ok();
    thread::spawn(move || {
        let mut gfx_baseline = modified(&gfx_path);
        let mut main_baseline = modified(&main_path);
        loop {
            thread::sleep(Duration::from_secs(1));
            let managed_session_active = app
                .state::<DolphinProcessState>()
                .0
                .lock()
                .map_or(true, |active| active.is_some());
            if managed_session_active {
                continue;
            }
            let gfx_current = modified(&gfx_path);
            let gfx_changed = gfx_current != gfx_baseline;
            if gfx_changed {
                gfx_baseline = gfx_current;
            }
            let main_current = modified(&main_path);
            let main_changed = main_current != main_baseline;
            if main_changed {
                main_baseline = main_current;
            }
            // Each file holds some of both kinds of setting.
            if gfx_changed || main_changed {
                if let Some(settings) = read_all_live_settings(&gfx_path, &main_path) {
                    let _ = app.emit("dolphin-settings", settings);
                }
                if let Some(settings) = read_all_startup_settings(&main_path, &gfx_path) {
                    let _ = app.emit("dolphin-startup-settings", settings);
                }
            }
        }
    });
}
