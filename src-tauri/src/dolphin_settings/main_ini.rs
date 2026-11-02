//! Dolphin settings: Dolphin.ini.
//! Dolphin.ini holds settings Dolphin only reads when a game starts, so they never go through the
//! control file. A running Dolphin saves this file itself, so it is only edited while none is open.

use std::{fs, path::Path, path::PathBuf};

use super::{
    ini::{dolphin_config_path, ini_value, set_ini_value},
    DolphinStartupSettings,
};

pub(super) fn dolphin_main_ini_path() -> Result<PathBuf, String> {
    dolphin_config_path("Dolphin.ini")
}

/// A missing key is Dolphin's default. Returns None for a value the client cannot represent.
fn parse_start_fullscreen(contents: &str) -> Option<bool> {
    match ini_value(contents, "Display", "Fullscreen") {
        None => Some(false),
        Some(value) if value == "1" || value.eq_ignore_ascii_case("true") => Some(true),
        Some(value) if value == "0" || value.eq_ignore_ascii_case("false") => Some(false),
        Some(_) => None,
    }
}

pub(super) fn set_start_fullscreen(contents: &str, value: bool) -> String {
    let value = if value { "True" } else { "False" };
    set_ini_value(contents, "Display", "Fullscreen", value)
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

fn parse_startup_settings(contents: &str) -> DolphinStartupSettings {
    DolphinStartupSettings {
        start_fullscreen: parse_start_fullscreen(contents),
        video_backend: parse_video_backend(contents),
    }
}

pub(super) fn read_startup_settings(path: &Path) -> Option<DolphinStartupSettings> {
    Some(parse_startup_settings(&fs::read_to_string(path).ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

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
