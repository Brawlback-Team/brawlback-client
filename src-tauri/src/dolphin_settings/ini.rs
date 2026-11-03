//! Dolphin settings: INI files.
//! Dolphin saves its settings in INI files beside it. These functions find those files and read or
//! change one key while leaving the rest of Dolphin's file alone.

use std::{fs, path::Path, path::PathBuf};

use super::control::replace_shared_file;
use crate::bundled_dolphin_path;

/// The bundled Dolphin is portable, so its config sits beside it like its logs do.
pub(super) fn dolphin_config_path(file_name: &str) -> Result<PathBuf, String> {
    Ok(bundled_dolphin_path()?
        .parent()
        .ok_or_else(|| "Could not determine the bundled Dolphin directory".to_string())?
        .join("User")
        .join("Config")
        .join(file_name))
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

pub(super) fn ini_value<'a>(contents: &'a str, section: &str, key: &str) -> Option<&'a str> {
    let mut in_section = false;
    for line in contents.lines() {
        if line.trim_start().starts_with('[') {
            in_section = is_ini_section(line, section);
        } else if in_section && is_ini_key(line, key) {
            return line.split_once('=').map(|(_, value)| value.trim());
        }
    }
    None
}

/// Dolphin writes True or False but also reads 1 or 0. Returns None for anything else.
pub(super) fn parse_ini_bool(value: &str) -> Option<bool> {
    if value == "1" || value.eq_ignore_ascii_case("true") {
        Some(true)
    } else if value == "0" || value.eq_ignore_ascii_case("false") {
        Some(false)
    } else {
        None
    }
}

pub(super) fn ini_bool_value(value: bool) -> &'static str {
    if value {
        "True"
    } else {
        "False"
    }
}

/// Changes one key and leaves every other line of Dolphin's file as it was.
pub(super) fn set_ini_value(contents: &str, section: &str, key: &str, value: &str) -> String {
    let newline = if contents.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let entry = format!("{key} = {value}");
    let mut lines: Vec<String> = contents.lines().map(str::to_string).collect();
    match lines.iter().position(|line| is_ini_section(line, section)) {
        Some(start) => {
            let end = lines[start + 1..]
                .iter()
                .position(|line| line.trim_start().starts_with('['))
                .map_or(lines.len(), |offset| start + 1 + offset);
            match lines[start + 1..end]
                .iter()
                .position(|line| is_ini_key(line, key))
            {
                Some(offset) => lines[start + 1 + offset] = entry,
                None => lines.insert(start + 1, entry),
            }
        }
        None => {
            lines.push(format!("[{section}]"));
            lines.push(entry);
        }
    }
    let mut updated = lines.join(newline);
    updated.push_str(newline);
    updated
}

/// Applies an edit to a config file, which Dolphin may not have created yet.
pub(super) fn edit_config_file(
    path: &Path,
    edit: impl FnOnce(&str) -> String,
) -> Result<(), String> {
    let contents = match fs::read_to_string(path) {
        Ok(contents) => contents,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(error) => return Err(format!("Could not read {}: {error}", path.display())),
    };
    if let Some(directory) = path.parent() {
        fs::create_dir_all(directory).map_err(|error| error.to_string())?;
    }
    replace_shared_file(path, edit(&contents).as_bytes())
}
