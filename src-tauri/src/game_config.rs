//! Game definitions loaded from `game.json` manifests.
//!
//! `GameConfigs` ships with the client and is replaced by every update, so the client treats it as
//! read-only. `UserGameConfigs` holds configs created in the client's editor and is never touched
//! by updates. A launcher config is a complete game: it names the file Dolphin boots, the base disc
//! that file chain-loads, and the matchmaking key peers queue under. A disc config adjusts a game
//! from Dolphin's game list, which keeps its own game-list identity as its matchmaking key.

use crate::write_file_atomic;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    fs,
    io::{self, Read, Write},
    path::{Component, Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

pub const BUNDLED_ROOT_NAME: &str = "GameConfigs";
pub const USER_ROOT_NAME: &str = "UserGameConfigs";
const MANIFEST_FILE: &str = "game.json";
const GECKO_CODES_FILE: &str = "codes.ini";
const MAX_GECKO_CODES_BYTES: usize = 1024 * 1024;
const MAX_KEY_BYTES: usize = 256;
const MAX_TEXT_CHARACTERS: usize = 64;
const MAX_BASE_DISC_IDS: usize = 16;
/// The server accepts at most this many known-good hashes in one queue request.
pub const MAX_KNOWN_GOOD_HASHES: usize = 32;
const CURRENT_SCHEMA_VERSION: u32 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[repr(u8)]
#[serde(rename_all = "snake_case")]
pub enum GameConfigFrameBoundary {
    BrawlHook = 0,
    ViBeginField = 1,
    ViEndField = 2,
    ViNewField = 3,
    ViPreNewField = 4,
    ViPreSiPoll = 5,
}

impl GameConfigFrameBoundary {
    pub const fn as_ticket_value(self) -> u8 {
        self as u8
    }
}

pub const DEFAULT_FRAME_BOUNDARY: u8 = GameConfigFrameBoundary::ViPreSiPoll.as_ticket_value();

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GameConfigSaveType {
    GamecubeMemoryCard,
    WiiNand,
    WiiDataBin,
}

impl GameConfigSaveType {
    fn description(self) -> &'static str {
        match self {
            Self::GamecubeMemoryCard => "GameCube memory card",
            Self::WiiNand => "Wii NAND folder",
            Self::WiiDataBin => "Wii data.bin save",
        }
    }

    fn is_directory(self) -> bool {
        matches!(self, Self::WiiNand)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GameConfigSave {
    #[serde(rename = "type")]
    pub kind: GameConfigSaveType,
    pub path: String,
}

/// The file a launcher config boots: `path` lives inside the config folder, while `bundled` names a
/// file in the bundled Dolphin's `User/Launcher` folder.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GameConfigLauncher {
    Path(String),
    Bundled(String),
}

/// A file the player selects during setup instead of one shipped inside the config.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GameConfigUserFile {
    ProjectPlusSd,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GameConfigUserFileRef {
    pub user_file: GameConfigUserFile,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum GameConfigSdCard {
    Path(String),
    UserFile(GameConfigUserFileRef),
}

fn is_false(value: &bool) -> bool {
    !*value
}

/// What a config describes. A Brawl mod is vanilla Brawl or anything built on it (launchers, SD
/// cards, modded ISOs) and may use Brawl-specific options. A game is any other disc.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GameConfigType {
    Game,
    BrawlMod,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GameConfigManifest {
    pub schema_version: u32,
    #[serde(rename = "type", default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<GameConfigType>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    pub game_id: String,
    pub revision: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub launcher: Option<GameConfigLauncher>,
    /// The file Play offline boots. Without one, offline play boots `launcher`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offline_launcher: Option<GameConfigLauncher>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub base_disc: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame_boundary: Option<GameConfigFrameBoundary>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gecko_codes: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sd_card: Option<GameConfigSdCard>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub save: Option<GameConfigSave>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub controller_tags: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replay_folder: Option<String>,
    /// MD5s of discs that play together with this config, as Dolphin's Verify tab computes them
    /// and Redump lists them: the disc a game config boots, or the base disc a launcher loads.
    /// Matchmaking pairs two players when each one's list accepts the other's disc.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub known_good_hashes: Vec<String>,
}

/// A disc hash is a lowercase hex MD5 digest, as Dolphin and Redump spell it.
pub fn is_disc_hash(hash: &str) -> bool {
    hash.len() == 32
        && hash
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

pub fn validate_game_config_identity(game_id: &str) -> Result<(), String> {
    if game_id.is_empty()
        || game_id.len() > 96
        || !game_id
            .bytes()
            .all(|byte| byte.is_ascii_graphic() || byte == b' ')
    {
        return Err("game_id must contain 1-96 printable ASCII characters".into());
    }
    Ok(())
}

fn validate_display_text(value: &str, field: &str) -> Result<(), String> {
    if value.trim().is_empty()
        || value.trim() != value
        || value.chars().count() > MAX_TEXT_CHARACTERS
        || value.chars().any(char::is_control)
    {
        return Err(format!(
            "{field} must be 1-{MAX_TEXT_CHARACTERS} characters without surrounding spaces"
        ));
    }
    Ok(())
}

/// A single file or folder name that is safe to join onto a directory on every platform.
fn is_plain_file_name(value: &str) -> bool {
    let mut components = Path::new(value).components();
    matches!(components.next(), Some(Component::Normal(_)))
        && components.next().is_none()
        && !value.starts_with('.')
        && !value.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|'])
}

fn is_launcher_file_name(file_name: &str) -> bool {
    Path::new(file_name)
        .extension()
        .and_then(|value| value.to_str())
        .is_some_and(|value| value.eq_ignore_ascii_case("dol") || value.eq_ignore_ascii_case("elf"))
}

/// The game ID Dolphin assigns to a DOL or ELF file (`SConfig::MakeGameID`).
pub fn launcher_game_id(file_name: &str) -> String {
    match file_name.rfind('.') {
        Some(dot) => format!("ID-{}", &file_name[..dot]),
        None => format!("ID-{file_name}"),
    }
}

/// Dolphin lists a DOL or ELF with the banner in `<launcher name>.png` and the title in
/// `<launcher name>.xml` beside it, so these files travel with the launcher they describe.
const LAUNCHER_COMPANION_EXTENSIONS: [&str; 2] = ["png", "xml"];

/// The banner and metadata files beside `launcher`, named exactly like it.
fn launcher_companions(launcher: &Path) -> Vec<PathBuf> {
    LAUNCHER_COMPANION_EXTENSIONS
        .iter()
        .map(|extension| launcher.with_extension(extension))
        .filter(|path| path.is_file())
        .collect()
}

impl GameConfigLauncher {
    fn file_name(&self) -> Option<&str> {
        match self {
            Self::Path(path) => Path::new(path).file_name().and_then(|name| name.to_str()),
            Self::Bundled(name) => Some(name.as_str()),
        }
    }
}

impl GameConfigManifest {
    /// The matchmaking key of a launcher config. Disc configs use their game-list entry's key.
    pub fn effective_key(&self) -> Option<String> {
        self.launcher.as_ref()?;
        Some(
            self.key
                .clone()
                .unwrap_or_else(|| format!("config:{}:{}", self.game_id, self.revision)),
        )
    }

    /// Schema 1 predates config types; only Brawl mods used SD cards then.
    pub fn category(&self) -> GameConfigType {
        self.kind.unwrap_or(if self.sd_card.is_some() {
            GameConfigType::BrawlMod
        } else {
            GameConfigType::Game
        })
    }

    /// What this config claims; two configs may not claim the same thing.
    fn claim(&self) -> String {
        match self.effective_key() {
            Some(key) => format!("matchmaking key \"{key}\""),
            None => format!("game {} revision {}", self.game_id, self.revision),
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        match self.schema_version {
            1 => {
                if self.kind.is_some()
                    || self.name.is_some()
                    || self.key.is_some()
                    || self.launcher.is_some()
                    || self.offline_launcher.is_some()
                    || !self.base_disc.is_empty()
                    || matches!(self.sd_card, Some(GameConfigSdCard::UserFile(_)))
                    || self.controller_tags
                    || self.replay_folder.is_some()
                    || !self.known_good_hashes.is_empty()
                {
                    return Err(
                        "schema_version 1 does not support type, name, key, launcher, \
                                offline_launcher, base_disc, \
                                user-file SD cards, controller_tags, replay_folder, or \
                                known_good_hashes"
                            .into(),
                    );
                }
            }
            CURRENT_SCHEMA_VERSION => {
                if self.kind.is_none() {
                    return Err("type must be \"game\" or \"brawl_mod\"".into());
                }
            }
            other => return Err(format!("Unsupported schema_version {other}")),
        }
        validate_game_config_identity(&self.game_id)?;
        if let Some(name) = &self.name {
            validate_display_text(name, "name")?;
        }
        if self.category() == GameConfigType::Game {
            let brawl_options = [
                ("launcher", self.launcher.is_some()),
                ("offline_launcher", self.offline_launcher.is_some()),
                ("key", self.key.is_some()),
                ("base_disc", !self.base_disc.is_empty()),
                ("sd_card", self.sd_card.is_some()),
                ("controller_tags", self.controller_tags),
                ("replay_folder", self.replay_folder.is_some()),
            ];
            if let Some((field, _)) = brawl_options.iter().find(|(_, used)| *used) {
                return Err(format!(
                    "{field} is a Brawl mod option; a game config boots its disc as-is"
                ));
            }
        }

        match &self.launcher {
            // Each player chooses their own launcher file; it is checked once chosen.
            Some(GameConfigLauncher::Path(path)) if path.is_empty() => {}
            Some(launcher) => {
                if let GameConfigLauncher::Bundled(name) = launcher {
                    if !is_plain_file_name(name) {
                        return Err("A bundled launcher must be a file name".into());
                    }
                }
                let file_name = launcher
                    .file_name()
                    .filter(|name| is_launcher_file_name(name))
                    .ok_or_else(|| "A launcher must be a .dol or .elf file".to_string())?;
                // Dolphin rejects a managed launch whose boot file has another identity.
                let expected = launcher_game_id(file_name);
                if self.game_id != expected || self.revision != 0 {
                    return Err(format!(
                        "A launcher config's game_id must be \"{expected}\" with revision 0, \
                         the identity Dolphin gives {file_name}"
                    ));
                }
            }
            None => {
                if self.key.is_some() {
                    return Err("key requires a launcher; disc games are matched by their \
                                Dolphin game-list identity"
                        .into());
                }
                if !self.base_disc.is_empty() {
                    return Err("base_disc requires a launcher".into());
                }
                if self.offline_launcher.is_some() {
                    return Err("offline_launcher requires a launcher".into());
                }
            }
        }

        match &self.offline_launcher {
            Some(GameConfigLauncher::Path(path)) if path.is_empty() => {}
            Some(launcher) => {
                if let GameConfigLauncher::Bundled(name) = launcher {
                    if !is_plain_file_name(name) {
                        return Err("A bundled offline launcher must be a file name".into());
                    }
                }
                // Offline play has no peers, so its identity need not match the config's.
                if !launcher.file_name().is_some_and(is_launcher_file_name) {
                    return Err("An offline launcher must be a .dol or .elf file".into());
                }
            }
            None => {}
        }

        if let Some(key) = &self.key {
            if key.is_empty()
                || key.len() > MAX_KEY_BYTES
                || key.trim() != key
                || key.chars().any(char::is_control)
            {
                return Err(format!(
                    "key must be 1-{MAX_KEY_BYTES} bytes without surrounding spaces"
                ));
            }
            if key.starts_with("dolphin:") {
                return Err(
                    "key may not start with \"dolphin:\", which names game-list discs".into(),
                );
            }
        }

        if self.base_disc.len() > MAX_BASE_DISC_IDS {
            return Err(format!(
                "base_disc may list at most {MAX_BASE_DISC_IDS} game IDs"
            ));
        }
        for (index, game_id) in self.base_disc.iter().enumerate() {
            validate_game_config_identity(game_id)
                .map_err(|error| format!("Invalid base_disc entry: {error}"))?;
            if self.base_disc[..index].contains(game_id) {
                return Err(format!("base_disc lists {game_id} more than once"));
            }
        }

        if let Some(folder) = &self.replay_folder {
            validate_display_text(folder, "replay_folder")?;
            if !is_plain_file_name(folder) {
                return Err("replay_folder must be a valid folder name".into());
            }
        }

        if !self.known_good_hashes.is_empty()
            && self.launcher.is_some()
            && self.base_disc.is_empty()
        {
            return Err(
                "known_good_hashes lists discs, so a launcher config needs a base_disc to use them"
                    .into(),
            );
        }
        if self.known_good_hashes.len() > MAX_KNOWN_GOOD_HASHES {
            return Err(format!(
                "known_good_hashes may list at most {MAX_KNOWN_GOOD_HASHES} hashes"
            ));
        }
        for (index, hash) in self.known_good_hashes.iter().enumerate() {
            if !is_disc_hash(hash) {
                return Err(format!(
                    "Invalid known_good_hashes entry \"{hash}\": a disc hash is an MD5 of 32 \
                     lowercase hex characters"
                ));
            }
            if self.known_good_hashes[..index].contains(hash) {
                return Err(format!("known_good_hashes lists {hash} more than once"));
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ResolvedSdCard {
    File(PathBuf),
    UserFile(GameConfigUserFile),
}

#[derive(Clone, Debug)]
pub struct ResolvedGameConfig {
    pub category: GameConfigType,
    pub key: Option<String>,
    pub name: Option<String>,
    pub game_id: String,
    pub revision: u16,
    pub launcher_path: Option<PathBuf>,
    /// Offline play is optional, so a missing offline launcher is reported when the player asks
    /// for it rather than stopping the config from queueing.
    pub offline_launcher_path: Option<Result<PathBuf, String>>,
    pub base_disc: Vec<String>,
    pub frame_boundary: Option<u8>,
    pub gecko_codes_path: Option<PathBuf>,
    pub sd_card: Option<ResolvedSdCard>,
    pub gamecube_memory_card_path: Option<PathBuf>,
    pub wii_nand_path: Option<PathBuf>,
    pub wii_save_data_bin_path: Option<PathBuf>,
    pub replay_folder: Option<String>,
    pub known_good_hashes: Vec<String>,
}

fn is_relative_inside(relative_path: &str) -> bool {
    let relative = Path::new(relative_path);
    !relative_path.trim().is_empty()
        && !relative.is_absolute()
        && !relative.components().any(|component| {
            matches!(
                component,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        })
}

fn resolve_config_asset(
    config_directory: &Path,
    relative_path: &str,
    description: &str,
    expect_directory: bool,
) -> Result<PathBuf, String> {
    if !is_relative_inside(relative_path) {
        return Err(format!(
            "{description} must be a relative path inside its game-config folder"
        ));
    }

    let canonical_directory = config_directory.canonicalize().map_err(|error| {
        format!(
            "Could not resolve game-config folder {}: {error}",
            config_directory.display()
        )
    })?;
    let candidate = config_directory.join(relative_path);
    let canonical_candidate = candidate.canonicalize().map_err(|error| {
        format!(
            "Could not resolve {description} {}: {error}",
            candidate.display()
        )
    })?;
    if !canonical_candidate.starts_with(&canonical_directory) {
        return Err(format!(
            "{description} must remain inside its game-config folder"
        ));
    }
    if expect_directory && !canonical_candidate.is_dir() {
        return Err(format!("{description} is not a directory"));
    }
    if !expect_directory && !canonical_candidate.is_file() {
        return Err(format!("{description} is not a file"));
    }
    Ok(canonical_candidate)
}

/// A launcher, SD card, or save is either a relative path inside the config folder, an absolute
/// path to the player's own copy, or empty until the player chooses one. Exported configs leave
/// these empty so every player points them at their own files.
fn resolve_player_file(
    config_directory: &Path,
    path: &str,
    description: &str,
    expect_directory: bool,
    allow_unset: bool,
) -> Result<Option<PathBuf>, String> {
    if path.is_empty() {
        return if allow_unset {
            Ok(None)
        } else {
            Err(format!(
                "{description} not chosen: pick your copy in Settings → Configs"
            ))
        };
    }
    if !Path::new(path).is_absolute() {
        return resolve_config_asset(config_directory, path, description, expect_directory)
            .map(Some);
    }
    let canonical = Path::new(path)
        .canonicalize()
        .map_err(|error| format!("Could not find the {description} at {path}: {error}"))?;
    if expect_directory && !canonical.is_dir() {
        return Err(format!("The {description} at {path} is not a folder"));
    }
    if !expect_directory && !canonical.is_file() {
        return Err(format!("The {description} at {path} is not a file"));
    }
    Ok(Some(canonical))
}

fn has_extension(path: &Path, extensions: &[&str]) -> bool {
    path.extension()
        .and_then(|value| value.to_str())
        .is_some_and(|value| {
            extensions
                .iter()
                .any(|extension| value.eq_ignore_ascii_case(extension))
        })
}

fn resolve_launcher(
    directory: &Path,
    launcher: &GameConfigLauncher,
    launcher_directory: Option<&Path>,
    description: &str,
    allow_unset: bool,
) -> Result<Option<PathBuf>, String> {
    match launcher {
        GameConfigLauncher::Path(path) => {
            resolve_player_file(directory, path, description, false, allow_unset)
        }
        GameConfigLauncher::Bundled(name) => {
            let path = launcher_directory
                .ok_or_else(|| "The bundled Dolphin launcher folder is unavailable".to_string())?
                .join(name);
            if !path.is_file() {
                return Err(format!(
                    "{name} was not found in the bundled Dolphin launcher folder"
                ));
            }
            Ok(Some(path))
        }
    }
}

/// Resolves a manifest. Saving and importing allow files the player has not chosen yet; loading
/// the catalog does not, so such a config is listed with what is missing.
fn resolve_manifest_files(
    directory: &Path,
    manifest: &GameConfigManifest,
    launcher_directory: Option<&Path>,
    local_sd_directory: Option<&Path>,
    allow_unset: bool,
) -> Result<ResolvedGameConfig, String> {
    manifest.validate()?;

    let launcher_path = manifest
        .launcher
        .as_ref()
        .map(|launcher| {
            resolve_launcher(directory, launcher, launcher_directory, "Launcher", allow_unset)
        })
        .transpose()?
        .flatten();
    let offline_launcher_path = manifest
        .offline_launcher
        .as_ref()
        .and_then(|launcher| {
            resolve_launcher(directory, launcher, launcher_directory, "Offline launcher", true)
                .transpose()
        });

    let sd_card = match &manifest.sd_card {
        Some(GameConfigSdCard::Path(path)) => {
            let sd_directory = local_sd_directory.unwrap_or(directory);
            match resolve_player_file(sd_directory, path, "SD card image", false, allow_unset)? {
                Some(path) if !has_extension(&path, &["raw", "img"]) => {
                    return Err("A game-config SD card must be a .raw or .img file".into());
                }
                path => path.map(ResolvedSdCard::File),
            }
        }
        Some(GameConfigSdCard::UserFile(reference)) => {
            Some(ResolvedSdCard::UserFile(reference.user_file))
        }
        None => None,
    };
    let gecko_codes_path = manifest
        .gecko_codes
        .as_deref()
        .map(|path| resolve_config_asset(directory, path, "Gecko code file", false))
        .transpose()?;

    let mut gamecube_memory_card_path = None;
    let mut wii_nand_path = None;
    let mut wii_save_data_bin_path = None;
    let save_path = match &manifest.save {
        Some(save) => resolve_player_file(
            directory,
            &save.path,
            save.kind.description(),
            save.kind.is_directory(),
            allow_unset,
        )?
        .map(|path| (save.kind, path)),
        None => None,
    };
    if let Some((kind, path)) = save_path {
        match kind {
            GameConfigSaveType::GamecubeMemoryCard => gamecube_memory_card_path = Some(path),
            GameConfigSaveType::WiiNand => wii_nand_path = Some(path),
            GameConfigSaveType::WiiDataBin => {
                if !has_extension(&path, &["bin"]) {
                    return Err("A game-config Wii data.bin save must be a .bin file".into());
                }
                wii_save_data_bin_path = Some(path);
            }
        }
    }

    Ok(ResolvedGameConfig {
        category: manifest.category(),
        key: manifest.effective_key(),
        name: manifest.name.clone(),
        game_id: manifest.game_id.clone(),
        revision: manifest.revision,
        launcher_path,
        offline_launcher_path,
        base_disc: manifest.base_disc.clone(),
        frame_boundary: manifest
            .frame_boundary
            .map(GameConfigFrameBoundary::as_ticket_value),
        gecko_codes_path,
        sd_card,
        gamecube_memory_card_path,
        wii_nand_path,
        wii_save_data_bin_path,
        replay_folder: manifest.replay_folder.clone(),
        known_good_hashes: manifest.known_good_hashes.clone(),
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GameConfigSource {
    Bundled,
    User,
}

impl GameConfigSource {
    fn root_name(self) -> &'static str {
        match self {
            Self::Bundled => BUNDLED_ROOT_NAME,
            Self::User => USER_ROOT_NAME,
        }
    }
}

/// Where configs and the launchers they can name are found.
#[derive(Clone, Debug)]
pub struct GameConfigRoots {
    pub bundled: PathBuf,
    pub user: PathBuf,
    pub launchers: Option<PathBuf>,
}

impl GameConfigRoots {
    pub fn in_directory(client_directory: &Path, launchers: Option<PathBuf>) -> Self {
        Self {
            bundled: client_directory.join(BUNDLED_ROOT_NAME),
            user: client_directory.join(USER_ROOT_NAME),
            launchers,
        }
    }

    fn root(&self, source: GameConfigSource) -> &Path {
        match source {
            GameConfigSource::Bundled => &self.bundled,
            GameConfigSource::User => &self.user,
        }
    }

    fn local_sd_directory(&self, folder: &str, manifest: &GameConfigManifest) -> Option<PathBuf> {
        let Some(GameConfigSdCard::Path(path)) = &manifest.sd_card else {
            return None;
        };
        if !is_relative_inside(path) || self.bundled.join(folder).join(path).exists() {
            return None;
        }
        let local = self.user.with_file_name(BUNDLED_ROOT_NAME);
        let previous_folders: &[&str] = if folder == "vbrawl" {
            &["vbrawl-netplay-launcher", "vbrawl-offline-launcher"]
        } else {
            &[]
        };
        std::iter::once(folder)
            .chain(previous_folders.iter().copied())
            .map(|folder| local.join(folder))
            .find(|directory| directory.join(path).is_file())
    }

    /// Finds the SD card for a bundled config and where an imported one should go.
    /// Some releases don't ship the SD card, so the player has to bring their own. We keep it
    /// in the client data folder's `GameConfigs` since updates wipe out the bundled configs.
    pub fn bundled_sd_card(&self, key: &str) -> Result<BundledSdCard, String> {
        for (folder, directory) in config_directories(&self.bundled)? {
            let Ok(manifest) = read_manifest(&directory) else {
                continue;
            };
            if manifest.effective_key().as_deref() != Some(key) {
                continue;
            }
            let Some(GameConfigSdCard::Path(path)) = &manifest.sd_card else {
                return Err(format!("The {key} game config does not use an SD card image"));
            };
            if !is_relative_inside(path) {
                return Err(format!("The {key} game config names an invalid SD card path"));
            }
            let bundled = directory.join(path);
            let current = if bundled.is_file() {
                Some(bundled)
            } else {
                self.local_sd_directory(&folder, &manifest)
                    .map(|directory| directory.join(path))
            };
            let import_target = self
                .user
                .with_file_name(BUNDLED_ROOT_NAME)
                .join(&folder)
                .join(path);
            return Ok(BundledSdCard {
                current,
                import_target,
            });
        }
        Err(format!("No bundled game config has the key {key}"))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BundledSdCard {
    /// The SD card the config is using right now, if there is one.
    pub current: Option<PathBuf>,
    /// Where we put the SD card when the player imports one.
    pub import_target: PathBuf,
}

#[derive(Clone, Debug)]
pub struct GameConfigEntry {
    pub folder: String,
    pub source: GameConfigSource,
    pub manifest: Option<GameConfigManifest>,
    pub resolved: Result<ResolvedGameConfig, String>,
}

impl GameConfigEntry {
    pub fn label(&self) -> String {
        format!("{}/{}", self.source.root_name(), self.folder)
    }
}

fn config_directories(root: &Path) -> Result<Vec<(String, PathBuf)>, String> {
    if !root.exists() {
        return Ok(Vec::new());
    }
    if !root.is_dir() {
        return Err(format!("{} is not a directory", root.display()));
    }
    let mut directories = Vec::new();
    for entry in
        fs::read_dir(root).map_err(|error| format!("Could not read {}: {error}", root.display()))?
    {
        let entry = entry.map_err(|error| {
            format!("Could not inspect an entry in {}: {error}", root.display())
        })?;
        let path = entry.path();
        let Some(folder) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        if !folder.starts_with('.') && path.join(MANIFEST_FILE).is_file() {
            directories.push((folder, path));
        }
    }
    directories.sort();
    Ok(directories)
}

fn read_manifest(directory: &Path) -> Result<GameConfigManifest, String> {
    let bytes = fs::read(directory.join(MANIFEST_FILE))
        .map_err(|error| format!("Could not read {MANIFEST_FILE}: {error}"))?;
    serde_json::from_slice(&bytes).map_err(|error| format!("Invalid {MANIFEST_FILE}: {error}"))
}

/// The launcher files configs name outside the bundled Dolphin launcher folder, which Dolphin
/// always lists. Dolphin's game list must scan these too to show their banners. A config that
/// cannot be read or a launcher that is missing is skipped; the catalog reports those.
pub fn config_launcher_files(roots: &GameConfigRoots) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for source in [GameConfigSource::Bundled, GameConfigSource::User] {
        let Ok(directories) = config_directories(roots.root(source)) else {
            continue;
        };
        for (_, directory) in directories {
            let Ok(manifest) = read_manifest(&directory) else {
                continue;
            };
            for launcher in [&manifest.launcher, &manifest.offline_launcher] {
                if let Some(GameConfigLauncher::Path(path)) = launcher {
                    if let Ok(Some(file)) =
                        resolve_player_file(&directory, path, "Launcher", false, true)
                    {
                        if !files.contains(&file) {
                            files.push(file);
                        }
                    }
                }
            }
        }
    }
    files
}

#[derive(Clone, Debug, Default)]
pub struct GameConfigCatalog {
    pub entries: Vec<GameConfigEntry>,
}

impl GameConfigCatalog {
    /// Loads every config. A broken config is reported on its own entry, so it only blocks the
    /// game it describes.
    pub fn load(roots: &GameConfigRoots) -> Result<Self, String> {
        let mut entries = Vec::new();
        for source in [GameConfigSource::Bundled, GameConfigSource::User] {
            for (folder, directory) in config_directories(roots.root(source))? {
                let (manifest, resolved) = match read_manifest(&directory) {
                    Ok(manifest) => {
                        let local_sd = match source {
                            GameConfigSource::Bundled => {
                                roots.local_sd_directory(&folder, &manifest)
                            }
                            GameConfigSource::User => None,
                        };
                        let resolved = resolve_manifest_files(
                            &directory,
                            &manifest,
                            roots.launchers.as_deref(),
                            local_sd.as_deref(),
                            false,
                        );
                        (Some(manifest), resolved)
                    }
                    Err(error) => (None, Err(error)),
                };
                entries.push(GameConfigEntry {
                    folder,
                    source,
                    manifest,
                    resolved,
                });
            }
        }

        let mut claims: HashMap<String, Vec<usize>> = HashMap::new();
        for (index, entry) in entries.iter().enumerate() {
            if let Some(manifest) = &entry.manifest {
                claims.entry(manifest.claim()).or_default().push(index);
            }
        }
        for (claim, indices) in claims {
            if indices.len() < 2 {
                continue;
            }
            let labels = indices
                .iter()
                .map(|&index| entries[index].label())
                .collect::<Vec<_>>()
                .join(", ");
            for index in indices {
                entries[index].resolved = Err(format!(
                    "More than one game config defines {claim}: {labels}"
                ));
            }
        }
        Ok(Self { entries })
    }

    fn find(
        &self,
        predicate: impl Fn(&GameConfigManifest) -> bool,
    ) -> Result<Option<&ResolvedGameConfig>, String> {
        let Some(entry) = self
            .entries
            .iter()
            .find(|entry| entry.manifest.as_ref().is_some_and(&predicate))
        else {
            return Ok(None);
        };
        entry
            .resolved
            .as_ref()
            .map(Some)
            .map_err(|error| format!("The game config {} is invalid: {error}", entry.label()))
    }

    pub fn by_key(&self, key: &str) -> Result<Option<&ResolvedGameConfig>, String> {
        self.find(|manifest| manifest.effective_key().as_deref() == Some(key))
    }

    pub fn by_identity(
        &self,
        game_id: &str,
        revision: u16,
    ) -> Result<Option<&ResolvedGameConfig>, String> {
        self.find(|manifest| {
            manifest.launcher.is_none()
                && manifest.game_id == game_id
                && manifest.revision == revision
        })
    }

    /// The config for a matchmaking game. Game-list discs (`dolphin:` keys) are matched by the
    /// disc's identity; every other key names a launcher config.
    pub fn for_game(
        &self,
        game: &str,
        disc_game_id: &str,
        disc_revision: u16,
    ) -> Result<Option<&ResolvedGameConfig>, String> {
        if game.starts_with("dolphin:") {
            validate_game_config_identity(disc_game_id)?;
            self.by_identity(disc_game_id, disc_revision)
        } else {
            self.by_key(game)
        }
    }

    /// The valid config whose in-game replays Dolphin saves under `folder`.
    pub fn by_replay_folder(&self, folder: &str) -> Option<&ResolvedGameConfig> {
        self.entries
            .iter()
            .filter_map(|entry| entry.resolved.as_ref().ok())
            .find(|config| config.replay_folder.as_deref() == Some(folder))
    }

    pub fn view(&self, roots: &GameConfigRoots) -> GameConfigCatalogView {
        let bundled_launchers = roots
            .launchers
            .as_deref()
            .and_then(|directory| fs::read_dir(directory).ok())
            .map(|entries| {
                let mut names = entries
                    .filter_map(Result::ok)
                    .filter(|entry| entry.path().is_file())
                    .filter_map(|entry| entry.file_name().to_str().map(str::to_owned))
                    .filter(|name| is_launcher_file_name(name))
                    .collect::<Vec<_>>();
                names.sort();
                names
            })
            .unwrap_or_default();
        GameConfigCatalogView {
            configs: self
                .entries
                .iter()
                .map(|entry| GameConfigSummary {
                    folder: entry.folder.clone(),
                    source: entry.source,
                    category: entry.manifest.as_ref().map(GameConfigManifest::category),
                    key: entry
                        .manifest
                        .as_ref()
                        .and_then(GameConfigManifest::effective_key),
                    manifest: entry.manifest.clone(),
                    error: entry.resolved.as_ref().err().cloned(),
                })
                .collect(),
            bundled_launchers,
            bundled_launcher_directory: roots
                .launchers
                .as_ref()
                .map(|path| path.to_string_lossy().into_owned()),
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GameConfigSummary {
    pub folder: String,
    pub source: GameConfigSource,
    pub category: Option<GameConfigType>,
    pub key: Option<String>,
    pub manifest: Option<GameConfigManifest>,
    pub error: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GameConfigCatalogView {
    pub configs: Vec<GameConfigSummary>,
    pub bundled_launchers: Vec<String>,
    pub bundled_launcher_directory: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GameConfigDocument {
    pub folder: String,
    pub source: GameConfigSource,
    pub category: GameConfigType,
    pub manifest: GameConfigManifest,
    pub gecko_codes: String,
}

fn validate_folder_name(folder: &str) -> Result<(), String> {
    if !is_plain_file_name(folder) {
        return Err("The game-config folder name is invalid".into());
    }
    Ok(())
}

pub fn read_document(
    roots: &GameConfigRoots,
    source: GameConfigSource,
    folder: &str,
) -> Result<GameConfigDocument, String> {
    validate_folder_name(folder)?;
    let directory = roots.root(source).join(folder);
    let manifest = read_manifest(&directory)?;
    let gecko_codes = match manifest.gecko_codes.as_deref() {
        Some(path) => {
            let path = resolve_config_asset(&directory, path, "Gecko code file", false)?;
            if fs::metadata(&path)
                .map_err(|error| error.to_string())?
                .len()
                > MAX_GECKO_CODES_BYTES as u64
            {
                return Err("The Gecko code file is too large to edit".into());
            }
            fs::read_to_string(&path)
                .map_err(|error| format!("Could not read the Gecko code file: {error}"))?
        }
        None => String::new(),
    };
    Ok(GameConfigDocument {
        folder: folder.into(),
        source,
        category: manifest.category(),
        manifest,
        gecko_codes,
    })
}

/// A file slot in the editor: keep a file already inside the config, point at the player's own
/// file, or leave it for the player to choose later.
#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ConfigFileInput {
    Existing { path: String },
    Local { path: String },
    Unset,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LauncherInput {
    Bundled { file: String },
    Existing { path: String },
    Local { path: String },
    Unset,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SdCardInput {
    UserFile { user_file: GameConfigUserFile },
    Existing { path: String },
    Local { path: String },
    Unset,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SaveInput {
    #[serde(rename = "type")]
    pub kind: GameConfigSaveType,
    pub file: ConfigFileInput,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SaveGameConfigRequest {
    pub folder: Option<String>,
    #[serde(rename = "type")]
    pub kind: GameConfigType,
    pub name: String,
    pub key: Option<String>,
    pub game_id: String,
    pub revision: u16,
    pub launcher: Option<LauncherInput>,
    #[serde(default)]
    pub offline_launcher: Option<LauncherInput>,
    pub base_disc: Vec<String>,
    pub frame_boundary: Option<GameConfigFrameBoundary>,
    pub gecko_codes: String,
    pub sd_card: Option<SdCardInput>,
    pub save: Option<SaveInput>,
    pub controller_tags: bool,
    pub replay_folder: Option<String>,
    pub known_good_hashes: Vec<String>,
}

fn normalized_gecko_codes(text: &str) -> Result<Option<String>, String> {
    if text.len() > MAX_GECKO_CODES_BYTES {
        return Err("The Gecko codes are too large".into());
    }
    let text = text.replace("\r\n", "\n");
    if text.trim().is_empty() {
        return Ok(None);
    }
    // Dolphin reads codes from the INI's [Gecko] section, so a pasted bare code list gets one.
    let mut codes = if text
        .lines()
        .any(|line| line.trim().eq_ignore_ascii_case("[gecko]"))
    {
        text
    } else {
        format!("[Gecko]\n{text}")
    };
    if !codes.ends_with('\n') {
        codes.push('\n');
    }
    Ok(Some(codes))
}

fn folder_slug(name: &str) -> String {
    let mut slug = String::new();
    for character in name.chars() {
        if character.is_ascii_alphanumeric() {
            slug.push(character.to_ascii_lowercase());
        } else if !slug.ends_with('-') && !slug.is_empty() {
            slug.push('-');
        }
    }
    let slug = slug.trim_end_matches('-');
    if slug.is_empty() {
        "game".into()
    } else {
        slug.chars().take(48).collect()
    }
}

/// Files carried over from the previous version of a config are hard-linked when possible, since
/// SD cards are large. An imported config folder is copied so it never shares storage with the
/// dropped original.
fn place_file(source: &Path, destination: &Path, link: bool) -> Result<(), String> {
    if link && fs::hard_link(source, destination).is_ok() {
        return Ok(());
    }
    fs::copy(source, destination)
        .map(|_| ())
        .map_err(|error| format!("Could not copy {}: {error}", source.display()))
}

fn place_tree(source: &Path, destination: &Path, link: bool) -> Result<(), String> {
    fs::create_dir_all(destination)
        .map_err(|error| format!("Could not create {}: {error}", destination.display()))?;
    for entry in fs::read_dir(source)
        .map_err(|error| format!("Could not read {}: {error}", source.display()))?
    {
        let entry = entry.map_err(|error| error.to_string())?;
        let target = destination.join(entry.file_name());
        let file_type = entry.file_type().map_err(|error| error.to_string())?;
        if file_type.is_dir() {
            place_tree(&entry.path(), &target, link)?;
        } else if file_type.is_file() {
            place_file(&entry.path(), &target, link)?;
        }
    }
    Ok(())
}

/// Builds a config folder from scratch, carrying only the files the new manifest references.
struct StagedConfig<'a> {
    previous: Option<&'a Path>,
    staging: PathBuf,
}

impl StagedConfig<'_> {
    fn place(&self, relative: &str) -> Result<PathBuf, String> {
        if !is_relative_inside(relative) {
            return Err(format!(
                "{relative} must stay inside the game-config folder"
            ));
        }
        let destination = self.staging.join(relative);
        if destination.exists() {
            return Err(format!(
                "Two of the selected files are named {relative}; rename one and try again"
            ));
        }
        if let Some(parent) = destination.parent() {
            fs::create_dir_all(parent)
                .map_err(|error| format!("Could not create {}: {error}", parent.display()))?;
        }
        Ok(destination)
    }

    fn keep(&self, relative: &str, description: &str, directory: bool) -> Result<String, String> {
        let previous = self
            .previous
            .ok_or_else(|| format!("Choose a {description} file for the new config"))?;
        let source = resolve_config_asset(previous, relative, description, directory)?;
        let destination = self.place(relative)?;
        if directory {
            place_tree(&source, &destination, true)?;
        } else {
            place_file(&source, &destination, true)?;
        }
        Ok(relative.replace('\\', "/"))
    }

    /// Keeps a launcher inside the config folder along with the banner and metadata beside it.
    fn keep_launcher(&self, relative: &str, description: &str) -> Result<String, String> {
        let kept = self.keep(relative, description, false)?;
        let source = resolve_config_asset(
            self.previous.expect("keep requires a previous config"),
            relative,
            description,
            false,
        )?;
        for companion in launcher_companions(&source) {
            let name = companion
                .file_name()
                .and_then(|name| name.to_str())
                .ok_or_else(|| format!("The {description}'s banner has no usable file name"))?;
            let companion_relative = match kept.rfind('/') {
                Some(slash) => format!("{}/{name}", &kept[..slash]),
                None => name.to_string(),
            };
            place_file(&companion, &self.place(&companion_relative)?, true)?;
        }
        Ok(kept)
    }

    /// The player's own file stays where it is; the config records its absolute path.
    fn local(&self, path: &str, description: &str) -> Result<String, String> {
        if !Path::new(path).is_absolute() {
            return Err(format!("The selected {description} path must be absolute"));
        }
        Ok(path.to_string())
    }

    fn file(
        &self,
        input: &ConfigFileInput,
        description: &str,
        directory: bool,
    ) -> Result<String, String> {
        match input {
            ConfigFileInput::Existing { path } => self.keep(path, description, directory),
            ConfigFileInput::Local { path } => self.local(path, description),
            ConfigFileInput::Unset => Ok(String::new()),
        }
    }
}

fn unique_suffix() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());
    format!("{}-{nanos}", std::process::id())
}

fn stage_manifest(
    request: &SaveGameConfigRequest,
    staged: &StagedConfig,
) -> Result<GameConfigManifest, String> {
    let launcher = match &request.launcher {
        None => None,
        Some(LauncherInput::Bundled { file }) => Some(GameConfigLauncher::Bundled(file.clone())),
        Some(LauncherInput::Existing { path }) => Some(GameConfigLauncher::Path(
            staged.keep_launcher(path, "launcher")?,
        )),
        Some(LauncherInput::Local { path }) => {
            Some(GameConfigLauncher::Path(staged.local(path, "launcher")?))
        }
        Some(LauncherInput::Unset) => Some(GameConfigLauncher::Path(String::new())),
    };
    // Without an offline launcher, offline play boots the launcher above.
    let offline_launcher = match &request.offline_launcher {
        None | Some(LauncherInput::Unset) => None,
        Some(LauncherInput::Bundled { file }) => Some(GameConfigLauncher::Bundled(file.clone())),
        Some(LauncherInput::Existing { path }) => Some(GameConfigLauncher::Path(
            staged.keep_launcher(path, "offline launcher")?,
        )),
        Some(LauncherInput::Local { path }) => Some(GameConfigLauncher::Path(
            staged.local(path, "offline launcher")?,
        )),
    };
    let sd_card = match &request.sd_card {
        None => None,
        Some(SdCardInput::UserFile { user_file }) => {
            Some(GameConfigSdCard::UserFile(GameConfigUserFileRef {
                user_file: *user_file,
            }))
        }
        Some(SdCardInput::Existing { path }) => Some(GameConfigSdCard::Path(staged.keep(
            path,
            "SD card image",
            false,
        )?)),
        Some(SdCardInput::Local { path }) => {
            Some(GameConfigSdCard::Path(staged.local(path, "SD card image")?))
        }
        Some(SdCardInput::Unset) => Some(GameConfigSdCard::Path(String::new())),
    };
    let save = request
        .save
        .as_ref()
        .map(|save| -> Result<GameConfigSave, String> {
            Ok(GameConfigSave {
                kind: save.kind,
                path: staged.file(
                    &save.file,
                    save.kind.description(),
                    save.kind.is_directory(),
                )?,
            })
        })
        .transpose()?;
    let gecko_codes = match normalized_gecko_codes(&request.gecko_codes)? {
        Some(codes) => {
            write_file_atomic(&staged.place(GECKO_CODES_FILE)?, codes.as_bytes())?;
            Some(GECKO_CODES_FILE.to_string())
        }
        None => None,
    };
    Ok(GameConfigManifest {
        schema_version: CURRENT_SCHEMA_VERSION,
        kind: Some(request.kind),
        name: Some(request.name.trim().to_string()).filter(|name| !name.is_empty()),
        key: request.key.clone().filter(|key| !key.is_empty()),
        game_id: request.game_id.clone(),
        revision: request.revision,
        launcher,
        offline_launcher,
        base_disc: request.base_disc.clone(),
        frame_boundary: request.frame_boundary,
        gecko_codes,
        sd_card,
        save,
        controller_tags: request.controller_tags,
        replay_folder: request
            .replay_folder
            .clone()
            .filter(|folder| !folder.is_empty()),
        known_good_hashes: request
            .known_good_hashes
            .iter()
            .map(|hash| hash.trim().to_ascii_lowercase())
            .filter(|hash| !hash.is_empty())
            .collect(),
    })
}

/// Creates or replaces a user config and returns its folder name. The folder is rebuilt beside
/// the old one and swapped in only after the new manifest resolves.
pub fn save_user_config(
    roots: &GameConfigRoots,
    request: &SaveGameConfigRequest,
) -> Result<String, String> {
    validate_display_text(request.name.trim(), "name")?;
    fs::create_dir_all(&roots.user)
        .map_err(|error| format!("Could not create {}: {error}", roots.user.display()))?;
    let previous = match &request.folder {
        Some(folder) => {
            validate_folder_name(folder)?;
            let directory = roots.user.join(folder);
            if !directory.join(MANIFEST_FILE).is_file() {
                return Err(format!("{USER_ROOT_NAME}/{folder} no longer exists"));
            }
            Some(directory)
        }
        None => None,
    };
    let folder = match &request.folder {
        Some(folder) => folder.clone(),
        None => {
            let base = folder_slug(&request.name);
            (1..)
                .map(|index| {
                    if index == 1 {
                        base.clone()
                    } else {
                        format!("{base}-{index}")
                    }
                })
                .find(|candidate| !roots.user.join(candidate).exists())
                .expect("an unused folder name")
        }
    };

    let staged = StagedConfig {
        previous: previous.as_deref(),
        staging: roots.user.join(format!(".staging-{}", unique_suffix())),
    };
    fs::create_dir_all(&staged.staging)
        .map_err(|error| format!("Could not create {}: {error}", staged.staging.display()))?;
    let result = (|| {
        let manifest = stage_manifest(request, &staged)?;
        resolve_manifest_files(
            &staged.staging,
            &manifest,
            roots.launchers.as_deref(),
            None,
            true,
        )?;

        let claim = manifest.claim();
        let catalog = GameConfigCatalog::load(roots)?;
        if let Some(conflict) = catalog.entries.iter().find(|entry| {
            !(entry.source == GameConfigSource::User && entry.folder == folder)
                && entry
                    .manifest
                    .as_ref()
                    .is_some_and(|other| other.claim() == claim)
        }) {
            return Err(format!("{} already defines {claim}", conflict.label()));
        }

        let encoded = serde_json::to_vec_pretty(&manifest).map_err(|error| error.to_string())?;
        write_file_atomic(&staged.staging.join(MANIFEST_FILE), &encoded)?;

        let destination = roots.user.join(&folder);
        let retired = roots.user.join(format!(".retired-{}", unique_suffix()));
        if previous.is_some() {
            fs::rename(&destination, &retired)
                .map_err(|error| format!("Could not replace {USER_ROOT_NAME}/{folder}: {error}"))?;
        }
        if let Err(error) = fs::rename(&staged.staging, &destination) {
            if previous.is_some() {
                let _ = fs::rename(&retired, &destination);
            }
            return Err(format!("Could not save {USER_ROOT_NAME}/{folder}: {error}"));
        }
        if previous.is_some() {
            let _ = fs::remove_dir_all(&retired);
        }
        Ok(folder)
    })();
    if result.is_err() {
        let _ = fs::remove_dir_all(&staged.staging);
    }
    result
}

pub fn delete_user_config(roots: &GameConfigRoots, folder: &str) -> Result<(), String> {
    validate_folder_name(folder)?;
    let directory = roots.user.join(folder);
    if !directory.join(MANIFEST_FILE).is_file() {
        return Err(format!("{USER_ROOT_NAME}/{folder} is not a game config"));
    }
    fs::remove_dir_all(&directory)
        .map_err(|error| format!("Could not delete {USER_ROOT_NAME}/{folder}: {error}"))
}

/// The config inside a dropped folder: the folder itself, or its only subfolder when the config is
/// wrapped in one.
fn locate_config_directory(directory: &Path, description: &str) -> Result<PathBuf, String> {
    if directory.join(MANIFEST_FILE).is_file() {
        return Ok(directory.to_path_buf());
    }
    let configs = fs::read_dir(directory)
        .map_err(|error| format!("Could not read {description}: {error}"))?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.join(MANIFEST_FILE).is_file())
        .collect::<Vec<_>>();
    match configs.as_slice() {
        [config] => Ok(config.clone()),
        [] => Err(format!("{description} does not contain a {MANIFEST_FILE}")),
        _ => Err(format!(
            "{description} contains more than one game config; import them one at a time"
        )),
    }
}

const BUNDLE_FORMAT_VERSION: u32 = 1;
/// An exported config is a manifest and Gecko codes, so anything larger is not one.
const MAX_BUNDLE_BYTES: u64 = 16 * 1024 * 1024;

/// A config in one shareable `.json`: its manifest and its Gecko codes. Launchers, SD cards, and
/// saves are not included; each player chooses their own copies after importing.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GameConfigBundle {
    pub brawlback_game_config: u32,
    pub manifest: GameConfigManifest,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gecko_codes: Option<String>,
}

/// Writes one of the user's configs to `destination` as a shareable `.json`.
pub fn export_user_config(
    roots: &GameConfigRoots,
    folder: &str,
    destination: &Path,
) -> Result<(), String> {
    validate_folder_name(folder)?;
    let directory = roots.user.join(folder);
    let mut manifest = read_manifest(&directory)?;
    manifest.validate()?;

    let gecko_codes = match manifest.gecko_codes.as_deref() {
        Some(path) => {
            let path = resolve_config_asset(&directory, path, "Gecko code file", false)?;
            Some(
                fs::read_to_string(&path)
                    .map_err(|error| format!("Could not read the Gecko code file: {error}"))?,
            )
        }
        None => None,
    };
    manifest.gecko_codes = gecko_codes.as_ref().map(|_| GECKO_CODES_FILE.to_string());
    // Paths to the exporter's own files mean nothing on another machine.
    for launcher in [&mut manifest.launcher, &mut manifest.offline_launcher] {
        if let Some(GameConfigLauncher::Path(path)) = launcher {
            path.clear();
        }
    }
    if let Some(GameConfigSdCard::Path(path)) = &mut manifest.sd_card {
        path.clear();
    }
    if let Some(save) = &mut manifest.save {
        save.path.clear();
    }

    let bundle = GameConfigBundle {
        brawlback_game_config: BUNDLE_FORMAT_VERSION,
        manifest,
        gecko_codes,
    };
    let encoded = serde_json::to_vec_pretty(&bundle).map_err(|error| error.to_string())?;
    write_file_atomic(destination, &encoded)
}

/// The error a zipped export returns when it is cancelled.
pub const EXPORT_CANCELLED: &str = "Export cancelled";

/// A file or folder a zipped export carries: its path in the zip, and its source on this computer
/// (`None` for a folder).
type ZipEntry = (String, Option<PathBuf>);

/// Adds the player's launcher, SD card, or save to a zipped export under `folder`, returning the
/// relative path the exported manifest records. A file the player has not chosen stays unset.
/// A launcher brings the banner and metadata beside it.
fn zip_player_file(
    directory: &Path,
    path: &str,
    description: &str,
    folder: &str,
    expect_directory: bool,
    launcher: bool,
    entries: &mut Vec<ZipEntry>,
) -> Result<String, String> {
    let Some(source) = resolve_player_file(directory, path, description, expect_directory, true)?
    else {
        return Ok(String::new());
    };
    let name = source
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| format!("The {description} has no usable file name"))?;
    let relative = format!("{folder}/{name}");
    if expect_directory {
        zip_tree(&source, &relative, entries)?;
    } else {
        if launcher {
            for companion in launcher_companions(&source) {
                if let Some(companion_name) = companion.file_name().and_then(|name| name.to_str()) {
                    entries.push((format!("{folder}/{companion_name}"), Some(companion.clone())));
                }
            }
        }
        entries.push((relative.clone(), Some(source)));
    }
    Ok(relative)
}

fn zip_tree(source: &Path, relative: &str, entries: &mut Vec<ZipEntry>) -> Result<(), String> {
    entries.push((format!("{relative}/"), None));
    let mut children = fs::read_dir(source)
        .map_err(|error| format!("Could not read {}: {error}", source.display()))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| error.to_string())?;
    children.sort_by_key(fs::DirEntry::file_name);
    for child in children {
        let name = child.file_name();
        let name = name
            .to_str()
            .ok_or_else(|| format!("{} has a file name zip cannot hold", child.path().display()))?;
        let file_type = child.file_type().map_err(|error| error.to_string())?;
        if file_type.is_dir() {
            zip_tree(&child.path(), &format!("{relative}/{name}"), entries)?;
        } else if file_type.is_file() {
            entries.push((format!("{relative}/{name}"), Some(child.path())));
        }
    }
    Ok(())
}

/// Writes one of the user's Brawl mod configs to `destination` as a `.zip` of a config folder that
/// carries the launcher, SD card image, and save it uses on this computer, so importers play with
/// the same files. A launcher bundled with Dolphin and the player's Project+ SD card stay
/// references, since every player has their own. `on_progress` receives the bytes added so far and
/// the total as files are copied in. Once `cancelled` returns true the export stops with
/// [`EXPORT_CANCELLED`] and leaves nothing behind.
pub fn export_user_config_zip(
    roots: &GameConfigRoots,
    folder: &str,
    destination: &Path,
    on_progress: &mut dyn FnMut(u64, u64),
    cancelled: &dyn Fn() -> bool,
) -> Result<(), String> {
    validate_folder_name(folder)?;
    let directory = roots.user.join(folder);
    let mut manifest = read_manifest(&directory)?;
    manifest.validate()?;
    if manifest.category() != GameConfigType::BrawlMod {
        return Err("Only Brawl mod configs can be exported with their files".into());
    }

    let mut entries = Vec::new();
    if let Some(path) = manifest.gecko_codes.as_deref() {
        let source = resolve_config_asset(&directory, path, "Gecko code file", false)?;
        entries.push((GECKO_CODES_FILE.to_string(), Some(source)));
        manifest.gecko_codes = Some(GECKO_CODES_FILE.into());
    }
    if let Some(GameConfigLauncher::Path(path)) = &mut manifest.launcher {
        *path =
            zip_player_file(&directory, path, "Launcher", "launcher", false, true, &mut entries)?;
    }
    if let Some(GameConfigLauncher::Path(path)) = &mut manifest.offline_launcher {
        *path = zip_player_file(
            &directory,
            path,
            "Offline launcher",
            "offline-launcher",
            false,
            true,
            &mut entries,
        )?;
    }
    if let Some(GameConfigSdCard::Path(path)) = &mut manifest.sd_card {
        *path = zip_player_file(
            &directory,
            path,
            "SD card image",
            "sd",
            false,
            false,
            &mut entries,
        )?;
    }
    if let Some(save) = &mut manifest.save {
        save.path = zip_player_file(
            &directory,
            &save.path,
            save.kind.description(),
            "save",
            save.kind.is_directory(),
            false,
            &mut entries,
        )?;
    }
    let encoded = serde_json::to_vec_pretty(&manifest).map_err(|error| error.to_string())?;
    let mut sizes = Vec::with_capacity(entries.len());
    for (_, source) in &entries {
        sizes.push(match source {
            Some(source) => fs::metadata(source)
                .map_err(|error| format!("Could not read {}: {error}", source.display()))?
                .len(),
            None => 0,
        });
    }
    let total = sizes.iter().sum::<u64>() + encoded.len() as u64;

    // SD cards are large, so the zip streams to a temporary file that replaces the destination
    // only once it is complete.
    let file_name = destination
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| format!("Invalid output path: {}", destination.display()))?;
    let temporary =
        destination.with_file_name(format!(".{file_name}.{}.tmp", std::process::id()));
    let result = (|| {
        let file = fs::File::create(&temporary)
            .map_err(|error| format!("Could not create {}: {error}", temporary.display()))?;
        let mut zip = zip::ZipWriter::new(io::BufWriter::new(file));
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        let zip_error = |error: zip::result::ZipError| format!("Could not write the zip: {error}");
        zip.start_file(MANIFEST_FILE, options).map_err(zip_error)?;
        zip.write_all(&encoded).map_err(|error| error.to_string())?;
        let mut written = encoded.len() as u64;
        on_progress(written, total);
        let mut buffer = vec![0u8; 1024 * 1024];
        for ((name, source), size) in entries.iter().zip(sizes) {
            if cancelled() {
                return Err(EXPORT_CANCELLED.into());
            }
            let Some(source) = source else {
                zip.add_directory(name.as_str(), options).map_err(zip_error)?;
                continue;
            };
            zip.start_file(
                name.as_str(),
                options.large_file(size >= u64::from(u32::MAX)),
            )
            .map_err(zip_error)?;
            let mut input = fs::File::open(source)
                .map_err(|error| format!("Could not read {}: {error}", source.display()))?;
            let add_error =
                |error: io::Error| format!("Could not add {} to the zip: {error}", source.display());
            loop {
                if cancelled() {
                    return Err(EXPORT_CANCELLED.into());
                }
                let read = input.read(&mut buffer).map_err(add_error)?;
                if read == 0 {
                    break;
                }
                zip.write_all(&buffer[..read]).map_err(add_error)?;
                // A file that grew since it was measured must not push progress past the total.
                written = (written + read as u64).min(total);
                on_progress(written, total);
            }
        }
        let writer = zip.finish().map_err(zip_error)?;
        writer
            .into_inner()
            .map_err(|error| error.to_string())?
            .sync_all()
            .map_err(|error| error.to_string())?;
        // The finished zip only replaces the destination if the export was not cancelled meanwhile.
        if cancelled() {
            return Err(EXPORT_CANCELLED.into());
        }
        fs::rename(&temporary, destination).map_err(|error| {
            format!("Could not write {}: {error}", destination.display())
        })
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

/// A zipped export holds a launcher, an SD card, and a save, so it may be large, but not this large.
const MAX_ZIP_BYTES: u64 = 32 * 1024 * 1024 * 1024;
const MAX_ZIP_ENTRIES: usize = 65_536;

/// Extracts a zipped export into `destination`, refusing entries that would land outside it.
fn unpack_zip(source: &Path, destination: &Path, name: &str) -> Result<(), String> {
    let file = fs::File::open(source).map_err(|error| format!("Could not read {name}: {error}"))?;
    let mut archive = zip::ZipArchive::new(io::BufReader::new(file))
        .map_err(|error| format!("{name} is not a valid zip: {error}"))?;
    if archive.len() > MAX_ZIP_ENTRIES {
        return Err(format!("{name} holds too many files to be a game config"));
    }
    let mut total = 0u64;
    for index in 0..archive.len() {
        let mut entry = archive
            .by_index(index)
            .map_err(|error| format!("Could not read {name}: {error}"))?;
        let entry_name = entry.name().map_or_else(|_| format!("entry {index}"), |name| name.into_owned());
        let relative = entry
            .enclosed_name()
            .filter(|_| !entry.is_symlink())
            .ok_or_else(|| format!("{name} contains an unsafe entry: {entry_name}"))?;
        let target = destination.join(relative);
        if entry.is_dir() {
            fs::create_dir_all(&target)
                .map_err(|error| format!("Could not create {}: {error}", target.display()))?;
            continue;
        }
        let size = entry.size();
        total = total.saturating_add(size);
        if total > MAX_ZIP_BYTES {
            return Err(format!("{name} is too large to be a game config"));
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)
                .map_err(|error| format!("Could not create {}: {error}", parent.display()))?;
        }
        let mut output = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&target)
            .map_err(|error| format!("Could not extract {entry_name}: {error}"))?;
        // An entry may not inflate past the size it declares.
        let copied = io::copy(&mut (&mut entry).take(size.saturating_add(1)), &mut output)
            .map_err(|error| format!("Could not extract {entry_name}: {error}"))?;
        if copied > size {
            return Err(format!("{name} is damaged: {entry_name} is larger than it claims"));
        }
    }
    Ok(())
}

/// Writes a bundle's manifest and Gecko codes into `destination`.
fn unpack_bundle(bundle: GameConfigBundle, destination: &Path) -> Result<(), String> {
    if bundle.brawlback_game_config != BUNDLE_FORMAT_VERSION {
        return Err(format!(
            "This game config was exported by a newer Brawlback (format {}); update to import it",
            bundle.brawlback_game_config
        ));
    }
    let mut manifest = bundle.manifest;
    fs::create_dir_all(destination).map_err(|error| error.to_string())?;
    match (manifest.gecko_codes.as_deref(), bundle.gecko_codes) {
        (_, Some(codes)) => {
            if codes.len() > MAX_GECKO_CODES_BYTES {
                return Err("The game config's Gecko codes are too large".into());
            }
            fs::write(destination.join(GECKO_CODES_FILE), codes)
                .map_err(|error| format!("Could not write the Gecko codes: {error}"))?;
            manifest.gecko_codes = Some(GECKO_CODES_FILE.into());
        }
        (Some(_), None) => {
            return Err("The game config names a Gecko code file but does not include it".into());
        }
        (None, None) => {}
    }
    let encoded = serde_json::to_vec_pretty(&manifest).map_err(|error| error.to_string())?;
    fs::write(destination.join(MANIFEST_FILE), encoded).map_err(|error| error.to_string())
}

/// Reads a dropped `.json`: an exported config, or `None` for a plain manifest.
fn read_bundle(path: &Path, name: &str) -> Result<Option<GameConfigBundle>, String> {
    let size = fs::metadata(path).map_err(|error| error.to_string())?.len();
    if size > MAX_BUNDLE_BYTES {
        return Err(format!("{name} is too large to be a game config"));
    }
    let bytes = fs::read(path).map_err(|error| format!("Could not read {name}: {error}"))?;
    let value: serde_json::Value = serde_json::from_slice(&bytes)
        .map_err(|error| format!("{name} is not valid JSON: {error}"))?;
    if value.get("brawlback_game_config").is_none() {
        return Ok(None);
    }
    serde_json::from_value(value)
        .map(Some)
        .map_err(|error| format!("{name} is not a valid exported game config: {error}"))
}

/// Copies a dropped config (an exported `.json`, a config folder, or its `game.json`) into the
/// user configs and returns its folder name. Nothing is installed unless the copy resolves and
/// claims a key or game no other config defines. Files the player has not chosen yet are allowed;
/// the config lists them until the player picks their copies.
pub fn import_user_config(roots: &GameConfigRoots, source: &Path) -> Result<String, String> {
    fs::create_dir_all(&roots.user)
        .map_err(|error| format!("Could not create {}: {error}", roots.user.display()))?;
    let work = roots.user.join(format!(".import-{}", unique_suffix()));
    fs::create_dir_all(&work)
        .map_err(|error| format!("Could not create {}: {error}", work.display()))?;
    let result = (|| {
        let source_name = source
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("the dropped item")
            .to_string();
        let zipped = source.is_file() && has_extension(source, &["zip"]);
        let bundle = if source.is_file() && has_extension(source, &["json"]) {
            read_bundle(source, &source_name)?
        } else {
            None
        };
        // An unpacked export is already a private copy, so it is installed without copying again.
        let unpacked = zipped || bundle.is_some();
        let search_root = if zipped {
            let destination = work.join("zip");
            unpack_zip(source, &destination, &source_name)?;
            destination
        } else if let Some(bundle) = bundle {
            let destination = work.join("bundle");
            unpack_bundle(bundle, &destination)?;
            destination
        } else if source.is_dir() {
            source.to_path_buf()
        } else if source.is_file() && source_name.eq_ignore_ascii_case(MANIFEST_FILE) {
            source
                .parent()
                .ok_or_else(|| format!("{source_name} has no folder"))?
                .to_path_buf()
        } else {
            return Err(format!(
                "{source_name} is not a game config; drop an exported .json or .zip, a config folder, or its {MANIFEST_FILE}"
            ));
        };
        let config_directory = locate_config_directory(&search_root, &source_name)?;
        // A config without a display name is named after what was dropped.
        let fallback_name = if unpacked {
            Path::new(&source_name).file_stem()
        } else {
            config_directory.file_name()
        }
        .and_then(|name| name.to_str())
        .unwrap_or("game")
        .to_string();
        if !unpacked {
            let user_root = roots
                .user
                .canonicalize()
                .map_err(|error| error.to_string())?;
            let canonical = config_directory
                .canonicalize()
                .map_err(|error| error.to_string())?;
            if canonical.starts_with(&user_root) {
                return Err(format!("{source_name} is already one of your game configs"));
            }
        }

        // Reject a config that cannot be installed before copying its folder.
        let manifest = read_manifest(&config_directory)?;
        manifest.validate()?;
        let claim = manifest.claim();
        let catalog = GameConfigCatalog::load(roots)?;
        if let Some(conflict) = catalog.entries.iter().find(|entry| {
            entry
                .manifest
                .as_ref()
                .is_some_and(|other| other.claim() == claim)
        }) {
            return Err(format!("{} already defines {claim}", conflict.label()));
        }

        let staging = if unpacked {
            config_directory
        } else {
            let staging = work.join("config");
            place_tree(&config_directory, &staging, false)?;
            staging
        };
        resolve_manifest_files(&staging, &manifest, roots.launchers.as_deref(), None, true)?;

        let base = folder_slug(manifest.name.as_deref().unwrap_or(&fallback_name));
        let folder = (1..)
            .map(|index| {
                if index == 1 {
                    base.clone()
                } else {
                    format!("{base}-{index}")
                }
            })
            .find(|candidate| !roots.user.join(candidate).exists())
            .expect("an unused folder name");
        fs::rename(&staging, roots.user.join(&folder))
            .map_err(|error| format!("Could not install {USER_ROOT_NAME}/{folder}: {error}"))?;
        Ok(folder)
    })();
    let _ = fs::remove_dir_all(&work);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_root(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "brawlback-game-config-{name}-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("create game-config fixture");
        root
    }

    fn roots(root: &Path) -> GameConfigRoots {
        let launchers = root.join("Launcher");
        fs::create_dir_all(&launchers).expect("create launcher folder");
        GameConfigRoots::in_directory(root, Some(launchers))
    }

    #[test]
    fn bundled_sd_card_is_imported_beside_the_user_configs() {
        let root = test_root("bundled-sd");
        let client = root.join("Client");
        let roots = GameConfigRoots {
            bundled: root.join("Resources"),
            ..GameConfigRoots::in_directory(&client, None)
        };
        let brawl = write_config(
            &roots.bundled,
            "brawl",
            serde_json::json!({
                "schema_version": 2, "type": "brawl_mod", "name": "Brawl", "key": "brawl",
                "game_id": "ID-Brawl Netplay Launcher", "revision": 0,
                "launcher": { "bundled": "Brawl Netplay Launcher.dol" },
                "base_disc": ["RSBE01"], "frame_boundary": "vi_begin_field",
                "sd_card": "Brawl_V4.raw"
            }),
        );
        let target = client.join("GameConfigs/brawl/Brawl_V4.raw");

        let slot = roots.bundled_sd_card("brawl").expect("brawl SD slot");
        assert_eq!(slot.current, None);
        assert_eq!(slot.import_target, target);

        fs::create_dir_all(target.parent().unwrap()).unwrap();
        fs::write(&target, b"imported").unwrap();
        assert_eq!(roots.bundled_sd_card("brawl").unwrap().current, Some(target.clone()));

        // If the release ships its own SD card, that one wins over the imported one.
        fs::write(brawl.join("Brawl_V4.raw"), b"bundled").unwrap();
        assert_eq!(
            roots.bundled_sd_card("brawl").unwrap().current,
            Some(brawl.join("Brawl_V4.raw"))
        );
        assert!(roots.bundled_sd_card("missing").is_err());
        fs::remove_dir_all(root).expect("remove fixture");
    }

    fn write_config(root: &Path, folder: &str, manifest: serde_json::Value) -> PathBuf {
        let directory = root.join(folder);
        fs::create_dir_all(&directory).expect("create config folder");
        fs::write(
            directory.join(MANIFEST_FILE),
            serde_json::to_vec_pretty(&manifest).expect("encode manifest"),
        )
        .expect("write manifest");
        directory
    }

    #[test]
    fn generic_boundary_defaults_to_pre_si_poll() {
        assert_eq!(DEFAULT_FRAME_BOUNDARY, 5);
        assert_eq!(GameConfigFrameBoundary::ViBeginField.as_ticket_value(), 1);
        assert_eq!(GameConfigFrameBoundary::ViPreSiPoll.as_ticket_value(), 5);
    }

    #[test]
    fn launcher_identity_matches_dolphin() {
        assert_eq!(
            launcher_game_id("Project+ Netplay Launcher.dol"),
            "ID-Project+ Netplay Launcher"
        );
        assert_eq!(launcher_game_id("boot.v2.elf"), "ID-boot.v2");
        assert_eq!(launcher_game_id("launcher"), "ID-launcher");
    }

    #[test]
    fn resolves_disc_config_and_adjacent_assets() {
        let root = test_root("disc");
        let roots = roots(&root);
        let game = write_config(
            &roots.bundled,
            "test-game",
            serde_json::json!({
                "schema_version": 1,
                "game_id": "TEST01",
                "revision": 2,
                "frame_boundary": "vi_end_field",
                "gecko_codes": "codes.ini",
                "sd_card": "sd.raw",
                "save": { "type": "wii_nand", "path": "nand" }
            }),
        );
        fs::create_dir_all(game.join("nand")).expect("create NAND");
        fs::write(game.join("sd.raw"), b"sd").expect("write SD");
        fs::write(
            game.join("codes.ini"),
            "[Gecko]\n$Test\n04000000 60000000\n",
        )
        .expect("write codes");

        let catalog = GameConfigCatalog::load(&roots).expect("load catalog");
        let config = catalog
            .for_game("dolphin:TEST01:2:0:1:0:0", "TEST01", 2)
            .expect("resolve config")
            .expect("matching config");
        assert_eq!(config.frame_boundary, Some(2));
        assert_eq!(config.key, None);
        assert!(config
            .gecko_codes_path
            .as_ref()
            .is_some_and(|path| path.is_file()));
        assert!(matches!(&config.sd_card, Some(ResolvedSdCard::File(path)) if path.is_file()));
        assert!(config
            .wii_nand_path
            .as_ref()
            .is_some_and(|path| path.is_dir()));
        assert!(catalog
            .by_identity("TEST01", 3)
            .expect("other revision")
            .is_none());
        fs::remove_dir_all(root).expect("remove fixture");
    }

    #[test]
    fn launcher_configs_are_keyed_and_need_their_boot_file() {
        let root = test_root("launcher");
        let roots = roots(&root);
        write_config(
            &roots.bundled,
            "project-plus",
            serde_json::json!({
                "schema_version": 2,
                "type": "brawl_mod",
                "name": "Project+",
                "key": "project-plus",
                "game_id": "ID-Project+ Netplay Launcher",
                "revision": 0,
                "launcher": { "bundled": "Project+ Netplay Launcher.dol" },
                "base_disc": ["RSBE01", "RSBP01"],
                "sd_card": { "user_file": "project_plus_sd" },
                "controller_tags": true,
                "replay_folder": "Project+"
            }),
        );
        write_config(
            &roots.user,
            "my-mod",
            serde_json::json!({
                "schema_version": 2,
                "type": "brawl_mod",
                "game_id": "ID-mod",
                "revision": 0,
                "launcher": { "path": "mod.dol" }
            }),
        );

        let catalog = GameConfigCatalog::load(&roots).expect("load catalog");
        let error = catalog
            .by_key("project-plus")
            .expect_err("launcher is missing");
        assert!(
            error.contains("Project+ Netplay Launcher.dol was not found"),
            "{error}"
        );
        assert!(catalog
            .by_key("config:ID-mod:0")
            .expect_err("mod.dol is missing")
            .contains("Launcher"));

        fs::write(
            roots
                .launchers
                .as_ref()
                .unwrap()
                .join("Project+ Netplay Launcher.dol"),
            b"dol",
        )
        .expect("write launcher");
        fs::write(roots.user.join("my-mod").join("mod.dol"), b"dol").expect("write mod");
        let catalog = GameConfigCatalog::load(&roots).expect("reload catalog");
        let project_plus = catalog
            .by_key("project-plus")
            .expect("valid config")
            .expect("project-plus");
        assert_eq!(
            project_plus.sd_card,
            Some(ResolvedSdCard::UserFile(GameConfigUserFile::ProjectPlusSd))
        );
        assert_eq!(project_plus.base_disc, ["RSBE01", "RSBP01"]);
        assert_eq!(
            catalog
                .by_replay_folder("Project+")
                .and_then(|config| config.key.as_deref()),
            Some("project-plus")
        );
        assert!(catalog
            .by_key("config:ID-mod:0")
            .expect("valid mod")
            .is_some_and(|config| config
                .launcher_path
                .as_ref()
                .is_some_and(|path| path.is_file())));
        // Launcher configs are only reachable through their key, not their DOL's identity.
        assert!(catalog
            .by_identity("ID-Project+ Netplay Launcher", 0)
            .expect("identity lookup")
            .is_none());

        let view = catalog.view(&roots);
        assert_eq!(view.bundled_launchers, ["Project+ Netplay Launcher.dol"]);
        assert_eq!(view.configs.len(), 2);
        fs::remove_dir_all(root).expect("remove fixture");
    }

    #[test]
    fn offline_launchers_are_optional_launcher_files() {
        let manifest = |offline: serde_json::Value| -> GameConfigManifest {
            serde_json::from_value(serde_json::json!({
                "schema_version": 2,
                "type": "brawl_mod",
                "game_id": "ID-mod",
                "revision": 0,
                "launcher": { "bundled": "mod.dol" },
                "offline_launcher": offline
            }))
            .expect("parse manifest")
        };
        // Its identity differs from the netplay launcher's, which only matters to peers.
        assert!(manifest(serde_json::json!({ "bundled": "Mod Offline.dol" }))
            .validate()
            .is_ok());
        assert!(manifest(serde_json::json!({ "path": "" })).validate().is_ok());
        assert!(manifest(serde_json::json!({ "bundled": "mod.iso" }))
            .validate()
            .is_err());
        assert!(manifest(serde_json::json!({ "bundled": "../mod.dol" }))
            .validate()
            .is_err());

        let mut no_launcher = manifest(serde_json::json!({ "bundled": "Mod Offline.dol" }));
        no_launcher.launcher = None;
        assert!(no_launcher.validate().is_err());
        let mut game = manifest(serde_json::json!({ "bundled": "Mod Offline.dol" }));
        game.kind = Some(GameConfigType::Game);
        game.launcher = None;
        assert!(game.validate().is_err());
    }

    #[test]
    fn repository_configs_resolve_with_a_legacy_local_sd() {
        let root = test_root("repository");
        let launchers = root.join("Launcher");
        fs::create_dir_all(&launchers).expect("create launcher folder");
        for name in [
            "vBrawl Netplay Launcher.dol",
            "Project+ Netplay Launcher.dol",
            "Project+ Offline Launcher.dol",
        ] {
            fs::write(launchers.join(name), b"dol").expect("write launcher");
        }
        let repository = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let bundled = root.join("packaged-configs");
        crate::bundled_dolphin::copy_missing(&repository.join("game-configs"), &bundled).unwrap();
        let old_configs = root.join(BUNDLED_ROOT_NAME);
        let old_sd = old_configs.join("vbrawl-netplay-launcher/vBrawl_V4.raw");
        fs::create_dir_all(old_sd.parent().unwrap()).unwrap();
        let packaged_sd = bundled.join("vbrawl/vBrawl_V4.raw");
        if packaged_sd.is_file() {
            fs::rename(packaged_sd, &old_sd).unwrap();
        } else {
            fs::write(&old_sd, b"local SD").unwrap();
        }
        let project_plus = old_configs.join("project-plus");
        fs::create_dir_all(&project_plus).unwrap();
        let packaged_manifest = fs::read(bundled.join("project-plus/game.json")).unwrap();
        let mut old_manifest: serde_json::Value = serde_json::from_slice(&packaged_manifest).unwrap();
        old_manifest.as_object_mut().unwrap().remove("offline_launcher");
        fs::write(project_plus.join(MANIFEST_FILE), old_manifest.to_string()).unwrap();
        let user_config = root.join(USER_ROOT_NAME).join("my-game");
        fs::create_dir_all(&user_config).unwrap();
        fs::write(user_config.join(MANIFEST_FILE), MELEE_CONFIG).unwrap();
        fs::write(user_config.join("codes.ini"), CODES).unwrap();
        let roots = GameConfigRoots {
            bundled,
            user: root.join(USER_ROOT_NAME),
            launchers: Some(launchers),
        };
        let catalog = GameConfigCatalog::load(&roots).expect("load repository configs");
        assert!(catalog.by_identity("GALE01", 2).unwrap().is_some());
        assert!(catalog.by_identity("RNEPDA", 0).unwrap().is_some());
        for entry in &catalog.entries {
            assert!(
                entry.resolved.is_ok(),
                "{}: {:?}",
                entry.label(),
                entry.resolved
            );
        }
        let brawl = catalog.by_key("brawl").unwrap().expect("Brawl config");
        assert_eq!(brawl.replay_folder.as_deref(), Some("Brawl"));
        assert!(matches!(
            &brawl.offline_launcher_path,
            Some(Err(error)) if error.contains("vBrawl Offline Launcher.dol")
        ));
        assert_eq!(
            brawl.sd_card,
            Some(ResolvedSdCard::File(old_sd.canonicalize().unwrap()))
        );
        let project_plus = catalog
            .by_key("project-plus")
            .unwrap()
            .expect("Project+ config");
        // Project+ only boots the NTSC-U Brawl disc.
        assert_eq!(project_plus.base_disc, ["RSBE01"]);
        assert_eq!(
            project_plus.offline_launcher_path,
            Some(Ok(root.join("Launcher/Project+ Offline Launcher.dol")))
        );
        assert_eq!(
            project_plus.sd_card,
            Some(ResolvedSdCard::UserFile(GameConfigUserFile::ProjectPlusSd))
        );
        assert_eq!(
            catalog
                .by_replay_folder("Project+")
                .and_then(|config| config.key.as_deref()),
            Some("project-plus")
        );
        fs::remove_dir_all(root).expect("remove fixture");
    }

    #[test]
    fn manifest_validation_rejects_inconsistent_definitions() {
        let base: GameConfigManifest = serde_json::from_value(serde_json::json!({
            "schema_version": 2,
            "type": "brawl_mod",
            "game_id": "ID-Launcher",
            "revision": 0,
            "launcher": { "bundled": "Launcher.dol" }
        }))
        .expect("parse manifest");
        assert!(base.validate().is_ok());

        let mut wrong_identity = base.clone();
        wrong_identity.game_id = "RSBE01".into();
        assert!(wrong_identity
            .validate()
            .unwrap_err()
            .contains("ID-Launcher"));

        let mut reserved_key = base.clone();
        reserved_key.key = Some("dolphin:RSBE01".into());
        assert!(reserved_key.validate().is_err());

        let mut escaping_launcher = base.clone();
        escaping_launcher.launcher = Some(GameConfigLauncher::Bundled("../Launcher.dol".into()));
        assert!(escaping_launcher.validate().is_err());

        let mut disc_with_key = base.clone();
        disc_with_key.launcher = None;
        disc_with_key.game_id = "RSBE01".into();
        disc_with_key.key = Some("brawl".into());
        assert!(disc_with_key
            .validate()
            .unwrap_err()
            .contains("requires a launcher"));

        // A launcher the player has not chosen yet has no file name to check.
        let mut unchosen = base.clone();
        unchosen.launcher = Some(GameConfigLauncher::Path(String::new()));
        assert!(unchosen.validate().is_ok());

        let mut legacy = base.clone();
        legacy.schema_version = 1;
        assert!(legacy.validate().unwrap_err().contains("schema_version 1"));

        let mut untyped = base.clone();
        untyped.kind = None;
        assert!(untyped.validate().unwrap_err().contains("type"));

        let mut game_with_launcher = base.clone();
        game_with_launcher.kind = Some(GameConfigType::Game);
        assert!(game_with_launcher
            .validate()
            .unwrap_err()
            .contains("launcher is a Brawl mod option"));

        let mut game = game_with_launcher.clone();
        game.launcher = None;
        game.game_id = "GALE01".into();
        game.revision = 2;
        assert!(game.validate().is_ok());
        game.sd_card = Some(GameConfigSdCard::Path("sd.raw".into()));
        assert!(game.validate().unwrap_err().contains("sd_card"));
        game.sd_card = None;
        game.controller_tags = true;
        assert!(game.validate().unwrap_err().contains("controller_tags"));

        // Schema 1 configs are Brawl mods when they mount an SD card.
        let mut v1: GameConfigManifest = serde_json::from_value(serde_json::json!({
            "schema_version": 1, "game_id": "RNEPDA", "revision": 0
        }))
        .unwrap();
        assert_eq!(v1.category(), GameConfigType::Game);
        v1.sd_card = Some(GameConfigSdCard::Path("sd.raw".into()));
        assert_eq!(v1.category(), GameConfigType::BrawlMod);
        assert!(v1.validate().is_ok());

        let mut duplicate_disc = base.clone();
        duplicate_disc.base_disc = vec!["RSBE01".into(), "RSBE01".into()];
        assert!(duplicate_disc.validate().is_err());

        // Known-good discs apply to games and Brawl mods alike, spelled as Dolphin prints MD5s.
        game.controller_tags = false;
        game.known_good_hashes = vec!["ab".repeat(16), "cd".repeat(16)];
        assert!(game.validate().is_ok());
        for invalid in ["AB".repeat(16), "ab".repeat(32), "zz".repeat(16)] {
            let mut bad_hash = game.clone();
            bad_hash.known_good_hashes = vec![invalid];
            assert!(bad_hash
                .validate()
                .unwrap_err()
                .contains("known_good_hashes"));
        }
        let mut duplicate_hash = game.clone();
        duplicate_hash.known_good_hashes = vec!["ab".repeat(16), "ab".repeat(16)];
        assert!(duplicate_hash
            .validate()
            .unwrap_err()
            .contains("more than once"));
        let mut too_many_hashes = game.clone();
        too_many_hashes.known_good_hashes = (0..=MAX_KNOWN_GOOD_HASHES)
            .map(|index| format!("{index:032x}"))
            .collect();
        assert!(too_many_hashes.validate().unwrap_err().contains("at most"));
        // A launcher's known-good discs are its base discs.
        let mut launcher_hashes = base.clone();
        launcher_hashes.known_good_hashes = vec!["ab".repeat(16)];
        assert!(launcher_hashes
            .validate()
            .unwrap_err()
            .contains("base_disc"));
        launcher_hashes.base_disc = vec!["RSBE01".into()];
        assert!(launcher_hashes.validate().is_ok());
        v1.known_good_hashes = vec!["ab".repeat(16)];
        assert!(v1.validate().unwrap_err().contains("schema_version 1"));

        assert!(
            serde_json::from_value::<GameConfigManifest>(serde_json::json!({
                "schema_version": 2,
                "type": "brawl_mod",
                "game_id": "RSBE01",
                "revision": 0,
                "unknown": true
            }))
            .is_err()
        );
    }

    #[test]
    fn conflicting_configs_only_block_the_game_they_claim() {
        let root = test_root("conflict");
        let roots = roots(&root);
        let manifest =
            serde_json::json!({ "schema_version": 1, "game_id": "TEST01", "revision": 0 });
        write_config(&roots.bundled, "first", manifest.clone());
        write_config(&roots.user, "second", manifest);
        write_config(
            &roots.bundled,
            "other",
            serde_json::json!({ "schema_version": 1, "game_id": "OTHER1", "revision": 0 }),
        );
        let broken = root.join(BUNDLED_ROOT_NAME).join("broken");
        fs::create_dir_all(&broken).expect("create broken config");
        fs::write(broken.join(MANIFEST_FILE), b"{").expect("write broken manifest");

        let catalog = GameConfigCatalog::load(&roots).expect("load catalog");
        let error = catalog
            .by_identity("TEST01", 0)
            .expect_err("duplicates are rejected");
        assert!(error.contains("GameConfigs/first") && error.contains("UserGameConfigs/second"));
        assert!(catalog
            .by_identity("OTHER1", 0)
            .expect("unaffected")
            .is_some());
        assert!(catalog
            .entries
            .iter()
            .any(|entry| entry.folder == "broken" && entry.resolved.is_err()));
        fs::remove_dir_all(root).expect("remove fixture");
    }

    #[test]
    fn rejects_assets_outside_the_config_directory() {
        let root = test_root("escape");
        let roots = roots(&root);
        write_config(
            &roots.bundled,
            "test-game",
            serde_json::json!({
                "schema_version": 1,
                "game_id": "TEST01",
                "revision": 0,
                "sd_card": "../outside.raw"
            }),
        );
        fs::write(roots.bundled.join("outside.raw"), b"sd").expect("write outside asset");

        let error = GameConfigCatalog::load(&roots)
            .expect("load catalog")
            .by_identity("TEST01", 0)
            .expect_err("parent traversal must be rejected");
        assert!(error.contains("relative path"), "{error}");
        fs::remove_dir_all(root).expect("remove fixture");
    }

    fn save_request(name: &str) -> SaveGameConfigRequest {
        SaveGameConfigRequest {
            folder: None,
            kind: GameConfigType::BrawlMod,
            name: name.into(),
            key: None,
            game_id: "ID-mod".into(),
            revision: 0,
            launcher: None,
            offline_launcher: None,
            base_disc: Vec::new(),
            frame_boundary: Some(GameConfigFrameBoundary::ViEndField),
            gecko_codes: String::new(),
            sd_card: None,
            save: None,
            controller_tags: false,
            replay_folder: None,
            known_good_hashes: Vec::new(),
        }
    }

    const MELEE_CONFIG: &[u8] = br#"{
        "schema_version": 2, "type": "game", "name": "Melee Netplay",
        "game_id": "GALE01", "revision": 2, "gecko_codes": "codes.ini"
    }"#;
    const CODES: &[u8] = b"[Gecko]\n$Code\n04000000 60000000\n";

    fn installed_folders(roots: &GameConfigRoots) -> std::collections::BTreeSet<String> {
        fs::read_dir(&roots.user)
            .expect("read user root")
            .filter_map(Result::ok)
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn imports_dropped_folders_and_manifests() {
        let root = test_root("import");
        let roots = roots(&root);
        let sources = root.join("sources");

        // A folder, named after the manifest's display name, leaving the original untouched.
        let folder_source = sources.join("downloaded config");
        fs::create_dir_all(&folder_source).expect("create source");
        fs::write(folder_source.join(MANIFEST_FILE), MELEE_CONFIG).expect("write manifest");
        fs::write(folder_source.join("codes.ini"), CODES).expect("write codes");
        let folder = import_user_config(&roots, &folder_source).expect("import folder");
        assert_eq!(folder, "melee-netplay");
        assert!(folder_source.join(MANIFEST_FILE).is_file());
        let catalog = GameConfigCatalog::load(&roots).expect("load catalog");
        assert!(catalog.by_identity("GALE01", 2).expect("valid").is_some());

        // The same config again claims a game that is already configured.
        let duplicate = import_user_config(&roots, &folder_source.join(MANIFEST_FILE))
            .expect_err("duplicate import");
        assert!(
            duplicate.contains("already defines game GALE01 revision 2"),
            "{duplicate}"
        );
        let own = import_user_config(&roots, &roots.user.join(&folder))
            .expect_err("re-importing an installed config");
        assert!(own.contains("already one of your game configs"), "{own}");

        // A folder wrapping the config is named after the config's folder when it has no name.
        let wrapper = sources.join("download");
        write_config(
            &wrapper,
            "Twilight Princess",
            serde_json::json!({ "schema_version": 2, "type": "game", "game_id": "RZDE01", "revision": 0 }),
        );
        assert_eq!(
            import_user_config(&roots, &wrapper).expect("import wrapped folder"),
            "twilight-princess"
        );

        // Folders with several configs, missing assets, or no config at all are refused.
        let pack = sources.join("pack");
        write_config(
            &pack,
            "a",
            serde_json::json!({ "schema_version": 1, "game_id": "AAAE01", "revision": 0 }),
        );
        write_config(
            &pack,
            "b",
            serde_json::json!({ "schema_version": 1, "game_id": "BBBE01", "revision": 0 }),
        );
        assert!(import_user_config(&roots, &pack)
            .unwrap_err()
            .contains("more than one game config"));
        let missing = write_config(
            &sources,
            "missing",
            serde_json::json!({ "schema_version": 2, "type": "game", "game_id": "MISE01", "revision": 0, "gecko_codes": "codes.ini" }),
        );
        assert!(import_user_config(&roots, &missing)
            .unwrap_err()
            .contains("Gecko code file"));
        fs::write(sources.join("notes.txt"), b"not a config").expect("write unrelated file");
        assert!(import_user_config(&roots, &sources.join("notes.txt"))
            .unwrap_err()
            .contains("is not a game config"));
        fs::write(sources.join("other.json"), br#"{"hello": "world"}"#).expect("write json");
        assert!(import_user_config(&roots, &sources.join("other.json"))
            .unwrap_err()
            .contains("is not a game config"));

        // Failed imports leave nothing behind.
        assert_eq!(
            installed_folders(&roots),
            ["melee-netplay", "twilight-princess"]
                .map(String::from)
                .into()
        );
        fs::remove_dir_all(root).expect("remove fixture");
    }

    fn local(path: &Path) -> String {
        path.to_string_lossy().into_owned()
    }

    #[test]
    fn exports_leave_player_files_for_the_importer_to_choose() {
        let root = test_root("export");
        let roots = roots(&root);
        let sources = root.join("sources");
        fs::create_dir_all(sources.join("NAND").join("title")).expect("create sources");
        fs::write(sources.join("minus sd.raw"), b"sd").expect("write SD");
        fs::write(sources.join("NAND").join("title").join("save.bin"), b"save")
            .expect("write NAND file");

        let mut request = save_request("Brawl Minus");
        request.game_id = "RSBE09".into();
        request.sd_card = Some(SdCardInput::Local {
            path: local(&sources.join("minus sd.raw")),
        });
        request.save = Some(SaveInput {
            kind: GameConfigSaveType::WiiNand,
            file: ConfigFileInput::Local {
                path: local(&sources.join("NAND")),
            },
        });
        request.gecko_codes = "$Code\n04000000 60000000".into();
        request.known_good_hashes = vec!["ab".repeat(16)];
        let folder = save_user_config(&roots, &request).expect("create config");

        let exported = sources.join("Brawl Minus.json");
        export_user_config(&roots, &folder, &exported).expect("export");
        let text = fs::read_to_string(&exported).expect("read export");
        assert!(
            !text.contains("minus sd.raw") && !text.contains("NAND"),
            "{text}"
        );
        let bundle: GameConfigBundle = serde_json::from_str(&text).expect("parse export");
        assert_eq!(bundle.brawlback_game_config, 1);
        assert_eq!(
            bundle.gecko_codes.as_deref(),
            Some("[Gecko]\n$Code\n04000000 60000000\n")
        );
        assert_eq!(
            bundle.manifest.sd_card,
            Some(GameConfigSdCard::Path(String::new()))
        );
        assert_eq!(
            bundle.manifest.save.as_ref().map(|save| save.path.as_str()),
            Some("")
        );
        // Known-good hashes describe the game, not the exporter's files, so they travel with it.
        assert_eq!(bundle.manifest.known_good_hashes, vec!["ab".repeat(16)]);
        assert!(export_user_config(&roots, "missing", &sources.join("x.json")).is_err());

        // Importing is refused while the original exists.
        assert!(import_user_config(&roots, &exported)
            .unwrap_err()
            .contains("already defines"));
        delete_user_config(&roots, &folder).expect("delete original");

        // The import installs, and the config lists what the player still has to choose.
        let imported = import_user_config(&roots, &exported).expect("import export");
        assert_eq!(imported, "brawl-minus");
        assert_eq!(
            installed_files(&roots.user.join(&imported)),
            [GECKO_CODES_FILE, MANIFEST_FILE]
        );
        let catalog = GameConfigCatalog::load(&roots).expect("load catalog");
        let missing = catalog
            .by_identity("RSBE09", 0)
            .expect_err("SD card not chosen");
        assert!(missing.contains("SD card image not chosen"), "{missing}");

        // Choosing the player's own files makes it playable.
        let mut choose = save_request("Brawl Minus");
        choose.folder = Some(imported.clone());
        choose.game_id = "RSBE09".into();
        choose.sd_card = request.sd_card.take();
        choose.save = request.save.take();
        choose.gecko_codes = "$Code\n04000000 60000000".into();
        save_user_config(&roots, &choose).expect("choose files");
        let catalog = GameConfigCatalog::load(&roots).expect("reload catalog");
        let config = catalog
            .by_identity("RSBE09", 0)
            .expect("valid config")
            .expect("chosen config");
        assert_eq!(
            config.sd_card,
            Some(ResolvedSdCard::File(
                sources.join("minus sd.raw").canonicalize().unwrap()
            ))
        );

        // Exports from a newer client, or that lose their codes, are refused.
        let tampered = |name: &str, change: &dyn Fn(&mut serde_json::Value)| {
            let mut value: serde_json::Value = serde_json::from_str(&text).unwrap();
            value["manifest"]["game_id"] = "RSBE10".into();
            change(&mut value);
            let path = sources.join(name);
            fs::write(&path, serde_json::to_vec(&value).unwrap()).unwrap();
            import_user_config(&roots, &path).unwrap_err()
        };
        assert!(tampered("newer.json", &|value| {
            value["brawlback_game_config"] = 2.into();
        })
        .contains("newer Brawlback"));
        assert!(tampered("codeless.json", &|value| {
            value.as_object_mut().unwrap().remove("gecko_codes");
        })
        .contains("does not include it"));
        assert!(tampered("extra.json", &|value| {
            value["files"] = serde_json::json!({});
        })
        .contains("not a valid exported game config"));
        assert_eq!(
            installed_folders(&roots),
            ["brawl-minus"].map(String::from).into()
        );
        fs::remove_dir_all(root).expect("remove fixture");
    }

    #[test]
    fn zipped_exports_carry_the_players_files() {
        let root = test_root("export-zip");
        let roots = roots(&root);
        let sources = root.join("sources");
        fs::create_dir_all(sources.join("NAND").join("title")).expect("create sources");
        fs::write(sources.join("Minus.dol"), b"launcher").expect("write launcher");
        fs::write(sources.join("minus sd.raw"), b"sd card").expect("write SD");
        fs::write(sources.join("NAND").join("title").join("save.bin"), b"save")
            .expect("write NAND file");

        let mut request = save_request("Brawl Minus");
        request.game_id = "ID-Minus".into();
        request.launcher = Some(LauncherInput::Local {
            path: local(&sources.join("Minus.dol")),
        });
        request.base_disc = vec!["RSBE01".into()];
        request.sd_card = Some(SdCardInput::Local {
            path: local(&sources.join("minus sd.raw")),
        });
        request.save = Some(SaveInput {
            kind: GameConfigSaveType::WiiNand,
            file: ConfigFileInput::Local {
                path: local(&sources.join("NAND")),
            },
        });
        request.gecko_codes = "$Code\n04000000 60000000".into();
        let folder = save_user_config(&roots, &request).expect("create config");

        let exported = sources.join("Brawl Minus.zip");

        // A cancelled export writes nothing, not even its temporary file.
        let progressed = std::cell::Cell::new(false);
        let cancelled = export_user_config_zip(
            &roots,
            &folder,
            &exported,
            &mut |_, _| progressed.set(true),
            &|| progressed.get(),
        );
        assert_eq!(cancelled.unwrap_err(), EXPORT_CANCELLED);
        assert_eq!(
            installed_files(&sources),
            ["Minus.dol", "NAND", "minus sd.raw"]
        );

        let mut progress = Vec::new();
        export_user_config_zip(
            &roots,
            &folder,
            &exported,
            &mut |written, total| progress.push((written, total)),
            &|| false,
        )
        .expect("export zip");
        let &(written, total) = progress.last().expect("progress reported");
        assert_eq!(written, total);
        assert!(progress.windows(2).all(|pair| pair[0].0 <= pair[1].0));
        delete_user_config(&roots, &folder).expect("delete original");

        // The import carries the files inside its folder, so nothing is left to choose.
        let imported = import_user_config(&roots, &exported).expect("import zip");
        let directory = roots.user.join(&imported);
        assert_eq!(
            installed_files(&directory),
            [GECKO_CODES_FILE, MANIFEST_FILE, "launcher", "save", "sd"]
        );
        let manifest = read_manifest(&directory).expect("read imported manifest");
        assert_eq!(
            manifest.launcher,
            Some(GameConfigLauncher::Path("launcher/Minus.dol".into()))
        );
        assert_eq!(
            manifest.sd_card,
            Some(GameConfigSdCard::Path("sd/minus sd.raw".into()))
        );
        assert_eq!(
            manifest.save.as_ref().map(|save| save.path.as_str()),
            Some("save/NAND")
        );
        assert_eq!(
            fs::read(directory.join("save/NAND/title/save.bin")).unwrap(),
            b"save"
        );
        let catalog = GameConfigCatalog::load(&roots).expect("load catalog");
        let config = catalog
            .by_key("config:ID-Minus:0")
            .expect("valid config")
            .expect("imported config");
        assert_eq!(
            config.sd_card,
            Some(ResolvedSdCard::File(
                directory.join("sd/minus sd.raw").canonicalize().unwrap()
            ))
        );

        // Games have no player files to carry.
        let mut game = save_request("Melee");
        game.kind = GameConfigType::Game;
        game.game_id = "GALE01".into();
        game.frame_boundary = None;
        let game_folder = save_user_config(&roots, &game).expect("create game config");
        assert!(export_user_config_zip(
            &roots,
            &game_folder,
            &sources.join("melee.zip"),
            &mut |_, _| {},
            &|| false,
        )
        .unwrap_err()
            .contains("Only Brawl mod configs"));

        // Entries that escape the config folder are refused.
        let unsafe_zip = sources.join("unsafe.zip");
        let mut zip = zip::ZipWriter::new(fs::File::create(&unsafe_zip).unwrap());
        zip.start_file("../escape.txt", zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(b"x").unwrap();
        zip.finish().unwrap();
        assert!(import_user_config(&roots, &unsafe_zip)
            .unwrap_err()
            .contains("unsafe entry"));
        assert!(!root.join("escape.txt").exists());
        fs::remove_dir_all(root).expect("remove fixture");
    }

    #[test]
    fn launcher_banners_travel_with_their_launchers() {
        let root = test_root("launcher-banners");
        let roots = roots(&root);
        let sources = root.join("sources");
        fs::create_dir_all(&sources).expect("create sources");
        for name in [
            "Mod Netplay.dol",
            "Mod Netplay.png",
            "Mod Netplay.xml",
            "Mod Offline.dol",
            "Mod Offline.png",
            "icon.png",
        ] {
            fs::write(sources.join(name), name).expect("write source file");
        }

        let mut request = save_request("Mod");
        request.game_id = "ID-Mod Netplay".into();
        request.launcher = Some(LauncherInput::Local {
            path: local(&sources.join("Mod Netplay.dol")),
        });
        request.offline_launcher = Some(LauncherInput::Local {
            path: local(&sources.join("Mod Offline.dol")),
        });
        let folder = save_user_config(&roots, &request).expect("create config");
        // Dolphin's game list scans the player's own launchers for their banners.
        assert_eq!(
            config_launcher_files(&roots),
            [
                sources.join("Mod Netplay.dol").canonicalize().unwrap(),
                sources.join("Mod Offline.dol").canonicalize().unwrap(),
            ]
        );

        // A zipped export carries each launcher's own banner and metadata, and nothing else.
        let exported = root.join("Mod.zip");
        export_user_config_zip(&roots, &folder, &exported, &mut |_, _| {}, &|| false)
            .expect("export zip");
        delete_user_config(&roots, &folder).expect("delete original");
        let imported = import_user_config(&roots, &exported).expect("import zip");
        let directory = roots.user.join(&imported);
        let expected_launchers = ["Mod Netplay.dol", "Mod Netplay.png", "Mod Netplay.xml"];
        let expected_offline = ["Mod Offline.dol", "Mod Offline.png"];
        assert_eq!(installed_files(&directory.join("launcher")), expected_launchers);
        assert_eq!(installed_files(&directory.join("offline-launcher")), expected_offline);
        assert_eq!(
            config_launcher_files(&roots),
            [
                directory.join("launcher/Mod Netplay.dol").canonicalize().unwrap(),
                directory.join("offline-launcher/Mod Offline.dol").canonicalize().unwrap(),
            ]
        );

        // Saving rebuilds the folder and keeps them beside their launchers.
        let mut edit = save_request("Mod");
        edit.folder = Some(imported.clone());
        edit.game_id = request.game_id.clone();
        edit.launcher = Some(LauncherInput::Existing {
            path: "launcher/Mod Netplay.dol".into(),
        });
        edit.offline_launcher = Some(LauncherInput::Existing {
            path: "offline-launcher/Mod Offline.dol".into(),
        });
        save_user_config(&roots, &edit).expect("save imported config");
        assert_eq!(installed_files(&directory.join("launcher")), expected_launchers);
        assert_eq!(installed_files(&directory.join("offline-launcher")), expected_offline);
        delete_user_config(&roots, &imported).expect("delete imported");

        // A dropped folder keeps a launcher at its top level, and saving keeps its banner there.
        let dropped = write_config(
            &root,
            "dropped",
            serde_json::json!({
                "schema_version": 2,
                "type": "brawl_mod",
                "name": "Dropped",
                "game_id": "ID-Mod Netplay",
                "revision": 0,
                "launcher": { "path": "./Mod Netplay.dol" }
            }),
        );
        for name in ["Mod Netplay.dol", "Mod Netplay.png", "Mod Netplay.xml"] {
            fs::copy(sources.join(name), dropped.join(name)).expect("copy launcher file");
        }
        let imported = import_user_config(&roots, &dropped).expect("import folder");
        let mut edit = save_request("Dropped");
        edit.folder = Some(imported.clone());
        edit.game_id = request.game_id.clone();
        edit.launcher = Some(LauncherInput::Existing {
            path: "Mod Netplay.dol".into(),
        });
        save_user_config(&roots, &edit).expect("save dropped config");
        assert_eq!(
            installed_files(&roots.user.join(&imported)),
            ["Mod Netplay.dol", "Mod Netplay.png", "Mod Netplay.xml", MANIFEST_FILE]
        );
        fs::remove_dir_all(root).expect("remove fixture");
    }

    fn installed_files(directory: &Path) -> Vec<String> {
        let mut names = fs::read_dir(directory)
            .expect("read config folder")
            .filter_map(Result::ok)
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect::<Vec<_>>();
        names.sort();
        names
    }

    #[test]
    fn editor_saves_rebuilds_and_deletes_user_configs() {
        let root = test_root("editor");
        let roots = roots(&root);
        let sources = root.join("sources");
        fs::create_dir_all(sources.join("NAND").join("title")).expect("create sources");
        fs::write(sources.join("mod.dol"), b"launcher").expect("write launcher");
        fs::write(sources.join("mod sd.raw"), b"sd").expect("write SD");
        fs::write(sources.join("NAND").join("title").join("save.bin"), b"save")
            .expect("write NAND file");

        // Player files are referenced where they are, not copied into the config.
        let mut request = save_request("My Mod: Deluxe!");
        request.launcher = Some(LauncherInput::Local {
            path: local(&sources.join("mod.dol")),
        });
        request.sd_card = Some(SdCardInput::Local {
            path: local(&sources.join("mod sd.raw")),
        });
        request.save = Some(SaveInput {
            kind: GameConfigSaveType::WiiNand,
            file: ConfigFileInput::Local {
                path: local(&sources.join("NAND")),
            },
        });
        request.gecko_codes = "$Code\r\n04000000 60000000".into();
        // Pasted hashes are trimmed and lowercased; blank lines are dropped.
        request.base_disc = vec!["RSBE01".into()];
        request.known_good_hashes = vec![format!(" {} ", "AB".repeat(16)), String::new()];
        let folder = save_user_config(&roots, &request).expect("create config");
        assert_eq!(folder, "my-mod-deluxe");
        let directory = roots.user.join(&folder);
        assert_eq!(
            installed_files(&directory),
            [GECKO_CODES_FILE, MANIFEST_FILE]
        );

        let document =
            read_document(&roots, GameConfigSource::User, &folder).expect("read document");
        assert_eq!(document.gecko_codes, "[Gecko]\n$Code\n04000000 60000000\n");
        assert_eq!(document.manifest.name.as_deref(), Some("My Mod: Deluxe!"));
        assert_eq!(document.manifest.known_good_hashes, vec!["ab".repeat(16)]);
        assert_eq!(
            document.manifest.launcher,
            Some(GameConfigLauncher::Path(local(&sources.join("mod.dol"))))
        );
        let catalog = GameConfigCatalog::load(&roots).expect("load catalog");
        let config = catalog
            .by_key("config:ID-mod:0")
            .expect("valid config")
            .expect("saved config");
        assert_eq!(
            config.wii_nand_path,
            Some(sources.join("NAND").canonicalize().unwrap())
        );

        // A second config may not claim the same key.
        let duplicate = save_user_config(&roots, &request).expect_err("duplicate key");
        assert!(duplicate.contains("already defines"), "{duplicate}");

        // Player files must be absolute paths that exist.
        let mut relative = save_request("Relative");
        relative.game_id = "REL001".into();
        relative.sd_card = Some(SdCardInput::Local {
            path: "mod sd.raw".into(),
        });
        assert!(save_user_config(&roots, &relative)
            .unwrap_err()
            .contains("must be absolute"));
        relative.sd_card = Some(SdCardInput::Local {
            path: local(&sources.join("gone.raw")),
        });
        assert!(save_user_config(&roots, &relative)
            .unwrap_err()
            .contains("Could not find"));

        // A file may stay unchosen; the config then lists it as missing.
        let mut edit = save_request("My Mod: Deluxe!");
        edit.folder = Some(folder.clone());
        edit.launcher = request.launcher.take();
        edit.sd_card = Some(SdCardInput::Unset);
        edit.key = Some("my-mod".into());
        save_user_config(&roots, &edit).expect("edit config");
        assert_eq!(installed_files(&directory), [MANIFEST_FILE]);
        let catalog = GameConfigCatalog::load(&roots).expect("reload catalog");
        assert!(catalog
            .by_key("my-mod")
            .unwrap_err()
            .contains("SD card image not chosen"));
        assert!(catalog
            .by_key("config:ID-mod:0")
            .expect("old key")
            .is_none());
        assert!(fs::read_dir(&roots.user)
            .expect("read user root")
            .filter_map(Result::ok)
            .all(|entry| !entry.file_name().to_string_lossy().starts_with('.')));

        // Files already inside a config folder, as in configs made by hand, are kept on edit.
        let legacy = write_config(
            &roots.user,
            "legacy",
            serde_json::json!({ "schema_version": 2, "type": "brawl_mod", "game_id": "LEG001", "revision": 0, "sd_card": "sd.raw" }),
        );
        fs::write(legacy.join("sd.raw"), b"legacy sd").expect("write legacy SD");
        let mut keep = save_request("Legacy");
        keep.folder = Some("legacy".into());
        keep.game_id = "LEG001".into();
        keep.sd_card = Some(SdCardInput::Existing {
            path: "sd.raw".into(),
        });
        save_user_config(&roots, &keep).expect("keep legacy file");
        assert_eq!(fs::read(legacy.join("sd.raw")).unwrap(), b"legacy sd");

        // A failed save leaves the existing config untouched.
        let mut invalid = save_request("Legacy");
        invalid.folder = Some("legacy".into());
        invalid.game_id = "LEG001".into();
        invalid.launcher = Some(LauncherInput::Local {
            path: local(&sources.join("mod.dol")),
        });
        assert!(save_user_config(&roots, &invalid).is_err());
        assert!(legacy.join("sd.raw").is_file());

        delete_user_config(&roots, &folder).expect("delete config");
        assert!(!directory.exists());
        assert!(delete_user_config(&roots, "../GameConfigs").is_err());
        fs::remove_dir_all(root).expect("remove fixture");
    }
}
