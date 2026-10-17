use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    fs::{self, OpenOptions},
    io::{Read, Write},
    net::{SocketAddr, ToSocketAddrs, UdpSocket},
    path::{Path, PathBuf},
    process::Command,
    sync::{
        atomic::{AtomicU8, Ordering},
        Arc, Mutex,
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tauri::{Emitter, Manager, State};

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct PeerPingResult {
    challenge_id: String,
    state: String,
    ping_ms: Option<u32>,
    jitter_ms: Option<u32>,
    loss_percent: Option<u32>,
}

#[derive(Deserialize)]
struct PingManifestPlayer {
    player_id: String,
    endpoint: String,
}

#[derive(Deserialize)]
struct PingManifest {
    #[serde(rename = "type")]
    message_type: String,
    match_id: String,
    players: Vec<PingManifestPlayer>,
}

#[derive(Deserialize)]
struct PeerPingPacket {
    #[serde(rename = "type")]
    message_type: String,
    probe_id: String,
    secret: String,
    nonce: u64,
}

fn unavailable_peer_ping(challenge_id: String) -> PeerPingResult {
    PeerPingResult {
        challenge_id,
        state: "unavailable".into(),
        ping_ms: None,
        jitter_ms: None,
        loss_percent: None,
    }
}

fn run_peer_ping(
    challenge_id: String,
    probe_id: String,
    player_id: String,
    token: String,
    secret: String,
    rendezvous_addr: String,
) -> PeerPingResult {
    let unavailable = || unavailable_peer_ping(challenge_id.clone());
    let Some(rendezvous) = rendezvous_addr
        .to_socket_addrs()
        .ok()
        .and_then(|mut addresses| addresses.next())
    else {
        return unavailable();
    };

    let wildcard = if rendezvous.is_ipv6() {
        "[::]:0"
    } else {
        "0.0.0.0:0"
    };
    let Ok(route_socket) = UdpSocket::bind(wildcard) else {
        return unavailable();
    };
    if route_socket.connect(rendezvous).is_err() {
        return unavailable();
    }
    let Ok(local_ip) = route_socket.local_addr().map(|address| address.ip()) else {
        return unavailable();
    };
    let Ok(socket) = UdpSocket::bind(SocketAddr::new(local_ip, 0)) else {
        return unavailable();
    };
    let _ = socket.set_read_timeout(Some(Duration::from_millis(40)));
    let Ok(local_endpoint) = socket.local_addr() else {
        return unavailable();
    };

    let registration = serde_json::json!({
        "type": "register",
        "match_id": probe_id,
        "player_id": player_id,
        "token": token,
        "local_endpoint": local_endpoint.to_string(),
    })
    .to_string();
    let registration_deadline = Instant::now() + Duration::from_secs(4);
    let mut next_registration = Instant::now();
    let mut buffer = [0u8; 2048];
    let peer_endpoint = loop {
        let now = Instant::now();
        if now >= registration_deadline {
            return unavailable();
        }
        if now >= next_registration {
            let _ = socket.send_to(registration.as_bytes(), rendezvous);
            next_registration = now + Duration::from_millis(200);
        }
        let Ok((size, _)) = socket.recv_from(&mut buffer) else {
            continue;
        };
        let Ok(manifest) = serde_json::from_slice::<PingManifest>(&buffer[..size]) else {
            continue;
        };
        if manifest.message_type != "manifest" || manifest.match_id != probe_id {
            continue;
        }
        let Some(endpoint) = manifest
            .players
            .into_iter()
            .find(|candidate| candidate.player_id != player_id)
            .and_then(|candidate| candidate.endpoint.parse::<SocketAddr>().ok())
        else {
            continue;
        };
        break endpoint;
    };

    let measurement_deadline = Instant::now() + Duration::from_millis(2200);
    let mut next_probe = Instant::now();
    let mut nonce = 0u64;
    let mut sent = HashMap::new();
    let mut samples = Vec::new();
    while Instant::now() < measurement_deadline {
        let now = Instant::now();
        if nonce < 10 && now >= next_probe {
            nonce += 1;
            let payload = serde_json::json!({
                "type": "ping",
                "probe_id": probe_id,
                "secret": secret,
                "nonce": nonce,
            })
            .to_string();
            if socket.send_to(payload.as_bytes(), peer_endpoint).is_ok() {
                sent.insert(nonce, Instant::now());
            }
            next_probe = now + Duration::from_millis(120);
        }

        let Ok((size, source)) = socket.recv_from(&mut buffer) else {
            continue;
        };
        let Ok(packet) = serde_json::from_slice::<PeerPingPacket>(&buffer[..size]) else {
            continue;
        };
        if packet.probe_id != probe_id || packet.secret != secret {
            continue;
        }
        if packet.message_type == "ping" {
            let response = serde_json::json!({
                "type": "pong",
                "probe_id": probe_id,
                "secret": secret,
                "nonce": packet.nonce,
            })
            .to_string();
            let _ = socket.send_to(response.as_bytes(), source);
        } else if packet.message_type == "pong" {
            if let Some(started) = sent.remove(&packet.nonce) {
                samples.push((packet.nonce, started.elapsed().as_micros() as u64));
            }
        }
    }

    if samples.is_empty() {
        return unavailable();
    }
    samples.sort_by_key(|sample| sample.0);
    let mut sorted_rtts: Vec<u64> = samples.iter().map(|sample| sample.1).collect();
    sorted_rtts.sort_unstable();
    let median_us = sorted_rtts[sorted_rtts.len() / 2];
    let jitter_us = if samples.len() > 1 {
        samples
            .windows(2)
            .map(|pair| pair[1].1.abs_diff(pair[0].1))
            .sum::<u64>()
            / (samples.len() as u64 - 1)
    } else {
        0
    };
    let received = samples.len() as u32;
    let sent_count = nonce.max(1) as u32;
    PeerPingResult {
        challenge_id,
        state: "complete".into(),
        ping_ms: Some(((median_us + 500) / 1000) as u32),
        jitter_ms: Some(((jitter_us + 500) / 1000) as u32),
        loss_percent: Some(((sent_count - received) * 100 + sent_count / 2) / sent_count),
    }
}

#[tauri::command]
fn start_peer_ping(
    app: tauri::AppHandle,
    challenge_id: String,
    probe_id: String,
    player_id: String,
    token: String,
    secret: String,
    rendezvous_addr: String,
) -> Result<(), String> {
    if [&challenge_id, &probe_id, &player_id, &token, &secret]
        .iter()
        .any(|value| value.is_empty() || value.len() > 256)
        || rendezvous_addr.is_empty()
        || rendezvous_addr.len() > 512
    {
        return Err("Invalid peer-ping request".into());
    }
    thread::spawn(move || {
        let result = run_peer_ping(
            challenge_id,
            probe_id,
            player_id,
            token,
            secret,
            rendezvous_addr,
        );
        let _ = app.emit("peer-ping-result", result);
    });
    Ok(())
}

#[derive(Clone)]
struct ActiveDolphinProcess {
    id: String,
    stop_request: Arc<AtomicU8>,
    lifecycle_log_path: PathBuf,
}

#[derive(Default)]
struct DolphinProcessState(Mutex<Option<ActiveDolphinProcess>>);

const STOP_NONE: u8 = 0;
const STOP_LEAVE: u8 = 1;
const STOP_RETRY: u8 = 2;

fn append_dolphin_lifecycle_log(path: &Path, message: &str) {
    let timestamp_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_millis());
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(file, "{timestamp_ms} {message}");
        let _ = file.flush();
    }
}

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
    region: u8,
    #[serde(default)]
    country: u8,
    #[serde(default)]
    region_name: String,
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
    #[serde(default)]
    remote_ram_match: bool,
    #[serde(default = "default_frame_boundary")]
    frame_boundary: u8,
    #[serde(default)]
    start_fullscreen: bool,
    #[serde(default = "default_aspect_ratio")]
    aspect_ratio: u8,
    #[serde(default = "default_video_backend")]
    video_backend: String,
    #[serde(default = "default_internal_resolution")]
    internal_resolution: u8,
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
    2
}

fn default_aspect_ratio() -> u8 {
    5
}

fn default_video_backend() -> String {
    "D3D".into()
}

fn default_internal_resolution() -> u8 {
    1
}

const CLIENT_SETTINGS_DEFAULTS_VERSION: u8 = 3;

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
            remote_ram_match: false,
            frame_boundary: default_frame_boundary(),
            start_fullscreen: false,
            aspect_ratio: default_aspect_ratio(),
            video_backend: default_video_backend(),
            internal_resolution: default_internal_resolution(),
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
    #[serde(default)]
    remote_ram_match: bool,
    #[serde(default = "default_frame_boundary")]
    frame_boundary: u8,
    #[serde(default)]
    gecko_codes_path: String,
    #[serde(default)]
    wii_save_data_bin_path: String,
    #[serde(default)]
    disable_project_plus_music: bool,
    #[serde(default)]
    brawl_iso_path: String,
    #[serde(default)]
    project_plus_sd_path: String,
    #[serde(default)]
    sd_card_path: String,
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
    sd_card_path: String,
    game_path: String,
    replay_path: String,
    status_path: String,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
enum GameConfigFrameBoundary {
    BrawlHook,
    ViBeginField,
    ViEndField,
    ViNewField,
}

impl GameConfigFrameBoundary {
    fn as_ticket_value(self) -> u8 {
        match self {
            Self::BrawlHook => 0,
            Self::ViBeginField => 1,
            Self::ViEndField => 2,
            Self::ViNewField => 3,
        }
    }
}

fn effective_frame_boundary(selected: u8, game_override: Option<u8>) -> u8 {
    game_override.unwrap_or(selected)
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
enum GameConfigSaveType {
    GamecubeMemoryCard,
    WiiNand,
    WiiDataBin,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct GameConfigSave {
    #[serde(rename = "type")]
    kind: GameConfigSaveType,
    path: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct GameConfigManifest {
    schema_version: u32,
    game_id: String,
    revision: u16,
    #[serde(default)]
    frame_boundary: Option<GameConfigFrameBoundary>,
    #[serde(default)]
    gecko_codes: Option<String>,
    #[serde(default)]
    sd_card: Option<String>,
    #[serde(default)]
    save: Option<GameConfigSave>,
}

#[derive(Debug)]
struct ResolvedGameConfig {
    frame_boundary: Option<u8>,
    gecko_codes_path: Option<PathBuf>,
    sd_card_path: Option<PathBuf>,
    gamecube_memory_card_path: Option<PathBuf>,
    wii_nand_path: Option<PathBuf>,
    wii_save_data_bin_path: Option<PathBuf>,
}

fn game_data_nand_path(game_id: &str, revision: u16) -> Result<PathBuf, String> {
    let encoded_id = game_id
        .as_bytes()
        .iter()
        .map(|byte| format!("{byte:02X}"))
        .collect::<String>();
    let path = client_directory()?
        .join("GameData")
        .join(format!("{encoded_id}-r{revision}"))
        .join("NAND");
    fs::create_dir_all(&path).map_err(|error| {
        format!(
            "Could not create the isolated game NAND {}: {error}",
            path.display()
        )
    })?;
    Ok(path)
}

fn validate_game_config_identity(game_id: &str) -> Result<(), String> {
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

fn resolve_game_config_asset(
    config_directory: &Path,
    relative_path: &str,
    description: &str,
    expect_directory: bool,
) -> Result<PathBuf, String> {
    let relative = Path::new(relative_path);
    if relative_path.trim().is_empty()
        || relative.is_absolute()
        || relative.components().any(|component| {
            matches!(
                component,
                std::path::Component::ParentDir
                    | std::path::Component::RootDir
                    | std::path::Component::Prefix(_)
            )
        })
    {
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
    let candidate = config_directory.join(relative);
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

fn resolve_game_config_from_root(
    root: &Path,
    game_id: &str,
    revision: u16,
) -> Result<Option<ResolvedGameConfig>, String> {
    validate_game_config_identity(game_id)?;
    if !root.exists() {
        return Ok(None);
    }
    if !root.is_dir() {
        return Err(format!(
            "GameConfigs is not a directory: {}",
            root.display()
        ));
    }

    let mut manifests = Vec::new();
    for entry in
        fs::read_dir(root).map_err(|error| format!("Could not read {}: {error}", root.display()))?
    {
        let entry = entry.map_err(|error| {
            format!("Could not inspect an entry in {}: {error}", root.display())
        })?;
        if entry
            .file_type()
            .map_err(|error| format!("Could not inspect {}: {error}", entry.path().display()))?
            .is_dir()
        {
            let manifest = entry.path().join("game.json");
            if manifest.is_file() {
                manifests.push(manifest);
            }
        }
    }
    manifests.sort();

    let mut resolved = None;
    for manifest_path in manifests {
        let bytes = fs::read(&manifest_path).map_err(|error| {
            format!(
                "Could not read game config {}: {error}",
                manifest_path.display()
            )
        })?;
        let manifest: GameConfigManifest = serde_json::from_slice(&bytes)
            .map_err(|error| format!("Invalid game config {}: {error}", manifest_path.display()))?;
        if manifest.schema_version != 1 {
            return Err(format!(
                "Unsupported schema_version {} in {}",
                manifest.schema_version,
                manifest_path.display()
            ));
        }
        validate_game_config_identity(&manifest.game_id)
            .map_err(|error| format!("Invalid {}: {error}", manifest_path.display()))?;
        if manifest.game_id != game_id || manifest.revision != revision {
            continue;
        }
        if resolved.is_some() {
            return Err(format!(
                "More than one game config matches {game_id} revision {revision}"
            ));
        }

        let directory = manifest_path
            .parent()
            .ok_or_else(|| format!("Invalid game config path: {}", manifest_path.display()))?;
        let sd_card_path = manifest
            .sd_card
            .as_deref()
            .map(|path| resolve_game_config_asset(directory, path, "SD card image", false))
            .transpose()?;
        let gecko_codes_path = manifest
            .gecko_codes
            .as_deref()
            .map(|path| resolve_game_config_asset(directory, path, "Gecko code file", false))
            .transpose()?;
        if let Some(path) = &sd_card_path {
            let valid_extension = path
                .extension()
                .and_then(|value| value.to_str())
                .is_some_and(|value| {
                    value.eq_ignore_ascii_case("raw") || value.eq_ignore_ascii_case("img")
                });
            if !valid_extension {
                return Err("A game-config SD card must be a .raw or .img file".into());
            }
        }

        let mut gamecube_memory_card_path = None;
        let mut wii_nand_path = None;
        let mut wii_save_data_bin_path = None;
        if let Some(save) = manifest.save {
            match save.kind {
                GameConfigSaveType::GamecubeMemoryCard => {
                    gamecube_memory_card_path = Some(resolve_game_config_asset(
                        directory,
                        &save.path,
                        "GameCube memory card",
                        false,
                    )?);
                }
                GameConfigSaveType::WiiNand => {
                    wii_nand_path = Some(resolve_game_config_asset(
                        directory,
                        &save.path,
                        "Wii NAND folder",
                        true,
                    )?);
                }
                GameConfigSaveType::WiiDataBin => {
                    let path = resolve_game_config_asset(
                        directory,
                        &save.path,
                        "Wii data.bin save",
                        false,
                    )?;
                    if !path
                        .extension()
                        .and_then(|value| value.to_str())
                        .is_some_and(|value| value.eq_ignore_ascii_case("bin"))
                    {
                        return Err("A game-config Wii data.bin save must be a .bin file".into());
                    }
                    wii_save_data_bin_path = Some(path);
                }
            }
        }

        resolved = Some(ResolvedGameConfig {
            frame_boundary: manifest
                .frame_boundary
                .map(GameConfigFrameBoundary::as_ticket_value),
            gecko_codes_path,
            sd_card_path,
            gamecube_memory_card_path,
            wii_nand_path,
            wii_save_data_bin_path,
        });
    }
    Ok(resolved)
}

fn resolve_game_config(game_id: &str, revision: u16) -> Result<Option<ResolvedGameConfig>, String> {
    resolve_game_config_from_root(&client_directory()?.join("GameConfigs"), game_id, revision)
}

#[cfg(test)]
mod game_config_tests {
    use super::*;

    #[test]
    fn game_boundary_override_wins_over_debug_selection() {
        assert_eq!(effective_frame_boundary(3, Some(1)), 1);
        assert_eq!(effective_frame_boundary(1, Some(2)), 2);
        assert_eq!(effective_frame_boundary(3, None), 3);
    }

    fn test_root(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "brawlback-game-config-{name}-{}",
            std::process::id()
        ))
    }

    #[test]
    fn resolves_matching_config_and_adjacent_assets() {
        let root = test_root("valid");
        let game = root.join("test-game");
        let nand = game.join("nand");
        fs::create_dir_all(&nand).expect("create test NAND");
        fs::write(game.join("sd.raw"), b"sd").expect("write test SD");
        fs::write(
            game.join("game.json"),
            r#"{
                "schema_version": 1,
                "game_id": "TEST01",
                "revision": 2,
                "frame_boundary": "vi_end_field",
                "gecko_codes": "codes.ini",
                "sd_card": "sd.raw",
                "save": { "type": "wii_nand", "path": "nand" }
            }"#,
        )
        .expect("write test manifest");
        fs::write(
            game.join("codes.ini"),
            "[Gecko]\n$Test Code\n04000000 60000000\n",
        )
        .expect("write test Gecko codes");

        let config = resolve_game_config_from_root(&root, "TEST01", 2)
            .expect("resolve config")
            .expect("matching config");
        assert_eq!(config.frame_boundary, Some(2));
        assert!(config.gecko_codes_path.is_some_and(|path| path.is_file()));
        assert!(config.sd_card_path.is_some_and(|path| path.is_file()));
        assert!(config.wii_nand_path.is_some_and(|path| path.is_dir()));
        assert!(config.gamecube_memory_card_path.is_none());
        fs::remove_dir_all(root).expect("remove test config");
    }

    #[test]
    fn rejects_assets_outside_the_config_directory() {
        let root = test_root("escape");
        let game = root.join("test-game");
        fs::create_dir_all(&game).expect("create test config");
        fs::write(root.join("outside.raw"), b"sd").expect("write outside asset");
        fs::write(
            game.join("game.json"),
            r#"{
                "schema_version": 1,
                "game_id": "TEST01",
                "revision": 0,
                "sd_card": "../outside.raw"
            }"#,
        )
        .expect("write test manifest");

        let error = resolve_game_config_from_root(&root, "TEST01", 0)
            .expect_err("parent traversal must be rejected");
        assert!(error.contains("relative path"));
        fs::remove_dir_all(root).expect("remove test config");
    }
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
    state.settings.latency_mode = LatencyMode::Safe;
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
fn save_client_state(mut state: ClientState) -> Result<(), String> {
    state.settings.latency_mode = LatencyMode::Safe;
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
    remote_ram_match: bool,
    start_fullscreen: bool,
    aspect_ratio: u8,
    video_backend: String,
    internal_resolution: u8,
    brawl_iso_path: String,
    project_plus_sd_path: String,
    mut gamecube_memory_card_path: String,
    mut wii_nand_path: String,
    custom_game_path: String,
    custom_game_id: String,
    custom_game_revision: u16,
    mut ticket: MatchTicket,
) -> Result<(), String> {
    let executable = bundled_dolphin_path()?;
    if aspect_ratio > 5 {
        return Err("The selected aspect ratio is invalid".into());
    }
    if !matches!(video_backend.as_str(), "D3D" | "D3D12" | "Vulkan" | "OGL") {
        return Err("The selected video backend is invalid".into());
    }
    if !(1..=12).contains(&internal_resolution) {
        return Err("The selected internal resolution is invalid".into());
    }

    let custom_game = ticket.game.starts_with("dolphin:");
    ticket.enable_deep_logging = enable_deep_logging;
    ticket.enable_netplay_replays = enable_netplay_replays;
    ticket.enable_random_inputs = enable_random_inputs;
    ticket.remote_ram_match = remote_ram_match;
    ticket.disable_project_plus_music = disable_project_plus_music;
    ticket.input_delay_mode = LatencyMode::Safe;
    if custom_game {
        if custom_game_path.is_empty() || !Path::new(&custom_game_path).is_file() {
            return Err("The selected custom game is missing from Dolphin's game list".into());
        }
        ticket.game_path = custom_game_path;
        ticket.game_id = custom_game_id;
        ticket.game_revision = custom_game_revision;
        if let Some(config) = resolve_game_config(&ticket.game_id, ticket.game_revision)? {
            ticket.frame_boundary =
                effective_frame_boundary(ticket.frame_boundary, config.frame_boundary);
            ticket.gecko_codes_path = config
                .gecko_codes_path
                .map(|path| path.to_string_lossy().into_owned())
                .unwrap_or_default();
            if let Some(path) = config.sd_card_path {
                ticket.sd_card_path = path.to_string_lossy().into_owned();
            }
            if let Some(path) = config.gamecube_memory_card_path {
                gamecube_memory_card_path = path.to_string_lossy().into_owned();
                wii_nand_path.clear();
            }
            if let Some(path) = config.wii_nand_path {
                wii_nand_path = path.to_string_lossy().into_owned();
                gamecube_memory_card_path.clear();
            }
            if let Some(path) = config.wii_save_data_bin_path {
                ticket.wii_save_data_bin_path = path.to_string_lossy().into_owned();
                wii_nand_path = game_data_nand_path(&ticket.game_id, ticket.game_revision)?
                    .to_string_lossy()
                    .into_owned();
                gamecube_memory_card_path.clear();
            }
        }
    } else {
        // Brawl and Project+ use the boundary already validated for their shared Wii execution
        // path. Other games default to End Field and can override it in their game config.
        ticket.frame_boundary = effective_frame_boundary(
            ticket.frame_boundary,
            Some(GameConfigFrameBoundary::ViBeginField.as_ticket_value()),
        );
        validate_brawl_iso(Path::new(&brawl_iso_path))?;
    }
    if ticket.game == "brawl" {
        let config = resolve_game_config("ID-vBrawl Netplay Launcher", 0)?
            .ok_or_else(|| "The bundled vBrawl Netplay Launcher config is missing".to_string())?;
        ticket.frame_boundary =
            effective_frame_boundary(ticket.frame_boundary, config.frame_boundary);
        ticket.gecko_codes_path = config
            .gecko_codes_path
            .map(|path| path.to_string_lossy().into_owned())
            .unwrap_or_default();
        ticket.sd_card_path = config
            .sd_card_path
            .ok_or_else(|| "The bundled vBrawl SD card is missing".to_string())?
            .to_string_lossy()
            .into_owned();
        if let Some(path) = config.wii_nand_path {
            wii_nand_path = path.to_string_lossy().into_owned();
            gamecube_memory_card_path.clear();
        }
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

    let dolphin_log_dir = executable
        .parent()
        .ok_or_else(|| "Could not determine the bundled Dolphin directory".to_string())?
        .join("User")
        .join("Logs");
    let dolphin_log = dolphin_log_dir.join("dolphin.log");
    let lifecycle_log = dolphin_log_dir.join("brawlback-process-lifecycle.log");
    if let Err(error) = fs::remove_file(&dolphin_log) {
        if error.kind() != std::io::ErrorKind::NotFound {
            return Err(format!(
                "Could not clear Dolphin's previous log at {}: {error}",
                dolphin_log.display()
            ));
        }
    }
    if let Err(error) = fs::remove_file(&lifecycle_log) {
        if error.kind() != std::io::ErrorKind::NotFound {
            return Err(format!(
                "Could not clear Dolphin's previous lifecycle log at {}: {error}",
                lifecycle_log.display()
            ));
        }
    }
    append_dolphin_lifecycle_log(
        &lifecycle_log,
        &format!(
            "launch requested match={match_id} executable={}",
            executable.display()
        ),
    );

    let mut command = Command::new(executable);
    command.arg("--batch").arg("--config").arg(format!(
        "Main.Core.SaveNetplayReplays={}",
        if save_replays { "True" } else { "False" }
    ));
    command
        .arg("--config")
        .arg(format!(
            "Main.Display.Fullscreen={}",
            if start_fullscreen { "True" } else { "False" }
        ))
        .arg("--config")
        .arg(format!("GFX.Settings.AspectRatio={aspect_ratio}"))
        .arg("--config")
        .arg(format!("Main.Core.GFXBackend={video_backend}"))
        .arg("--config")
        .arg(format!(
            "GFX.Settings.InternalResolution={internal_resolution}"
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
    append_dolphin_lifecycle_log(
        &lifecycle_log,
        &format!("process spawned match={match_id} pid={}", child.id()),
    );
    let stop_request = Arc::new(AtomicU8::new(STOP_NONE));
    *active_match = Some(ActiveDolphinProcess {
        id: match_id.clone(),
        stop_request: Arc::clone(&stop_request),
        lifecycle_log_path: lifecycle_log.clone(),
    });
    drop(active_match);

    thread::spawn(move || {
        append_dolphin_lifecycle_log(&lifecycle_log, "process supervisor started");
        let mut last_status = String::new();
        let (mut result, exit_code) = loop {
            let requested_stop = stop_request.load(Ordering::Acquire);
            if requested_stop != STOP_NONE {
                append_dolphin_lifecycle_log(
                    &lifecycle_log,
                    &format!(
                        "client stop request observed kind={}; issuing OS process kill",
                        requested_stop
                    ),
                );
                let kill_result = child.kill();
                append_dolphin_lifecycle_log(
                    &lifecycle_log,
                    &format!("OS process kill returned {kill_result:?}; waiting for process"),
                );
                let exit = child.wait().ok();
                append_dolphin_lifecycle_log(
                    &lifecycle_log,
                    &format!("process wait after kill completed status={exit:?}"),
                );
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
                        append_dolphin_lifecycle_log(
                            &lifecycle_log,
                            &format!("managed Dolphin status changed state={}", status.state),
                        );
                        let _ = app.emit("dolphin-status", status);
                    }
                }
            }

            match child.try_wait() {
                Ok(Some(status)) if status.success() => {
                    append_dolphin_lifecycle_log(
                        &lifecycle_log,
                        &format!("Dolphin exited normally status={status:?}"),
                    );
                    break ("normal".to_string(), status.code());
                }
                Ok(Some(status)) => {
                    append_dolphin_lifecycle_log(
                        &lifecycle_log,
                        &format!("Dolphin exited with error status={status:?}"),
                    );
                    break ("error".to_string(), status.code());
                }
                Ok(None) => thread::sleep(Duration::from_millis(100)),
                Err(error) => {
                    append_dolphin_lifecycle_log(
                        &lifecycle_log,
                        &format!("Dolphin process monitor failed error={error}"),
                    );
                    break ("unknown".to_string(), None);
                }
            }
        };

        // The process can write its final failure and exit between the poll's read and try_wait.
        // Read once more after exit so a managed launch failure is never mistaken for a crash.
        if let Ok(encoded) = fs::read(&status_path) {
            if let Ok(status) = serde_json::from_slice::<DolphinStatus>(&encoded) {
                if status.match_id == match_id && status.state != last_status {
                    last_status = status.state.clone();
                    append_dolphin_lifecycle_log(
                        &lifecycle_log,
                        &format!("final managed Dolphin status state={}", status.state),
                    );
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
                append_dolphin_lifecycle_log(&lifecycle_log, "active process state cleared");
            }
        }
        append_dolphin_lifecycle_log(
            &lifecycle_log,
            &format!("emitting dolphin-exited result={result} exit_code={exit_code:?}"),
        );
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
    let (stop_request, lifecycle_log) = {
        let active = process_state
            .0
            .lock()
            .map_err(|_| "Dolphin process state is unavailable".to_string())?;
        match active.as_ref() {
            Some(process) if process.id == match_id => (
                Arc::clone(&process.stop_request),
                process.lifecycle_log_path.clone(),
            ),
            Some(_) => return Err("A different Dolphin session is running".into()),
            None => return Ok(()),
        }
    };

    append_dolphin_lifecycle_log(
        &lifecycle_log,
        &format!("stop_dolphin called retry={retry}; setting supervisor stop request"),
    );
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
            append_dolphin_lifecycle_log(&lifecycle_log, "stop_dolphin observed process exit");
            return Ok(());
        }
        thread::sleep(Duration::from_millis(25));
    }
    append_dolphin_lifecycle_log(
        &lifecycle_log,
        "stop_dolphin timed out waiting for process-state cleanup",
    );
    Err("Dolphin did not close in time".into())
}

#[tauri::command]
fn launch_replay(
    app: tauri::AppHandle,
    process_state: State<'_, DolphinProcessState>,
    replay_path: String,
    game: String,
    start_fullscreen: bool,
    aspect_ratio: u8,
    video_backend: String,
    internal_resolution: u8,
    brawl_iso_path: String,
    project_plus_sd_path: String,
    custom_game_path: String,
    custom_game_id: String,
    custom_game_revision: u16,
) -> Result<(), String> {
    let executable = bundled_dolphin_path()?;
    if aspect_ratio > 5 {
        return Err("The selected aspect ratio is invalid".into());
    }
    if !matches!(video_backend.as_str(), "D3D" | "D3D12" | "Vulkan" | "OGL") {
        return Err("The selected video backend is invalid".into());
    }
    if !(1..=12).contains(&internal_resolution) {
        return Err("The selected internal resolution is invalid".into());
    }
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

    let mut sd_card_path = String::new();
    let mut gamecube_memory_card_path = String::new();
    let mut wii_nand_path = String::new();
    if custom_game {
        if custom_game_id.is_empty() {
            return Err("The selected custom game has no Dolphin game ID".into());
        }
        if let Some(config) = resolve_game_config(&custom_game_id, custom_game_revision)? {
            if let Some(path) = config.sd_card_path {
                sd_card_path = path.to_string_lossy().into_owned();
            }
            if let Some(path) = config.gamecube_memory_card_path {
                gamecube_memory_card_path = path.to_string_lossy().into_owned();
            }
            if let Some(path) = config.wii_nand_path {
                wii_nand_path = path.to_string_lossy().into_owned();
            }
        }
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
        sd_card_path,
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
    let lifecycle_log = executable
        .parent()
        .ok_or_else(|| "Could not determine the bundled Dolphin directory".to_string())?
        .join("User")
        .join("Logs")
        .join("brawlback-process-lifecycle.log");
    append_dolphin_lifecycle_log(
        &lifecycle_log,
        &format!("replay launch requested id={launch_id}"),
    );
    let mut command = Command::new(&executable);
    command
        .arg("--batch")
        .arg("--config")
        .arg("Main.Core.SaveNetplayReplays=False")
        .arg("--config")
        .arg(format!(
            "Main.Display.Fullscreen={}",
            if start_fullscreen { "True" } else { "False" }
        ))
        .arg("--config")
        .arg(format!("GFX.Settings.AspectRatio={aspect_ratio}"))
        .arg("--config")
        .arg(format!("Main.Core.GFXBackend={video_backend}"))
        .arg("--config")
        .arg(format!(
            "GFX.Settings.InternalResolution={internal_resolution}"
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
        .arg(&ticket_path)
        .spawn()
        .map_err(|error| format!("Could not launch Dolphin: {error}"))?;
    append_dolphin_lifecycle_log(
        &lifecycle_log,
        &format!("replay process spawned id={launch_id} pid={}", child.id()),
    );
    *active = Some(ActiveDolphinProcess {
        id: launch_id.clone(),
        stop_request: Arc::new(AtomicU8::new(STOP_NONE)),
        lifecycle_log_path: lifecycle_log.clone(),
    });
    drop(active);

    thread::spawn(move || {
        let exit = child.wait().ok();
        append_dolphin_lifecycle_log(
            &lifecycle_log,
            &format!("replay process exited id={launch_id} status={exit:?}"),
        );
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
            open_external_url,
            start_peer_ping
        ])
        .run(tauri::generate_context!())
        .expect("error while running Brawlback client");
}
