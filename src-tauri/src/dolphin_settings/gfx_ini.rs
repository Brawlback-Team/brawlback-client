//! Dolphin settings: GFX.ini.
//! GFX.ini is Dolphin's saved graphics config and the source of truth for these settings. These
//! functions find it and read or change one key while leaving the rest of Dolphin's file alone.

use std::{
    fs,
    path::{Path, PathBuf},
};

use super::DolphinGraphicsSettings;
use crate::{bundled_dolphin_path, default_internal_resolution, MAX_INTERNAL_RESOLUTION};

/// The bundled Dolphin is portable, so its config sits beside it like its logs do.
pub(super) fn dolphin_gfx_ini_path() -> Result<PathBuf, String> {
    Ok(bundled_dolphin_path()?
        .parent()
        .ok_or_else(|| "Could not determine the bundled Dolphin directory".to_string())?
        .join("User")
        .join("Config")
        .join("GFX.ini"))
}

fn is_ini_section(line: &str, section: &str) -> bool {
    line.trim()
        .strip_prefix('[')
        .and_then(|name| name.strip_suffix(']'))
        .is_some_and(|name| name.eq_ignore_ascii_case(section))
}

fn is_ini_key(line: &str, key: &str) -> bool {
    line.split_once('=')
        .is_some_and(|(name, _)| name.trim().eq_ignore_ascii_case(key))
}

/// A missing key is Dolphin's default. Returns None for a value the client cannot represent.
fn parse_gfx_internal_resolution(contents: &str) -> Option<u8> {
    let mut in_section = false;
    for line in contents.lines() {
        if line.trim_start().starts_with('[') {
            in_section = is_ini_section(line, "Settings");
        } else if in_section && is_ini_key(line, "InternalResolution") {
            return line
                .split_once('=')
                .and_then(|(_, value)| value.trim().parse::<u8>().ok())
                .filter(|value| *value <= MAX_INTERNAL_RESOLUTION);
        }
    }
    Some(default_internal_resolution())
}

/// Changes one key and leaves every other line of Dolphin's file as it was.
pub(super) fn set_gfx_internal_resolution(contents: &str, value: u8) -> String {
    let newline = if contents.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let entry = format!("InternalResolution = {value}");
    let mut lines: Vec<String> = contents.lines().map(str::to_string).collect();
    match lines
        .iter()
        .position(|line| is_ini_section(line, "Settings"))
    {
        Some(section) => {
            let end = lines[section + 1..]
                .iter()
                .position(|line| line.trim_start().starts_with('['))
                .map_or(lines.len(), |offset| section + 1 + offset);
            match lines[section + 1..end]
                .iter()
                .position(|line| is_ini_key(line, "InternalResolution"))
            {
                Some(offset) => lines[section + 1 + offset] = entry,
                None => lines.insert(section + 1, entry),
            }
        }
        None => {
            lines.push("[Settings]".into());
            lines.push(entry);
        }
    }
    let mut updated = lines.join(newline);
    updated.push_str(newline);
    updated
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
