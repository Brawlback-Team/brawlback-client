//! Dolphin settings: Dolphin.ini.
//! Dolphin.ini holds settings Dolphin only reads when a game starts, which never go through the
//! control file, and the volume, which does. A running Dolphin saves this file itself, so it is only
//! edited while none is open.

use std::{fs, path::Path, path::PathBuf};

use super::{
    default_audio_backend, default_volume,
    ini::{dolphin_config_path, ini_bool_value, ini_value, parse_ini_bool, set_ini_value},
    DolphinStartupSettings, MAX_VOLUME,
};

pub(super) fn dolphin_main_ini_path() -> Result<PathBuf, String> {
    dolphin_config_path("Dolphin.ini")
}

/// A missing key is Dolphin's default. Returns None for a value the client cannot represent.
fn parse_start_fullscreen(contents: &str) -> Option<bool> {
    match ini_value(contents, "Display", "Fullscreen") {
        None => Some(false),
        Some(value) => parse_ini_bool(value),
    }
}

pub(super) fn set_start_fullscreen(contents: &str, value: bool) -> String {
    set_ini_value(contents, "Display", "Fullscreen", ini_bool_value(value))
}

pub(super) fn is_supported_video_backend(value: &str) -> bool {
    matches!(value, "D3D" | "D3D12" | "Vulkan" | "OGL")
}

/// Dolphin's default depends on the platform, so a missing key says nothing the client can use.
fn parse_video_backend(contents: &str) -> Option<String> {
    ini_value(contents, "Core", "GFXBackend")
        .filter(|value| is_supported_video_backend(value))
        .map(str::to_string)
}

pub(super) fn set_video_backend(contents: &str, value: &str) -> String {
    set_ini_value(contents, "Core", "GFXBackend", value)
}

/// The backends a Windows build of Dolphin offers. OpenAL needs a DLL this build does not ship.
pub(super) fn is_supported_audio_backend(value: &str) -> bool {
    matches!(
        value,
        "Cubeb" | "WASAPI (Exclusive Mode)" | "No Audio Output"
    )
}

/// A missing key is Dolphin's default. Returns None for a backend the client has no selection for.
fn parse_audio_backend(contents: &str) -> Option<String> {
    match ini_value(contents, "DSP", "Backend") {
        None => Some(default_audio_backend()),
        Some(value) => Some(value.to_string()).filter(|value| is_supported_audio_backend(value)),
    }
}

pub(super) fn set_audio_backend(contents: &str, value: &str) -> String {
    set_ini_value(contents, "DSP", "Backend", value)
}

/// A missing key is Dolphin's default. Returns None for a value outside Dolphin's slider.
pub(super) fn parse_volume(contents: &str) -> Option<u8> {
    match ini_value(contents, "DSP", "Volume") {
        None => Some(default_volume()),
        Some(value) => value
            .parse::<u8>()
            .ok()
            .filter(|value| *value <= MAX_VOLUME),
    }
}

pub(super) fn set_volume(contents: &str, value: u8) -> String {
    set_ini_value(contents, "DSP", "Volume", &value.to_string())
}

/// Leaves out the startup settings saved in GFX.ini, which the caller fills in.
fn parse_startup_settings(contents: &str) -> DolphinStartupSettings {
    DolphinStartupSettings {
        start_fullscreen: parse_start_fullscreen(contents),
        video_backend: parse_video_backend(contents),
        audio_backend: parse_audio_backend(contents),
        ..Default::default()
    }
}

pub(super) fn read_startup_settings(path: &Path) -> Option<DolphinStartupSettings> {
    Some(parse_startup_settings(&fs::read_to_string(path).ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audio_backend_reads_only_the_backends_the_client_offers() {
        // System under test and validation
        assert_eq!(
            parse_audio_backend("[DSP]\nBackend = WASAPI (Exclusive Mode)\n").as_deref(),
            Some("WASAPI (Exclusive Mode)")
        );
        assert_eq!(parse_audio_backend("").as_deref(), Some("Cubeb"));
        assert_eq!(parse_audio_backend("[DSP]\nBackend = OpenAL\n"), None);
    }

    #[test]
    fn volume_reads_dolphins_slider_range() {
        // System under test and validation
        assert_eq!(parse_volume("[DSP]\nVolume = 55\n"), Some(55));
        assert_eq!(parse_volume(""), Some(10));
        assert_eq!(parse_volume("[DSP]\nVolume = 101\n"), None);
        assert_eq!(
            set_volume("[DSP]\r\nVolume = 10\r\n", 40),
            "[DSP]\r\nVolume = 40\r\n"
        );
    }

    #[test]
    fn start_fullscreen_reads_only_the_display_section() {
        // Setup
        let contents = "[Core]\r\nFullscreen = True\r\n[Display]\r\nFullscreen = False\r\n";
        // System under test and validation
        assert_eq!(parse_start_fullscreen(contents), Some(false));
        assert_eq!(
            parse_start_fullscreen("[Display]\nFullscreen = True"),
            Some(true)
        );
        assert_eq!(
            parse_start_fullscreen("[Display]\nFullscreen = 1"),
            Some(true)
        );
        assert_eq!(
            parse_start_fullscreen("[Display]\nRenderToMain = True"),
            Some(false)
        );
        assert_eq!(parse_start_fullscreen(""), Some(false));
        assert_eq!(
            parse_start_fullscreen("[Display]\nFullscreen = maybe"),
            None
        );
    }

    #[test]
    fn video_backend_reads_only_the_backends_the_client_offers() {
        // System under test and validation
        for backend in ["D3D", "D3D12", "Vulkan", "OGL"] {
            assert_eq!(
                parse_video_backend(&format!("[Core]\nGFXBackend = {backend}\n")).as_deref(),
                Some(backend)
            );
        }
        assert_eq!(parse_video_backend("[Display]\nGFXBackend = OGL\n"), None);
        assert_eq!(parse_video_backend("[Core]\nGFXBackend = Null\n"), None);
        assert_eq!(
            parse_video_backend("[Core]\nGFXBackend = Software Renderer\n"),
            None
        );
        assert_eq!(parse_video_backend(""), None);
    }

    #[test]
    fn video_backend_edit_preserves_the_rest_of_the_file() {
        // System under test and validation
        assert_eq!(
            set_video_backend(
                "[Core]\r\nCPUThread = True\r\nGFXBackend = D3D\r\n[Display]\r\nFullscreen = True\r\n",
                "Vulkan"
            ),
            "[Core]\r\nCPUThread = True\r\nGFXBackend = Vulkan\r\n[Display]\r\nFullscreen = True\r\n"
        );
        assert_eq!(set_video_backend("", "OGL"), "[Core]\nGFXBackend = OGL\n");
    }

    #[test]
    fn an_unsupported_value_does_not_stop_the_other_settings_syncing() {
        // Setup
        let contents = "[Core]\nGFXBackend = Null\n[Display]\nFullscreen = True\n";

        // System under test
        let settings = parse_startup_settings(contents);

        // Validation
        assert_eq!(settings.start_fullscreen, Some(true));
        assert_eq!(settings.video_backend, None);
    }

    #[test]
    fn start_fullscreen_edit_preserves_the_rest_of_the_file() {
        // System under test and validation
        assert_eq!(
            set_start_fullscreen(
                "[Core]\r\nCPUThread = True\r\n[Display]\r\nFullscreen = False\r\nRenderToMain = False\r\n",
                true
            ),
            "[Core]\r\nCPUThread = True\r\n[Display]\r\nFullscreen = True\r\nRenderToMain = False\r\n"
        );
        assert_eq!(
            set_start_fullscreen("[Core]\nCPUThread = True\n", true),
            "[Core]\nCPUThread = True\n[Display]\nFullscreen = True\n"
        );
        assert_eq!(
            set_start_fullscreen("", false),
            "[Display]\nFullscreen = False\n"
        );
    }
}
