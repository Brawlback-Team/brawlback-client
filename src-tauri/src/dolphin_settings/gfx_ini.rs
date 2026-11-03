//! Dolphin settings: GFX.ini.
//! GFX.ini is Dolphin's saved graphics config and the source of truth for these settings.

use std::{
    fs,
    path::{Path, PathBuf},
};

use super::{
    default_shader_compilation_mode,
    ini::{dolphin_config_path, ini_bool_value, ini_value, parse_ini_bool, set_ini_value},
    DolphinGraphicsSettings, MAX_ASPECT_RATIO, MAX_SHADER_COMPILATION_MODE,
};
use crate::{default_aspect_ratio, default_internal_resolution, MAX_INTERNAL_RESOLUTION};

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

/// A missing key is Dolphin's default. Returns None for a mode the client has no selection for.
fn parse_gfx_aspect_ratio(contents: &str) -> Option<u8> {
    match ini_value(contents, "Settings", "AspectRatio") {
        Some(value) => value
            .parse::<u8>()
            .ok()
            .filter(|value| *value <= MAX_ASPECT_RATIO),
        None => Some(default_aspect_ratio()),
    }
}

pub(super) fn set_gfx_aspect_ratio(contents: &str, value: u8) -> String {
    set_ini_value(contents, "Settings", "AspectRatio", &value.to_string())
}

/// A missing key is Dolphin's default. Returns None for a value Dolphin does not define.
fn parse_gfx_shader_compilation_mode(contents: &str) -> Option<u8> {
    match ini_value(contents, "Settings", "ShaderCompilationMode") {
        Some(value) => value
            .parse::<u8>()
            .ok()
            .filter(|value| *value <= MAX_SHADER_COMPILATION_MODE),
        None => Some(default_shader_compilation_mode()),
    }
}

pub(super) fn set_gfx_shader_compilation_mode(contents: &str, value: u8) -> String {
    set_ini_value(
        contents,
        "Settings",
        "ShaderCompilationMode",
        &value.to_string(),
    )
}

/// Dolphin only reads this when a game starts, so it syncs with the startup settings. A missing key is
/// Dolphin's default. Returns None for a value that is not a bool.
pub(super) fn parse_gfx_wait_for_shaders(contents: &str) -> Option<bool> {
    match ini_value(contents, "Settings", "WaitForShadersBeforeStarting") {
        None => Some(false),
        Some(value) => parse_ini_bool(value),
    }
}

pub(super) fn set_gfx_wait_for_shaders(contents: &str, value: bool) -> String {
    set_ini_value(
        contents,
        "Settings",
        "WaitForShadersBeforeStarting",
        ini_bool_value(value),
    )
}

pub(super) fn read_gfx_graphics_settings(path: &Path) -> Option<DolphinGraphicsSettings> {
    let contents = fs::read_to_string(path).ok()?;
    Some(DolphinGraphicsSettings {
        internal_resolution: parse_gfx_internal_resolution(&contents),
        aspect_ratio: parse_gfx_aspect_ratio(&contents),
        shader_compilation_mode: parse_gfx_shader_compilation_mode(&contents),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gfx_wait_for_shaders_reads_only_the_settings_section() {
        // System under test and validation
        assert_eq!(
            parse_gfx_wait_for_shaders("[Settings]\nWaitForShadersBeforeStarting = True\n"),
            Some(true)
        );
        assert_eq!(
            parse_gfx_wait_for_shaders("[Settings]\nWaitForShadersBeforeStarting = 0\n"),
            Some(false)
        );
        assert_eq!(
            parse_gfx_wait_for_shaders("[Hacks]\nWaitForShadersBeforeStarting = True\n"),
            Some(false)
        );
        assert_eq!(parse_gfx_wait_for_shaders(""), Some(false));
        assert_eq!(
            parse_gfx_wait_for_shaders("[Settings]\nWaitForShadersBeforeStarting = maybe\n"),
            None
        );
    }

    #[test]
    fn gfx_wait_for_shaders_edit_preserves_the_rest_of_the_file() {
        // System under test and validation
        assert_eq!(
            set_gfx_wait_for_shaders(
                "[Settings]\r\nWaitForShadersBeforeStarting = False\r\nAspectRatio = 5\r\n[Hacks]\r\nA = True\r\n",
                true
            ),
            "[Settings]\r\nWaitForShadersBeforeStarting = True\r\nAspectRatio = 5\r\n[Hacks]\r\nA = True\r\n"
        );
    }

    #[test]
    fn gfx_shader_compilation_mode_reads_dolphins_four_modes() {
        // System under test and validation
        for mode in 0..=3 {
            assert_eq!(
                parse_gfx_shader_compilation_mode(&format!(
                    "[Settings]\nShaderCompilationMode = {mode}\n"
                )),
                Some(mode)
            );
        }
        assert_eq!(
            parse_gfx_shader_compilation_mode("[Settings]\nShaderCompilationMode = 4\n"),
            None
        );
        assert_eq!(
            parse_gfx_shader_compilation_mode("[Settings]\nShaderCompilationMode = x\n"),
            None
        );
        assert_eq!(parse_gfx_shader_compilation_mode(""), Some(3));
    }

    #[test]
    fn gfx_shader_compilation_mode_edit_preserves_the_rest_of_the_file() {
        // System under test and validation
        assert_eq!(
            set_gfx_shader_compilation_mode(
                "[Settings]\r\nShaderCompilationMode = 3\r\nAspectRatio = 5\r\n[Hacks]\r\nA = True\r\n",
                2
            ),
            "[Settings]\r\nShaderCompilationMode = 2\r\nAspectRatio = 5\r\n[Hacks]\r\nA = True\r\n"
        );
    }

    #[test]
    fn gfx_aspect_ratio_reads_only_the_modes_the_client_offers() {
        // System under test and validation
        for mode in 0..=5 {
            assert_eq!(
                parse_gfx_aspect_ratio(&format!("[Settings]\nAspectRatio = {mode}\n")),
                Some(mode)
            );
        }
        assert_eq!(
            parse_gfx_aspect_ratio("[Settings]\nAspectRatio = 6\n"),
            None
        );
        assert_eq!(
            parse_gfx_aspect_ratio("[Settings]\nAspectRatio = x\n"),
            None
        );
        assert_eq!(
            parse_gfx_aspect_ratio("[Hardware]\nAspectRatio = 2\n"),
            Some(5)
        );
        assert_eq!(parse_gfx_aspect_ratio(""), Some(5));
    }

    #[test]
    fn gfx_aspect_ratio_edit_preserves_the_rest_of_the_file() {
        // System under test and validation
        assert_eq!(
            set_gfx_aspect_ratio(
                "[Settings]\r\nAspectRatio = 5\r\nInternalResolution = 3\r\n[Hacks]\r\nA = True\r\n",
                2
            ),
            "[Settings]\r\nAspectRatio = 2\r\nInternalResolution = 3\r\n[Hacks]\r\nA = True\r\n"
        );
    }

    #[test]
    fn a_custom_aspect_ratio_does_not_stop_the_resolution_syncing() {
        // Setup
        let contents = "[Settings]\nAspectRatio = 6\nInternalResolution = 3\n";

        // System under test and validation
        assert_eq!(parse_gfx_aspect_ratio(contents), None);
        assert_eq!(parse_gfx_internal_resolution(contents), Some(3));
    }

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
