//! Saves of non-Brawl games that have a game config.
//!
//! Dolphin's own save folder is the one writable save: offline play and opening the game in Dolphin
//! directly share it. A save imported in the config editor is seeded into it once, replacing that
//! game's save after a backup. Online play never reads Dolphin's folder. It plays from a fixed copy
//! of the imported save under `GameData/<id>-r<rev>/Online`, or from a blank save, and Dolphin never
//! writes a save back online.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::bundled_dolphin;
use crate::game_config::{GameConfigSaveType, GameConfigType, ResolvedGameConfig};

const SOURCE_FILE: &str = "source.json";
const ONLINE_DIRECTORY: &str = "Online";
const BACKUP_DIRECTORY: &str = "Backup";
/// Dolphin inserts the region into this name, as it does for its own default memory card.
const BLANK_MEMORY_CARD: &str = "MemoryCardA.raw";

/// Dolphin's `DiscIO::Platform`, as the game list reports it.
const PLATFORM_GAMECUBE_DISC: u8 = 0;
const PLATFORM_TRIFORCE: u8 = 1;

/// The save a game config names, as recorded when it was last seeded.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct SaveSource {
    #[serde(rename = "type")]
    kind: Option<GameConfigSaveType>,
    path: String,
    /// The file's SHA-256, so replacing a file in place reseeds it. A NAND folder has none.
    sha256: Option<String>,
}

/// What `seed` asks the bundled Dolphin to do.
#[derive(Debug, PartialEq, Eq)]
pub struct ImportRequest<'a> {
    pub kind: GameConfigSaveType,
    pub source: &'a Path,
    pub game_id: &'a str,
    pub backup_directory: &'a Path,
}

/// The save paths an online match or a replay of one passes to Dolphin. At most one is set.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct OnlineSave {
    pub gamecube_memory_card_path: String,
    pub wii_nand_path: String,
}

/// `<root>/<hex of the game ID>-r<revision>`, the folder every per-game save copy lives in.
pub fn game_directory(root: &Path, game_id: &str, revision: u16) -> PathBuf {
    let encoded_id = game_id
        .as_bytes()
        .iter()
        .map(|byte| format!("{byte:02X}"))
        .collect::<String>();
    root.join(format!("{encoded_id}-r{revision}"))
}

fn config_save(config: &ResolvedGameConfig) -> Option<(GameConfigSaveType, &Path)> {
    if let Some(path) = &config.gamecube_memory_card_path {
        Some((GameConfigSaveType::GamecubeMemoryCard, path))
    } else if let Some(path) = &config.wii_nand_path {
        Some((GameConfigSaveType::WiiNand, path))
    } else {
        config
            .wii_save_data_bin_path
            .as_deref()
            .map(|path| (GameConfigSaveType::WiiDataBin, path))
    }
}

fn sha256_file(path: &Path) -> Result<String, String> {
    let mut file = fs::File::open(path)
        .map_err(|error| format!("Could not read the save {}: {error}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0_u8; 1 << 16];
    loop {
        let read = file
            .read(&mut buffer)
            .map_err(|error| format!("Could not read the save {}: {error}", path.display()))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

fn current_source(config: &ResolvedGameConfig) -> Result<SaveSource, String> {
    Ok(match config_save(config) {
        None => SaveSource {
            kind: None,
            path: String::new(),
            sha256: None,
        },
        Some((kind, path)) => SaveSource {
            kind: Some(kind),
            path: path.to_string_lossy().into_owned(),
            sha256: if kind == GameConfigSaveType::WiiNand {
                None
            } else {
                Some(sha256_file(path)?)
            },
        },
    })
}

fn recorded_source(directory: &Path) -> Option<SaveSource> {
    let encoded = fs::read(directory.join(SOURCE_FILE)).ok()?;
    serde_json::from_slice(&encoded).ok()
}

fn remove_directory(path: &Path) -> Result<(), String> {
    match fs::remove_dir_all(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!("Could not remove {}: {error}", path.display())),
    }
}

/// Rebuilds the fixed online copy of `source`.
fn build_online_copy(
    online: &Path,
    kind: Option<GameConfigSaveType>,
    source: &Path,
) -> Result<(), String> {
    remove_directory(online)?;
    fs::create_dir_all(online)
        .map_err(|error| format!("Could not create {}: {error}", online.display()))?;
    match kind {
        Some(GameConfigSaveType::GamecubeMemoryCard) => {
            // The copy keeps the card's name, which can carry the region Dolphin reads.
            let name = source
                .file_name()
                .ok_or_else(|| "The GameCube memory card has no file name".to_string())?;
            fs::copy(source, online.join(name)).map_err(|error| {
                format!("Could not copy the GameCube memory card for online play: {error}")
            })?;
        }
        Some(GameConfigSaveType::WiiNand) => {
            bundled_dolphin::copy_missing(source, &online.join("NAND"))
                .map_err(|error| format!("Could not copy the Wii NAND for online play: {error}"))?;
        }
        // Online matches import the data.bin into this NAND before every match.
        Some(GameConfigSaveType::WiiDataBin) => {
            fs::create_dir_all(online.join("NAND")).map_err(|error| error.to_string())?;
        }
        None => {}
    }
    Ok(())
}

/// Brings Dolphin's save folder and the online copy up to date with the config's save. Nothing
/// happens unless the config's save changed since it was last seeded: Dolphin's save is the
/// player's progress, so it is only replaced when the player imports a different save. Returns
/// whether it seeded.
pub fn seed(
    root: &Path,
    config: &ResolvedGameConfig,
    import: &dyn Fn(&ImportRequest) -> Result<(), String>,
) -> Result<bool, String> {
    if config.category != GameConfigType::Game {
        return Ok(false);
    }
    let directory = game_directory(root, &config.game_id, config.revision);
    let source = current_source(config)?;
    if recorded_source(&directory).as_ref() == Some(&source) {
        return Ok(false);
    }

    fs::create_dir_all(&directory)
        .map_err(|error| format!("Could not create {}: {error}", directory.display()))?;
    if let Some(kind) = source.kind {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |time| time.as_millis());
        let backup_directory = directory.join(BACKUP_DIRECTORY).join(stamp.to_string());
        import(&ImportRequest {
            kind,
            source: Path::new(&source.path),
            game_id: &config.game_id,
            backup_directory: &backup_directory,
        })?;
    }
    build_online_copy(
        &directory.join(ONLINE_DIRECTORY),
        source.kind,
        Path::new(&source.path),
    )?;
    // The isolated NAND online data.bin matches used before the online copy existed.
    remove_directory(&directory.join("NAND"))?;

    // Recorded last, so a seed that failed part way is retried next time.
    let encoded = serde_json::to_vec_pretty(&source).map_err(|error| error.to_string())?;
    fs::write(directory.join(SOURCE_FILE), encoded)
        .map_err(|error| format!("Could not record the seeded save: {error}"))?;
    Ok(true)
}

/// The save an online match or replay of a non-Brawl disc plays from. `config` is the disc's game
/// config, if it has one, already seeded. `platform` is the disc's Dolphin platform.
pub fn online_save(
    root: &Path,
    game_id: &str,
    revision: u16,
    config: Option<&ResolvedGameConfig>,
    platform: u8,
) -> Result<OnlineSave, String> {
    let directory = game_directory(root, game_id, revision);
    let online = directory.join(ONLINE_DIRECTORY);
    let kind = config.and_then(config_save).map(|(kind, path)| (kind, path.to_path_buf()));
    if let Some(config) = config.filter(|_| kind.is_some()) {
        // A copy of an older save must not stand in for the one the config names now.
        if recorded_source(&directory) != Some(current_source(config)?) {
            return Err(
                "This game's save has not been imported yet. Open its config and save it again."
                    .into(),
            );
        }
    }
    let path_string = |path: PathBuf| path.to_string_lossy().into_owned();
    let save = match kind {
        Some((GameConfigSaveType::GamecubeMemoryCard, source)) => {
            let name = source
                .file_name()
                .ok_or_else(|| "The GameCube memory card has no file name".to_string())?;
            let card = online.join(name);
            if !card.is_file() {
                return Err("The online copy of this game's memory card is missing".into());
            }
            OnlineSave {
                gamecube_memory_card_path: path_string(card),
                ..OnlineSave::default()
            }
        }
        Some((GameConfigSaveType::WiiNand | GameConfigSaveType::WiiDataBin, _)) => {
            let nand = online.join("NAND");
            if !nand.is_dir() {
                return Err("The online copy of this game's Wii save is missing".into());
            }
            OnlineSave {
                wii_nand_path: path_string(nand),
                ..OnlineSave::default()
            }
        }
        // No save: a blank one. Online never writes, so the empty copy stays empty.
        None if matches!(platform, PLATFORM_GAMECUBE_DISC | PLATFORM_TRIFORCE) => {
            fs::create_dir_all(&online)
                .map_err(|error| format!("Could not create {}: {error}", online.display()))?;
            OnlineSave {
                gamecube_memory_card_path: path_string(online.join(BLANK_MEMORY_CARD)),
                ..OnlineSave::default()
            }
        }
        None => {
            let nand = online.join("NAND");
            fs::create_dir_all(&nand)
                .map_err(|error| format!("Could not create {}: {error}", nand.display()))?;
            OnlineSave {
                wii_nand_path: path_string(nand),
                ..OnlineSave::default()
            }
        }
    };
    Ok(save)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    fn config(save: Option<(GameConfigSaveType, PathBuf)>) -> ResolvedGameConfig {
        let mut config = ResolvedGameConfig {
            category: GameConfigType::Game,
            key: None,
            name: None,
            game_id: "RNEPDA".into(),
            revision: 0,
            launcher_path: None,
            offline_launcher_path: None,
            base_disc: Vec::new(),
            frame_boundary: None,
            gecko_codes_path: None,
            sd_card: None,
            gamecube_memory_card_path: None,
            wii_nand_path: None,
            wii_save_data_bin_path: None,
            replay_folder: None,
            known_good_hashes: Vec::new(),
        };
        match save {
            Some((GameConfigSaveType::GamecubeMemoryCard, path)) => {
                config.gamecube_memory_card_path = Some(path)
            }
            Some((GameConfigSaveType::WiiNand, path)) => config.wii_nand_path = Some(path),
            Some((GameConfigSaveType::WiiDataBin, path)) => {
                config.wii_save_data_bin_path = Some(path)
            }
            None => {}
        }
        config
    }

    struct Recorder {
        calls: RefCell<Vec<(GameConfigSaveType, PathBuf, String)>>,
    }

    impl Recorder {
        fn new() -> Self {
            Self {
                calls: RefCell::new(Vec::new()),
            }
        }

        fn import(&self, request: &ImportRequest) -> Result<(), String> {
            assert!(request.backup_directory.to_string_lossy().contains(BACKUP_DIRECTORY));
            self.calls.borrow_mut().push((
                request.kind,
                request.source.to_path_buf(),
                request.game_id.to_string(),
            ));
            Ok(())
        }
    }

    fn temp_root(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "brawlback-game-saves-{name}-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        root
    }

    #[test]
    fn seeds_a_data_bin_once_and_again_when_it_changes() {
        let root = temp_root("data-bin");
        let save = root.join("save.bin");
        fs::write(&save, b"first").unwrap();
        let config = config(Some((GameConfigSaveType::WiiDataBin, save.clone())));
        let recorder = Recorder::new();
        let import = |request: &ImportRequest| recorder.import(request);

        assert!(seed(&root, &config, &import).unwrap());
        assert!(!seed(&root, &config, &import).unwrap());
        assert_eq!(recorder.calls.borrow().len(), 1);
        assert_eq!(
            recorder.calls.borrow()[0],
            (GameConfigSaveType::WiiDataBin, save.clone(), "RNEPDA".into())
        );

        // A file replaced in place is a different save.
        fs::write(&save, b"second").unwrap();
        assert!(seed(&root, &config, &import).unwrap());
        assert_eq!(recorder.calls.borrow().len(), 2);

        let online = online_save(&root, "RNEPDA", 0, Some(&config), 2).unwrap();
        assert!(online.wii_nand_path.ends_with("NAND"));
        assert!(Path::new(&online.wii_nand_path).is_dir());
        assert!(online.gamecube_memory_card_path.is_empty());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn copies_a_memory_card_for_online_play_under_its_own_name() {
        let root = temp_root("memcard");
        let card = root.join("Imported.USA.raw");
        fs::write(&card, b"card").unwrap();
        let mut config = config(Some((GameConfigSaveType::GamecubeMemoryCard, card.clone())));
        config.game_id = "GALE01".into();
        let recorder = Recorder::new();

        seed(&root, &config, &|request| recorder.import(request)).unwrap();
        let online = online_save(&root, "GALE01", 0, Some(&config), 0).unwrap();
        assert!(online.gamecube_memory_card_path.ends_with("Imported.USA.raw"));
        assert_eq!(fs::read(&online.gamecube_memory_card_path).unwrap(), b"card");
        assert!(online.wii_nand_path.is_empty());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn copies_a_nand_folder_for_online_play() {
        let root = temp_root("nand");
        let nand = root.join("MyNand");
        let save = nand.join("title/00010000/524e4550/data");
        fs::create_dir_all(&save).unwrap();
        fs::write(save.join("banner.bin"), b"banner").unwrap();
        let config = config(Some((GameConfigSaveType::WiiNand, nand.clone())));
        let recorder = Recorder::new();

        seed(&root, &config, &|request| recorder.import(request)).unwrap();
        assert_eq!(recorder.calls.borrow()[0].0, GameConfigSaveType::WiiNand);
        let online = online_save(&root, "RNEPDA", 0, Some(&config), 2).unwrap();
        assert_eq!(
            fs::read(Path::new(&online.wii_nand_path).join("title/00010000/524e4550/data/banner.bin"))
                .unwrap(),
            b"banner"
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_failed_import_is_retried_and_leaves_online_unprepared() {
        let root = temp_root("failed");
        let save = root.join("save.bin");
        fs::write(&save, b"save").unwrap();
        let config = config(Some((GameConfigSaveType::WiiDataBin, save)));

        let failing = |_: &ImportRequest| Err("Dolphin refused".to_string());
        assert_eq!(seed(&root, &config, &failing), Err("Dolphin refused".into()));
        assert!(online_save(&root, "RNEPDA", 0, Some(&config), 2).is_err());

        let recorder = Recorder::new();
        assert!(seed(&root, &config, &|request| recorder.import(request)).unwrap());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn no_save_never_touches_dolphins_folder_and_plays_online_blank() {
        let root = temp_root("none");
        let config = config(None);
        let recorder = Recorder::new();

        assert!(seed(&root, &config, &|request| recorder.import(request)).unwrap());
        assert!(recorder.calls.borrow().is_empty());

        let wii = online_save(&root, "RNEPDA", 0, Some(&config), 2).unwrap();
        assert!(Path::new(&wii.wii_nand_path).is_dir());
        assert_eq!(fs::read_dir(&wii.wii_nand_path).unwrap().count(), 0);

        // A disc with no config at all is blank online too.
        let gamecube = online_save(&root, "GALE01", 0, None, 0).unwrap();
        assert!(gamecube.gamecube_memory_card_path.ends_with(BLANK_MEMORY_CARD));
        assert!(!Path::new(&gamecube.gamecube_memory_card_path).exists());
        assert!(gamecube.wii_nand_path.is_empty());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn brawl_mods_are_left_alone() {
        let root = temp_root("brawl");
        let mut config = config(None);
        config.category = GameConfigType::BrawlMod;
        let recorder = Recorder::new();

        assert!(!seed(&root, &config, &|request| recorder.import(request)).unwrap());
        assert!(!game_directory(&root, "RNEPDA", 0).exists());
        fs::remove_dir_all(root).unwrap();
    }
}
