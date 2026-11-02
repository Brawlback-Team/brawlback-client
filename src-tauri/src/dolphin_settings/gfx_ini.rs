//! Dolphin settings: GFX.ini.
//! GFX.ini is Dolphin's saved graphics config and the source of truth for these settings.

use std::{
    fs,
    path::{Path, PathBuf},
};

use super::{
    ini::{dolphin_config_path, ini_value, set_ini_value},
    DolphinGraphicsSettings,
};
use crate::{default_internal_resolution, MAX_INTERNAL_RESOLUTION};

pub(super) fn dolphin_gfx_ini_path() -> Result<PathBuf, String> {
    dolphin_config_path("GFX.ini")
}

/// A missing key is Dolphin's default. Returns None for a value the client cannot represent.
fn parse_gfx_internal_resolution(contents: &str) -> Option<u8> {
    match ini_value(contents, "Settings", "InternalResolution") {
        Some(value) => value
            .parse::<u8>()
            .ok()
            .filter(|value| *value <= MAX_INTERNAL_RESOLUTION),
        None => Some(default_internal_resolution()),
    }
}

pub(super) fn set_gfx_internal_resolution(contents: &str, value: u8) -> String {
    set_ini_value(
        contents,
        "Settings",
        "InternalResolution",
        &value.to_string(),
    )
}

pub(super) fn read_gfx_graphics_settings(path: &Path) -> Option<DolphinGraphicsSettings> {
    let contents = fs::read_to_string(path).ok()?;
    Some(DolphinGraphicsSettings {
        internal_resolution: parse_gfx_internal_resolution(&contents)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gfx_internal_resolution_reads_only_the_settings_section() {
        // Setup
        let contents =
            "[Hardware]\r\nInternalResolution = 9\r\n[Settings]\r\nInternalResolution = 3\r\n";
        // System under test and validation
        assert_eq!(parse_gfx_internal_resolution(contents), Some(3));
        assert_eq!(
            parse_gfx_internal_resolution("[Settings]\nInternalResolution = 0"),
            Some(0)
        );
        assert_eq!(
            parse_gfx_internal_resolution("[Settings]\nAspectRatio = 1"),
            Some(1)
        );
        assert_eq!(parse_gfx_internal_resolution(""), Some(1));
        assert_eq!(
            parse_gfx_internal_resolution("[Settings]\nInternalResolution = 13"),
            None
        );
        assert_eq!(
            parse_gfx_internal_resolution("[Settings]\nInternalResolution = x"),
            None
        );
    }

    #[test]
    fn gfx_internal_resolution_edit_preserves_the_rest_of_the_file() {
        // System under test and validation
        assert_eq!(
            set_gfx_internal_resolution(
                "[Hardware]\r\nVSync = True\r\n[Settings]\r\nAspectRatio = 1\r\nInternalResolution = 3\r\n[Hacks]\r\nA = True\r\n",
                4
            ),
            "[Hardware]\r\nVSync = True\r\n[Settings]\r\nAspectRatio = 1\r\nInternalResolution = 4\r\n[Hacks]\r\nA = True\r\n"
        );
        assert_eq!(
            set_gfx_internal_resolution("[Settings]\nAspectRatio = 1\n[Hacks]\nA = 1\n", 2),
            "[Settings]\nInternalResolution = 2\nAspectRatio = 1\n[Hacks]\nA = 1\n"
        );
        assert_eq!(
            set_gfx_internal_resolution("[Hacks]\nA = 1\n", 0),
            "[Hacks]\nA = 1\n[Settings]\nInternalResolution = 0\n"
        );
        assert_eq!(
            set_gfx_internal_resolution("", 2),
            "[Settings]\nInternalResolution = 2\n"
        );
    }
}
