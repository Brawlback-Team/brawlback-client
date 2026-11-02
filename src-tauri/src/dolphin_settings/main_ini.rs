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

pub(super) fn read_startup_settings(path: &Path) -> Option<DolphinStartupSettings> {
    let contents = fs::read_to_string(path).ok()?;
    Some(DolphinStartupSettings {
        start_fullscreen: parse_start_fullscreen(&contents)?,
    })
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
