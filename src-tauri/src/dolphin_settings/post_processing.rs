//! Dolphin settings: post-processing shaders.
//! Dolphin lists every .glsl file in its Sys and User shader folders. The client offers the same
//! list, less the shaders that have options, since it has no window to configure them.

use std::{fs, path::Path, path::PathBuf};

use super::ini::dolphin_config_path;
use crate::bundled_dolphin_path;

/// Dolphin's own pass, which it leaves out of its list.
const DEFAULT_SHADER_NAME: &str = "default_pre_post_process";

fn shader_folders() -> Vec<PathBuf> {
    let mut folders = Vec::new();
    if let Some(dolphin_dir) = bundled_dolphin_path()
        .ok()
        .and_then(|path| path.parent().map(Path::to_path_buf))
    {
        folders.push(dolphin_dir.join("Sys").join("Shaders"));
    }
    // User/Config/<file> is beside User/Shaders.
    if let Some(user_dir) = dolphin_config_path("")
        .ok()
        .and_then(|path| path.parent().and_then(Path::parent).map(Path::to_path_buf))
    {
        folders.push(user_dir.join("Shaders"));
    }
    folders
}

/// Matches Dolphin, which counts every section inside the configuration block as an option.
fn has_options(code: &str) -> bool {
    let Some(start) = code.find("[configuration]") else {
        return false;
    };
    let block = &code[start + "[configuration]".len()..];
    let Some(end) = block.find("[/configuration]") else {
        return false;
    };
    block[..end]
        .lines()
        .any(|line| line.starts_with('[') && line.contains(']'))
}

fn shaders_in(folders: &[PathBuf]) -> Vec<String> {
    let mut shaders: Vec<String> = folders
        .iter()
        .filter_map(|folder| fs::read_dir(folder).ok())
        .flatten()
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("glsl"))
        })
        .filter(|path| fs::read_to_string(path).is_ok_and(|code| !has_options(&code)))
        .filter_map(|path| Some(path.file_stem()?.to_str()?.to_string()))
        .filter(|name| name != DEFAULT_SHADER_NAME)
        .collect();
    shaders.sort_by_key(|name| name.to_lowercase());
    shaders.dedup();
    shaders
}

/// The shaders the client offers, by file name without .glsl.
pub(super) fn available_shaders() -> Vec<String> {
    shaders_in(&shader_folders())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shader_with_options_is_left_out() {
        // Setup
        let folder =
            std::env::temp_dir().join(format!("brawlback-post-processing-{}", std::process::id()));
        fs::create_dir_all(&folder).expect("create shader folder");
        fs::write(folder.join("plain.glsl"), "void main() {}").expect("write shader");
        fs::write(
            folder.join("configurable.glsl"),
            "/*\n[configuration]\n[OptionBool]\nGUIName = A\n[/configuration]\n*/\n",
        )
        .expect("write shader");
        fs::write(
            folder.join("Empty.glsl"),
            "/*\n[configuration]\n[/configuration]\n*/\n",
        )
        .expect("write shader");
        fs::write(folder.join(format!("{DEFAULT_SHADER_NAME}.glsl")), "").expect("write shader");
        fs::write(folder.join("notes.txt"), "").expect("write file");

        // System under test
        let shaders = shaders_in(&[folder.clone(), folder.clone()]);

        // Validation
        assert_eq!(shaders, vec!["Empty".to_string(), "plain".to_string()]);
        let _ = fs::remove_dir_all(folder);
    }
}
