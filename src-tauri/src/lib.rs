use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
    process::Command,
    sync::{
        atomic::{AtomicU8, Ordering},
        Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};
use tauri::{Emitter, Manager, State};

#[derive(Clone)]
struct ActiveDolphinProcess {
    id: String,
    stop_request: Arc<AtomicU8>,
}

#[derive(Default)]
struct DolphinProcessState(Mutex<Option<ActiveDolphinProcess>>);

const STOP_NONE: u8 = 0;
const STOP_LEAVE: u8 = 1;
const STOP_RETRY: u8 = 2;

#[tauri::command]
fn open_external_url(url: String) -> Result<(), String> {
    let url = url.trim();
    if url.len() > 2048
        || (!url.starts_with("https://") && !url.starts_with("http://"))
        || url.chars().any(char::is_control)
    {
        return Err("Invalid download URL".into());
    }

    #[cfg(target_os = "windows")]
    let result = Command::new("rundll32.exe")
        .arg("url.dll,FileProtocolHandler")
        .arg(url)
        .spawn();
    #[cfg(target_os = "macos")]
    let result = Command::new("open").arg(url).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let result = Command::new("xdg-open").arg(url).spawn();

    result
        .map(|_| ())
        .map_err(|error| format!("Could not open the download link: {error}"))
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct DolphinExited {
    match_id: String,
    result: String,
    exit_code: Option<i32>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DolphinStatus {
    match_id: String,
    state: String,
    #[serde(default)]
    reason: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DolphinGame {
    name: String,
    path: String,
    game_id: String,
    revision: u16,
    disc_number: u8,
    platform: u8,
    #[serde(default)]
    banner_data_url: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ClientSettings {
    server_url: String,
    #[serde(default)]
    settings_defaults_version: u8,
    #[serde(default = "default_save_replays")]
    save_replays: bool,
    #[serde(default)]
    disable_project_plus_music: bool,
    #[serde(default = "default_enable_deep_logging")]
    enable_deep_logging: bool,
    #[serde(default = "default_enable_netplay_replays", alias = "enableDtmReplays")]
    enable_netplay_replays: bool,
    #[serde(default)]
    enable_random_inputs: bool,
    #[serde(default = "default_frame_boundary")]
    frame_boundary: u8,
    #[serde(default)]
    latency_mode: LatencyMode,
    #[serde(default)]
    latency_override_enabled: bool,
    #[serde(default = "default_latency_override_delay")]
    latency_override_delay: u32,
    #[serde(default = "default_latency_override_rollback")]
    latency_override_rollback: u32,
    #[serde(default)]
    brawl_iso_path: String,
    #[serde(default)]
    project_plus_sd_path: String,
    #[serde(default)]
    other_games_path: String,
    #[serde(default)]
    setup_complete: bool,
}

fn default_save_replays() -> bool {
    true
}

fn default_enable_deep_logging() -> bool {
    false
}

fn default_enable_netplay_replays() -> bool {
    true
}

fn default_latency_override_delay() -> u32 {
    1
}

fn default_latency_override_rollback() -> u32 {
    5
}

fn default_frame_boundary() -> u8 {
    1
}

const CLIENT_SETTINGS_DEFAULTS_VERSION: u8 = 2;

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum LatencyMode {
    #[default]
    Safe,
    Normal,
    Aggressive,
}

impl Default for ClientSettings {
    fn default() -> Self {
        Self {
            server_url: "ws://15.204.91.26".into(),
            settings_defaults_version: CLIENT_SETTINGS_DEFAULTS_VERSION,
            save_replays: default_save_replays(),
            disable_project_plus_music: false,
            enable_deep_logging: default_enable_deep_logging(),
            enable_netplay_replays: default_enable_netplay_replays(),
            enable_random_inputs: false,
            frame_boundary: default_frame_boundary(),
            latency_mode: LatencyMode::Safe,
            latency_override_enabled: false,
            latency_override_delay: default_latency_override_delay(),
            latency_override_rollback: default_latency_override_rollback(),
            brawl_iso_path: String::new(),
            project_plus_sd_path: String::new(),
            other_games_path: String::new(),
            setup_complete: false,
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
struct StoredUser {
    id: String,
    username: String,
    display_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    email: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    country_code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    avatar_url: Option<String>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct ClientState {
    settings: ClientSettings,
    token: String,
    user: Option<StoredUser>,
}

#[derive(Debug, Serialize, Deserialize)]
struct RosterPlayer {
    player_id: String,
    display_name: String,
    seat: u8,
}

#[derive(Debug, Serialize, Deserialize)]
struct MatchTicket {
    match_id: String,
    player_id: String,
    seat: u8,
    players: Vec<RosterPlayer>,
    rendezvous_addr: String,
    rendezvous_token: String,
    expires_at: String,
    #[serde(default)]
    test_solo: bool,
    game: String,
    #[serde(default)]
    input_delay_mode: LatencyMode,
    #[serde(default)]
    input_delay_override: Option<u32>,
    #[serde(default)]
    rollback_window_override: Option<u32>,
    #[serde(default = "default_enable_deep_logging")]
    enable_deep_logging: bool,
    #[serde(default = "default_enable_netplay_replays")]
    enable_netplay_replays: bool,
    #[serde(default)]
    enable_random_inputs: bool,
    #[serde(default = "default_frame_boundary")]
    frame_boundary: u8,
    #[serde(default)]
    disable_project_plus_music: bool,
    #[serde(default)]
    brawl_iso_path: String,
    #[serde(default)]
    project_plus_sd_path: String,
    #[serde(default)]
    game_path: String,
    #[serde(default)]
    game_id: String,
    #[serde(default)]
    game_revision: u16,
    #[serde(default)]
    status_path: String,
    #[serde(default)]
    replay_output_path: String,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ReplayEntry {
    path: String,
    folder: String,
    file_name: String,
    game: String,
    game_key: String,
    size: u64,
    modified_ms: u64,
    recorded_at: Option<String>,
    player_count: usize,
    characters: Vec<String>,
}

const REPLAY_HEADER_SIZE: usize = 32;
const NETPLAY_REPLAY_HEADER_SIZE: usize = 160;
const NETPLAY_REPLAY_VERSION: u32 = 2;
const NETPLAY_REPLAY_MAGIC: &[u8; 8] = b"BBNPR\0\r\n";
const CHARACTER_OFFSETS: [usize; 4] = [0xB0, 0x10C, 0x168, 0x1C4];

fn netplay_replay_metadata(path: &Path) -> Option<(String, usize)> {
    let mut file = fs::File::open(path).ok()?;
    let mut header = [0_u8; NETPLAY_REPLAY_HEADER_SIZE];
    file.read_exact(&mut header).ok()?;
    if &header[0..8] != NETPLAY_REPLAY_MAGIC
        || u32::from_le_bytes(header[8..12].try_into().ok()?) != NETPLAY_REPLAY_VERSION
    {
        return None;
    }
    let players = u32::from_le_bytes(header[12..16].try_into().ok()?) as usize;
    if !(1..=4).contains(&players) {
        return None;
    }
    let game_key_end = header[38..62]
        .iter()
        .position(|byte| *byte == 0)
        .unwrap_or(24);
    let game_key = std::str::from_utf8(&header[38..38 + game_key_end])
        .ok()?
        .to_owned();
    if game_key.is_empty() {
        return None;
    }
    Some((game_key, players))
}

fn replay_game_name(game_key: &str) -> String {
    match game_key {
        "project-plus" => "Project+".into(),
        "brawl" => "Brawl".into(),
        _ => game_key.into(),
    }
}

fn decompress_lz11(encoded: &[u8]) -> Option<Vec<u8>> {
    if encoded.len() < 4 || encoded[0] != 0x11 {
        return None;
    }

    let short_size =
        usize::from(encoded[1]) | (usize::from(encoded[2]) << 8) | (usize::from(encoded[3]) << 16);
    let (output_size, mut input_offset) = if short_size == 0 {
        if encoded.len() < 8 {
            return None;
        }
        (
            u32::from_le_bytes(encoded[4..8].try_into().ok()?) as usize,
            8,
        )
    } else {
        (short_size, 4)
    };
    // Replay metadata is small. Reject unreasonable sizes before allocating for malformed files.
    if output_size == 0 || output_size > 16 * 1024 * 1024 {
        return None;
    }

    let mut output = Vec::with_capacity(output_size);
    while output.len() < output_size {
        let flags = *encoded.get(input_offset)?;
        input_offset += 1;
        for bit in 0..8 {
            if output.len() == output_size {
                break;
            }
            if flags & (0x80 >> bit) == 0 {
                output.push(*encoded.get(input_offset)?);
                input_offset += 1;
                continue;
            }

            let first = *encoded.get(input_offset)?;
            input_offset += 1;
            let high = first >> 4;
            let (length, displacement) = match high {
                0 => {
                    let second = *encoded.get(input_offset)?;
                    let third = *encoded.get(input_offset + 1)?;
                    input_offset += 2;
                    (
                        ((usize::from(first & 0x0f) << 4) | usize::from(second >> 4)) + 0x11,
                        ((usize::from(second & 0x0f) << 8) | usize::from(third)) + 1,
                    )
                }
                1 => {
                    let second = *encoded.get(input_offset)?;
                    let third = *encoded.get(input_offset + 1)?;
                    let fourth = *encoded.get(input_offset + 2)?;
                    input_offset += 3;
                    (
                        ((usize::from(first & 0x0f) << 12)
                            | (usize::from(second) << 4)
                            | usize::from(third >> 4))
                            + 0x111,
                        ((usize::from(third & 0x0f) << 8) | usize::from(fourth)) + 1,
                    )
                }
                _ => {
                    let second = *encoded.get(input_offset)?;
                    input_offset += 1;
                    (
                        usize::from(high) + 1,
                        ((usize::from(first & 0x0f) << 8) | usize::from(second)) + 1,
                    )
                }
            };
            if displacement > output.len() || output.len().checked_add(length)? > output_size {
                return None;
            }
            for _ in 0..length {
                let value = output[output.len() - displacement];
                output.push(value);
            }
        }
    }
    Some(output)
}

fn character_name(id: u8) -> Option<&'static str> {
    Some(match id {
        0x00 => "Mario",
        0x01 => "Donkey Kong",
        0x02 => "Link",
        0x03 => "Samus",
        0x04 => "Zero Suit Samus",
        0x05 => "Yoshi",
        0x06 => "Kirby",
        0x07 => "Fox",
        0x08 => "Pikachu",
        0x09 => "Luigi",
        0x0A => "Captain Falcon",
        0x0B => "Ness",
        0x0C => "Bowser",
        0x0D => "Peach",
        0x0E => "Zelda",
        0x0F => "Sheik",
        0x10 => "Ice Climbers",
        0x11 => "Popo",
        0x12 => "Nana",
        0x13 => "Marth",
        0x14 => "Mr. Game & Watch",
        0x15 => "Falco",
        0x16 => "Ganondorf",
        0x17 => "Wario",
        0x18 => "Meta Knight",
        0x19 => "Pit",
        0x1A => "Olimar",
        0x1B => "Lucas",
        0x1C => "Diddy Kong",
        0x1D | 0x1E => "Charizard",
        0x1F | 0x20 => "Squirtle",
        0x21 | 0x22 => "Ivysaur",
        0x23 => "King Dedede",
        0x24 => "Lucario",
        0x25 => "Ike",
        0x26 => "R.O.B.",
        0x27 => "Jigglypuff",
        0x28 => "Toon Link",
        0x29 => "Wolf",
        0x2A => "Snake",
        0x2B => "Sonic",
        0x2C => "Giga Bowser",
        0x2D => "Wario-Man",
        0x2E => "Red Alloy",
        0x2F => "Blue Alloy",
        0x30 => "Yellow Alloy",
        0x31 => "Green Alloy",
        0x32 => "Roy",
        0x48 => "Pokémon Trainer",
        0x3E => return None,
        _ => return None,
    })
}

#[derive(Debug, Default, PartialEq)]
struct ReplayMetadata {
    characters: Vec<String>,
    player_count: usize,
}

fn replay_metadata(path: &Path) -> ReplayMetadata {
    let Ok(encoded) = fs::read(path) else {
        return ReplayMetadata::default();
    };
    let Some(data) = encoded.get(REPLAY_HEADER_SIZE..) else {
        return ReplayMetadata::default();
    };
    let payload = if data.first() == Some(&0x11) {
        let Some(payload) = decompress_lz11(data) else {
            return ReplayMetadata::default();
        };
        payload
    } else {
        data.to_vec()
    };

    metadata_from_replay_payload(&payload)
}

fn metadata_from_replay_payload(payload: &[u8]) -> ReplayMetadata {
    let signature_search_length = payload.len().min(0x100);
    let Some(replay_start) = payload[..signature_search_length]
        .windows(4)
        .position(|value| value == b"PR05")
    else {
        return ReplayMetadata::default();
    };

    let mut metadata = ReplayMetadata::default();
    for &offset in &CHARACTER_OFFSETS {
        let Some(offset) = replay_start.checked_add(offset) else {
            continue;
        };
        let (Some(&id), Some(&controller)) = (payload.get(offset), payload.get(offset + 1)) else {
            continue;
        };
        if controller != 0x00 {
            continue;
        }
        metadata.player_count += 1;
        metadata.characters.push(
            character_name(id)
                .map(str::to_owned)
                .unwrap_or_else(|| format!("Unknown (0x{id:02X})")),
        );
    }
    metadata
}

fn replay_recorded_at(file_name: &str) -> Option<String> {
    let marker = file_name.rfind("rp_")?;
    let timestamp = file_name.get(marker + 3..)?;
    let mut parts = timestamp.split(['_', '.']);
    let date = parts.next()?;
    let time = parts.next()?;
    let seconds = parts.next()?;
    if date.len() != 6
        || time.len() != 4
        || seconds.len() != 2
        || !date
            .bytes()
            .chain(time.bytes())
            .chain(seconds.bytes())
            .all(|byte| byte.is_ascii_digit())
    {
        return None;
    }
    Some(format!(
        "20{}-{}-{}T{}:{}:{}",
        &date[0..2],
        &date[2..4],
        &date[4..6],
        &time[0..2],
        &time[2..4],
        seconds
    ))
}

#[cfg(test)]
mod replay_tests {
    use super::*;

    #[test]
    fn decompresses_lz11_literals() {
        assert_eq!(
            decompress_lz11(&[0x11, 3, 0, 0, 0, b'A', b'B', b'C']),
            Some(b"ABC".to_vec())
        );
    }

    #[test]
    fn reads_character_slots_and_human_player_count() {
        let mut payload = vec![0_u8; 0x22 + 0x1C4 + 2];
        payload[0x22..0x26].copy_from_slice(b"PR05");
        payload[0x22 + 0xB0] = 0x14;
        payload[0x22 + 0x10C] = 0x29;
        payload[0x22 + 0x10C + 1] = 0x01;
        payload[0x22 + 0x168] = 0x3E;
        payload[0x22 + 0x168 + 1] = 0x03;
        payload[0x22 + 0x1C4] = 0x3E;
        payload[0x22 + 0x1C4 + 1] = 0x03;

        assert_eq!(
            metadata_from_replay_payload(&payload),
            ReplayMetadata {
                characters: vec!["Mr. Game & Watch".into()],
                player_count: 1,
            }
        );
    }

    #[test]
    fn maps_project_plus_roy_character_id() {
        assert_eq!(character_name(0x32), Some("Roy"));
    }

    #[test]
    fn reads_recording_time_from_exported_replay_name() {
        assert_eq!(
            replay_recorded_at("Nyx 2026-10-11 20_45_44 rp_261011_2045_34.bin"),
            Some("2026-10-11T20:45:34".into())
        );
        assert_eq!(replay_recorded_at("replay.bin"), None);
    }

    #[test]
    fn reads_netplay_replay_header() {
        let path = std::env::temp_dir().join(format!(
            "brawlback-netplay-replay-header-{}.npr",
            std::process::id()
        ));
        let mut header = [0_u8; NETPLAY_REPLAY_HEADER_SIZE];
        header[0..8].copy_from_slice(NETPLAY_REPLAY_MAGIC);
        header[8..12].copy_from_slice(&NETPLAY_REPLAY_VERSION.to_le_bytes());
        header[12..16].copy_from_slice(&4_u32.to_le_bytes());
        header[38..50].copy_from_slice(b"project-plus");
        fs::write(&path, header).expect("write test replay header");
        assert_eq!(
            netplay_replay_metadata(&path),
            Some(("project-plus".into(), 4))
        );
        fs::remove_file(path).expect("remove test replay header");
    }
}

#[derive(Serialize)]
struct ReplayLaunchTicket {
    mode: &'static str,
    match_id: String,
    game: String,
    brawl_iso_path: String,
    project_plus_sd_path: String,
    game_path: String,
    replay_path: String,
    status_path: String,
}

fn validate_brawl_iso(path: &Path) -> Result<(), String> {
    if !path.is_file() {
        return Err("The selected Brawl ISO does not exist".into());
    }
    if path
        .extension()
        .and_then(|value| value.to_str())
        .map(|value| value.eq_ignore_ascii_case("iso"))
        != Some(true)
    {
        return Err("Select an uncompressed Super Smash Bros. Brawl .iso file".into());
    }

    let mut file = fs::File::open(path).map_err(|error| error.to_string())?;
    let mut disc_id = [0_u8; 6];
    file.read_exact(&mut disc_id)
        .map_err(|_| "The selected file is not a valid Wii disc image".to_string())?;
    const BRAWL_DISC_IDS: [&[u8; 6]; 4] = [b"RSBE01", b"RSBP01", b"RSBJ01", b"RSBK01"];
    if !BRAWL_DISC_IDS.contains(&&disc_id) {
        return Err("The selected ISO is not Super Smash Bros. Brawl".into());
    }
    Ok(())
}

#[derive(Deserialize)]
struct ProjectPlusSdManifest {
    name: String,
    size_bytes: u64,
    sha256: String,
}

fn project_plus_sd_manifest() -> Result<ProjectPlusSdManifest, String> {
    serde_json::from_str(include_str!("../resources/project-plus-sd.json"))
        .map_err(|error| format!("The bundled Project+ SD manifest is invalid: {error}"))
}

fn validate_project_plus_sd_path(path: &Path) -> Result<(), String> {
    if !path.is_file() {
        return Err("The selected Project+ SD card image does not exist".into());
    }
    let valid_extension = path
        .extension()
        .and_then(|value| value.to_str())
        .is_some_and(|value| {
            value.eq_ignore_ascii_case("raw") || value.eq_ignore_ascii_case("img")
        });
    if !valid_extension {
        return Err("Select a Project+ .raw or .img SD card image".into());
    }
    Ok(())
}

fn validate_project_plus_sd(path: &Path) -> Result<(), String> {
    validate_project_plus_sd_path(path)?;
    let manifest = project_plus_sd_manifest()?;
    let metadata = fs::metadata(path).map_err(|error| error.to_string())?;
    if metadata.len() != manifest.size_bytes {
        return Err(format!(
            "This SD card does not match {} (unexpected file size)",
            manifest.name
        ));
    }

    let mut file = fs::File::open(path).map_err(|error| error.to_string())?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0_u8; 1024 * 1024];
    loop {
        let read = file.read(&mut buffer).map_err(|error| error.to_string())?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    let actual_hash = hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    if !actual_hash.eq_ignore_ascii_case(&manifest.sha256) {
        return Err(format!("This SD card does not match {}", manifest.name));
    }
    Ok(())
}

#[tauri::command]
fn validate_setup_file(kind: String, path: String) -> Result<String, String> {
    let selected = PathBuf::from(path.trim());
    match kind.as_str() {
        "brawl" => validate_brawl_iso(&selected)?,
        "project-plus" => validate_project_plus_sd(&selected)?,
        _ => return Err("Unknown setup file type".into()),
    }
    Ok(selected.to_string_lossy().into_owned())
}

#[tauri::command]
fn validate_save_path(kind: String, path: String) -> Result<String, String> {
    let selected = PathBuf::from(path.trim());
    match kind.as_str() {
        "gamecube" if !selected.is_file() => {
            return Err("The selected GameCube memory card does not exist".into())
        }
        "wii" if !selected.is_dir() => {
            return Err("The selected Wii NAND folder does not exist".into())
        }
        "gamecube" | "wii" => {}
        _ => return Err("Unknown save data type".into()),
    }
    Ok(selected.to_string_lossy().into_owned())
}

fn client_state_path() -> Result<PathBuf, String> {
    let executable = std::env::current_exe().map_err(|error| error.to_string())?;
    let directory = executable
        .parent()
        .ok_or_else(|| "Could not determine the client executable directory".to_string())?;
    Ok(directory.join("brawlback-client.json"))
}

fn bundled_dolphin_path() -> Result<PathBuf, String> {
    let client = std::env::current_exe().map_err(|error| error.to_string())?;
    let directory = client
        .parent()
        .ok_or_else(|| "Could not determine the client executable directory".to_string())?;
    let dolphin = directory.join("Dolphin").join("Dolphin.exe");
    if !dolphin.is_file() {
        return Err(format!(
            "Bundled Dolphin.exe is missing from {}",
            directory.join("Dolphin").display()
        ));
    }
    Ok(dolphin)
}

fn client_directory() -> Result<PathBuf, String> {
    std::env::current_exe()
        .map_err(|error| error.to_string())?
        .parent()
        .map(Path::to_path_buf)
        .ok_or_else(|| "Could not determine the client executable directory".to_string())
}

fn replay_root() -> Result<PathBuf, String> {
    Ok(client_directory()?.join("Replays"))
}

#[tauri::command]
fn list_replays() -> Result<Vec<ReplayEntry>, String> {
    let root = replay_root()?;
    fs::create_dir_all(&root).map_err(|error| error.to_string())?;
    let mut entries = Vec::new();
    let mut pending = vec![root.clone()];
    while let Some(directory) = pending.pop() {
        for item in fs::read_dir(&directory).map_err(|error| error.to_string())? {
            let item = item.map_err(|error| error.to_string())?;
            let path = item.path();
            let file_type = item.file_type().map_err(|error| error.to_string())?;
            if file_type.is_dir() {
                pending.push(path);
                continue;
            }
            let extension = path.extension().and_then(|value| value.to_str());
            let is_bin = extension.is_some_and(|value| value.eq_ignore_ascii_case("bin"));
            let is_npr = extension.is_some_and(|value| value.eq_ignore_ascii_case("npr"));
            if !file_type.is_file() || (!is_bin && !is_npr) {
                continue;
            }
            let relative = path
                .strip_prefix(&root)
                .map_err(|error| error.to_string())?;
            let components: Vec<_> = relative.components().collect();
            let folder_game = components
                .first()
                .map(|value| value.as_os_str().to_string_lossy().into_owned())
                .unwrap_or_else(|| "Unknown".into());
            let folder = relative
                .parent()
                .map(|value| value.to_string_lossy().into_owned())
                .unwrap_or_default();
            let metadata = item.metadata().map_err(|error| error.to_string())?;
            let modified_ms = metadata
                .modified()
                .ok()
                .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|value| value.as_millis() as u64)
                .unwrap_or(0);
            let file_name = item.file_name().to_string_lossy().into_owned();
            let (game_key, game, replay_metadata) = if is_npr {
                let Some((game_key, player_count)) = netplay_replay_metadata(&path) else {
                    continue;
                };
                (
                    game_key.clone(),
                    replay_game_name(&game_key),
                    ReplayMetadata {
                        characters: Vec::new(),
                        player_count,
                    },
                )
            } else {
                let game_key = match folder_game.as_str() {
                    "Project+" => "project-plus".into(),
                    "Brawl" => "brawl".into(),
                    _ => folder_game.to_ascii_lowercase(),
                };
                (game_key, folder_game, replay_metadata(&path))
            };
            entries.push(ReplayEntry {
                characters: replay_metadata.characters,
                path: path.to_string_lossy().into_owned(),
                folder,
                recorded_at: replay_recorded_at(&file_name),
                file_name,
                game,
                game_key,
                size: metadata.len(),
                modified_ms,
                player_count: replay_metadata.player_count,
            });
        }
    }
    entries.sort_by(|left, right| {
        right
            .recorded_at
            .cmp(&left.recorded_at)
            .then_with(|| right.modified_ms.cmp(&left.modified_ms))
            .then_with(|| right.file_name.cmp(&left.file_name))
    });
    Ok(entries)
}

#[tauri::command]
fn load_client_state() -> Result<ClientState, String> {
    let path = client_state_path()?;
    if !path.exists() {
        return Ok(ClientState::default());
    }
    let encoded = fs::read(path).map_err(|error| error.to_string())?;
    let mut state: ClientState = serde_json::from_slice(&encoded)
        .map_err(|error| format!("Could not read client settings: {error}"))?;
    if state.settings.settings_defaults_version < CLIENT_SETTINGS_DEFAULTS_VERSION {
        state.settings.enable_deep_logging = false;
        state.settings.enable_netplay_replays = true;
        state.settings.frame_boundary = default_frame_boundary();
        state.settings.settings_defaults_version = CLIENT_SETTINGS_DEFAULTS_VERSION;
    }
    if !state.settings.brawl_iso_path.is_empty()
        && validate_brawl_iso(Path::new(&state.settings.brawl_iso_path)).is_err()
    {
        state.settings.brawl_iso_path.clear();
    }
    if !state.settings.project_plus_sd_path.is_empty()
        && validate_project_plus_sd_path(Path::new(&state.settings.project_plus_sd_path)).is_err()
    {
        state.settings.project_plus_sd_path.clear();
    }
    if !state.settings.other_games_path.is_empty()
        && !Path::new(&state.settings.other_games_path).is_dir()
    {
        state.settings.other_games_path.clear();
    }
    Ok(state)
}

#[tauri::command]
fn save_client_state(state: ClientState) -> Result<(), String> {
    let path = client_state_path()?;
    let temporary_path = path.with_extension("json.tmp");
    let encoded = serde_json::to_vec_pretty(&state).map_err(|error| error.to_string())?;
    fs::write(&temporary_path, encoded)
        .map_err(|error| format!("Could not write client settings: {error}"))?;
    if path.exists() {
        fs::remove_file(&path)
            .map_err(|error| format!("Could not replace client settings: {error}"))?;
    }
    fs::rename(&temporary_path, &path)
        .map_err(|error| format!("Could not save client settings: {error}"))
}

#[tauri::command]
fn configure_dolphin() -> Result<(), String> {
    let executable = bundled_dolphin_path()?;
    Command::new(executable)
        .spawn()
        .map_err(|error| format!("Could not open Dolphin: {error}"))?;
    Ok(())
}

#[tauri::command]
async fn refresh_dolphin_game_list(
    app: tauri::AppHandle,
    other_games_path: String,
    brawl_iso_path: String,
) -> Result<Vec<DolphinGame>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let executable = bundled_dolphin_path()?;
        if !other_games_path.is_empty() && !Path::new(&other_games_path).is_dir() {
            return Err("The selected other-games folder does not exist".into());
        }
        if !brawl_iso_path.is_empty() && !Path::new(&brawl_iso_path).is_file() {
            return Err("The selected Brawl ISO does not exist".into());
        }
        let output_dir = app
            .path()
            .app_cache_dir()
            .map_err(|error| error.to_string())?;
        fs::create_dir_all(&output_dir).map_err(|error| error.to_string())?;
        let output_path = output_dir.join(format!("game-list-{}.json", std::process::id()));
        let _ = fs::remove_file(&output_path);

        let mut command = Command::new(executable);
        command.arg("--brawlback-game-list").arg(&output_path);
        if !other_games_path.is_empty() {
            command.arg("--brawlback-game-path").arg(&other_games_path);
        }
        if !brawl_iso_path.is_empty() {
            command.arg("--brawlback-game-file").arg(&brawl_iso_path);
        }
        let mut child = command
            .spawn()
            .map_err(|error| format!("Could not refresh Dolphin's game list: {error}"))?;
        let deadline = Instant::now() + Duration::from_secs(60);
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(50)),
                Ok(None) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = fs::remove_file(&output_path);
                    return Err("Dolphin's game-list refresh timed out".into());
                }
                Err(error) => {
                    let _ = child.kill();
                    let _ = fs::remove_file(&output_path);
                    return Err(format!(
                        "Could not monitor Dolphin's game-list refresh: {error}"
                    ));
                }
            }
        };
        if !status.success() {
            let _ = fs::remove_file(&output_path);
            return Err(format!(
                "Dolphin's game-list refresh failed with exit code {}",
                status
                    .code()
                    .map_or_else(|| "unknown".into(), |code| code.to_string())
            ));
        }

        let encoded = fs::read(&output_path)
            .map_err(|error| format!("Could not read Dolphin's game list: {error}"))?;
        let _ = fs::remove_file(&output_path);
        serde_json::from_slice(&encoded)
            .map_err(|error| format!("Dolphin returned an invalid game list: {error}"))
    })
    .await
    .map_err(|error| format!("Dolphin game-list task failed: {error}"))?
}

#[tauri::command]
fn launch_dolphin(
    app: tauri::AppHandle,
    process_state: State<'_, DolphinProcessState>,
    save_replays: bool,
    disable_project_plus_music: bool,
    enable_deep_logging: bool,
    enable_netplay_replays: bool,
    enable_random_inputs: bool,
    brawl_iso_path: String,
    project_plus_sd_path: String,
    gamecube_memory_card_path: String,
    wii_nand_path: String,
    custom_game_path: String,
    custom_game_id: String,
    custom_game_revision: u16,
    mut ticket: MatchTicket,
) -> Result<(), String> {
    let executable = bundled_dolphin_path()?;

    let custom_game = ticket.game.starts_with("dolphin:");
    ticket.enable_deep_logging = enable_deep_logging;
    ticket.enable_netplay_replays = enable_netplay_replays;
    ticket.enable_random_inputs = enable_random_inputs;
    ticket.disable_project_plus_music = disable_project_plus_music;
    if custom_game {
        if custom_game_path.is_empty() || !Path::new(&custom_game_path).is_file() {
            return Err("The selected custom game is missing from Dolphin's game list".into());
        }
        ticket.game_path = custom_game_path;
        ticket.game_id = custom_game_id;
        ticket.game_revision = custom_game_revision;
    } else {
        validate_brawl_iso(Path::new(&brawl_iso_path))?;
    }
    if ticket.game == "project-plus" {
        validate_project_plus_sd_path(Path::new(&project_plus_sd_path))?;
    }
    ticket.brawl_iso_path = if custom_game {
        String::new()
    } else {
        brawl_iso_path
    };
    ticket.project_plus_sd_path = if ticket.game == "project-plus" {
        project_plus_sd_path
    } else {
        String::new()
    };
    if !gamecube_memory_card_path.is_empty() {
        validate_save_path("gamecube".into(), gamecube_memory_card_path.clone())?;
    }
    if !wii_nand_path.is_empty() {
        validate_save_path("wii".into(), wii_nand_path.clone())?;
    }

    let ticket_dir = app
        .path()
        .app_cache_dir()
        .map_err(|error| error.to_string())?
        .join("tickets");
    fs::create_dir_all(&ticket_dir).map_err(|error| error.to_string())?;
    // Portable client instances share the OS cache directory. Each Dolphin needs its own one-shot
    // ticket, so key the filename by both match and player rather than letting peers race on one
    // match-wide file.
    let ticket_path = ticket_dir.join(format!("{}-{}.json", ticket.match_id, ticket.player_id));
    let status_path = ticket_dir.join(format!(
        "{}-{}.status.json",
        ticket.match_id, ticket.player_id
    ));
    ticket.status_path = status_path.to_string_lossy().into_owned();
    ticket.replay_output_path = replay_root()?.to_string_lossy().into_owned();
    let _ = fs::remove_file(&status_path);
    let encoded = serde_json::to_vec(&ticket).map_err(|error| error.to_string())?;
    fs::write(&ticket_path, encoded).map_err(|error| error.to_string())?;

    let match_id = ticket.match_id.clone();
    let mut active_match = process_state
        .0
        .lock()
        .map_err(|_| "Dolphin process state is unavailable".to_string())?;
    if let Some(active) = active_match.as_ref() {
        return Err(format!(
            "Dolphin is already running for match {}",
            active.id
        ));
    }

    let dolphin_log = executable
        .parent()
        .ok_or_else(|| "Could not determine the bundled Dolphin directory".to_string())?
        .join("User")
        .join("Logs")
        .join("dolphin.log");
    if let Err(error) = fs::remove_file(&dolphin_log) {
        if error.kind() != std::io::ErrorKind::NotFound {
            return Err(format!(
                "Could not clear Dolphin's previous log at {}: {error}",
                dolphin_log.display()
            ));
        }
    }

    let mut command = Command::new(executable);
    command.arg("--batch").arg("--config").arg(format!(
        "Main.Core.SaveNetplayReplays={}",
        if save_replays { "True" } else { "False" }
    ));
    if !gamecube_memory_card_path.is_empty() {
        command.arg("--config").arg(format!(
            "Main.Core.MemcardAPath={gamecube_memory_card_path}"
        ));
    }
    if !wii_nand_path.is_empty() {
        command
            .arg("--config")
            .arg(format!("Main.General.NANDRootPath={wii_nand_path}"));
    }
    let mut child = command
        .arg("--brawlback-ticket")
        .arg(ticket_path)
        .spawn()
        .map_err(|error| format!("Could not launch Dolphin: {error}"))?;
    let stop_request = Arc::new(AtomicU8::new(STOP_NONE));
    *active_match = Some(ActiveDolphinProcess {
        id: match_id.clone(),
        stop_request: Arc::clone(&stop_request),
    });
    drop(active_match);

    thread::spawn(move || {
        let mut last_status = String::new();
        let (mut result, exit_code) = loop {
            let requested_stop = stop_request.load(Ordering::Acquire);
            if requested_stop != STOP_NONE {
                let _ = child.kill();
                let exit = child.wait().ok();
                let result = if requested_stop == STOP_RETRY {
                    "restart"
                } else {
                    "cancelled"
                };
                break (result.to_string(), exit.and_then(|status| status.code()));
            }

            if let Ok(encoded) = fs::read(&status_path) {
                if let Ok(status) = serde_json::from_slice::<DolphinStatus>(&encoded) {
                    if status.match_id == match_id && status.state != last_status {
                        last_status = status.state.clone();
                        let _ = app.emit("dolphin-status", status);
                    }
                }
            }

            match child.try_wait() {
                Ok(Some(status)) if status.success() => {
                    break ("normal".to_string(), status.code());
                }
                Ok(Some(status)) => break ("error".to_string(), status.code()),
                Ok(None) => thread::sleep(Duration::from_millis(100)),
                Err(_) => break ("unknown".to_string(), None),
            }
        };

        // The process can write its final failure and exit between the poll's read and try_wait.
        // Read once more after exit so a managed launch failure is never mistaken for a crash.
        if let Ok(encoded) = fs::read(&status_path) {
            if let Ok(status) = serde_json::from_slice::<DolphinStatus>(&encoded) {
                if status.match_id == match_id && status.state != last_status {
                    last_status = status.state.clone();
                    let _ = app.emit("dolphin-status", status);
                }
            }
        }

        if last_status == "failed" && result != "restart" && result != "cancelled" {
            result = "failed".into();
        }

        if last_status != "started" && last_status != "failed" {
            let _ = app.emit(
                "dolphin-status",
                DolphinStatus {
                    match_id: match_id.clone(),
                    state: "failed".into(),
                    reason: "Dolphin closed before the game started".into(),
                },
            );
        }
        let _ = fs::remove_file(status_path);

        if let Ok(mut active) = app.state::<DolphinProcessState>().0.lock() {
            if active
                .as_ref()
                .is_some_and(|process| process.id == match_id)
            {
                active.take();
            }
        }
        let _ = app.emit(
            "dolphin-exited",
            DolphinExited {
                match_id,
                result,
                exit_code,
            },
        );
    });
    Ok(())
}

#[tauri::command]
fn stop_dolphin(
    process_state: State<'_, DolphinProcessState>,
    match_id: String,
    retry: bool,
) -> Result<(), String> {
    let stop_request = {
        let active = process_state
            .0
            .lock()
            .map_err(|_| "Dolphin process state is unavailable".to_string())?;
        match active.as_ref() {
            Some(process) if process.id == match_id => Arc::clone(&process.stop_request),
            Some(_) => return Err("A different Dolphin session is running".into()),
            None => return Ok(()),
        }
    };

    stop_request.store(
        if retry { STOP_RETRY } else { STOP_LEAVE },
        Ordering::Release,
    );
    for _ in 0..120 {
        let stopped = process_state
            .0
            .lock()
            .map_err(|_| "Dolphin process state is unavailable".to_string())?
            .as_ref()
            .is_none_or(|process| process.id != match_id);
        if stopped {
            return Ok(());
        }
        thread::sleep(Duration::from_millis(25));
    }
    Err("Dolphin did not close in time".into())
}

#[tauri::command]
fn launch_replay(
    app: tauri::AppHandle,
    process_state: State<'_, DolphinProcessState>,
    replay_path: String,
    game: String,
    brawl_iso_path: String,
    project_plus_sd_path: String,
    custom_game_path: String,
) -> Result<(), String> {
    let executable = bundled_dolphin_path()?;
    let custom_game = game.starts_with("dolphin:");
    if !custom_game {
        validate_brawl_iso(Path::new(&brawl_iso_path))?;
    }
    if game == "project-plus" {
        validate_project_plus_sd_path(Path::new(&project_plus_sd_path))?;
    } else if game != "brawl" && !custom_game {
        return Err("This replay is not inside a supported game folder".into());
    }
    if custom_game && !Path::new(&custom_game_path).is_file() {
        return Err("The selected custom game is missing from Dolphin's game list".into());
    }

    let root = replay_root()?
        .canonicalize()
        .map_err(|error| error.to_string())?;
    let replay = PathBuf::from(replay_path)
        .canonicalize()
        .map_err(|error| format!("Replay file is missing: {error}"))?;
    let extension = replay.extension().and_then(|value| value.to_str());
    let is_bin = extension.is_some_and(|value| value.eq_ignore_ascii_case("bin"));
    let is_npr = extension.is_some_and(|value| value.eq_ignore_ascii_case("npr"));
    if !replay.starts_with(&root) || (!is_bin && !is_npr) {
        return Err(
            "The replay must be a .bin or .npr file inside this client's Replays folder".into(),
        );
    }
    let launch_id = format!("replay-{}", std::process::id());
    let ticket_dir = app
        .path()
        .app_cache_dir()
        .map_err(|error| error.to_string())?
        .join("tickets");
    fs::create_dir_all(&ticket_dir).map_err(|error| error.to_string())?;
    let ticket_path = ticket_dir.join(format!("{launch_id}.json"));
    let status_path = ticket_dir.join(format!("{launch_id}.status.json"));
    let _ = fs::remove_file(&status_path);
    let ticket = ReplayLaunchTicket {
        mode: if is_npr { "netplay_replay" } else { "replay" },
        match_id: launch_id.clone(),
        game: if is_bin {
            replay_game_name(&game)
        } else {
            game
        },
        brawl_iso_path,
        project_plus_sd_path,
        game_path: custom_game_path,
        replay_path: replay.to_string_lossy().into_owned(),
        status_path: status_path.to_string_lossy().into_owned(),
    };
    fs::write(
        &ticket_path,
        serde_json::to_vec(&ticket).map_err(|error| error.to_string())?,
    )
    .map_err(|error| error.to_string())?;

    let mut active = process_state
        .0
        .lock()
        .map_err(|_| "Dolphin process state is unavailable".to_string())?;
    if active.is_some() {
        return Err("Dolphin is already running".into());
    }
    let mut child = Command::new(executable)
        .arg("--batch")
        .arg("--config")
        .arg("Main.Core.SaveNetplayReplays=False")
        .arg("--brawlback-ticket")
        .arg(&ticket_path)
        .spawn()
        .map_err(|error| format!("Could not launch Dolphin: {error}"))?;
    *active = Some(ActiveDolphinProcess {
        id: launch_id.clone(),
        stop_request: Arc::new(AtomicU8::new(STOP_NONE)),
    });
    drop(active);

    thread::spawn(move || {
        let exit = child.wait().ok();
        let _ = fs::remove_file(ticket_path);
        let _ = fs::remove_file(status_path);
        if let Ok(mut active) = app.state::<DolphinProcessState>().0.lock() {
            if active
                .as_ref()
                .is_some_and(|process| process.id == launch_id)
            {
                active.take();
            }
        }
        let _ = app.emit(
            "dolphin-exited",
            DolphinExited {
                match_id: launch_id,
                result: if exit.as_ref().is_some_and(|status| status.success()) {
                    "normal".into()
                } else {
                    "error".into()
                },
                exit_code: exit.and_then(|status| status.code()),
            },
        );
    });
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(DolphinProcessState::default())
        .invoke_handler(tauri::generate_handler![
            load_client_state,
            save_client_state,
            validate_setup_file,
            validate_save_path,
            configure_dolphin,
            refresh_dolphin_game_list,
            launch_dolphin,
            stop_dolphin,
            list_replays,
            launch_replay,
            open_external_url
        ])
        .run(tauri::generate_context!())
        .expect("error while running Brawlback client");
}
