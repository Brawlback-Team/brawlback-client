use netdev::interface::types::InterfaceType;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    net::{SocketAddr, TcpListener, ToSocketAddrs, UdpSocket},
    path::{Path, PathBuf},
    process::Command,
    sync::{
        atomic::{AtomicBool, AtomicU8, Ordering},
        Arc, Mutex, OnceLock,
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tauri::{Emitter, Manager, State};
use discord_rich_presence::{activity, DiscordIpc, DiscordIpcClient};

mod game_config;
mod game_saves;
mod game_titles;
mod bundled_dolphin;
mod updater;
mod vps_release;

use game_config::{
    validate_game_config_identity, GameConfigCatalog, GameConfigCatalogView, GameConfigDocument,
    GameConfigRoots, GameConfigSource, GameConfigUserFile, ResolvedGameConfig, ResolvedSdCard,
    SaveGameConfigRequest, DEFAULT_FRAME_BOUNDARY,
};
use game_titles::GameTitlePage;

struct ClientPaths {
    data: PathBuf,
    bundled_configs: PathBuf,
}

static CLIENT_PATHS: OnceLock<ClientPaths> = OnceLock::new();

static CLIENT_LOG_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

fn append_client_log(category: &str, message: &str) {
    // Installed applications cannot generally write beside their executable on macOS, and an
    // AppImage executable path is either mounted read-only or temporary. Keep diagnostics with
    // the rest of Brawlback's writable per-user data instead.
    let Ok(directory) = client_directory() else {
        return;
    };
    append_client_log_in(&directory, category, message);
}

/// Returns whether the line was written.
fn append_client_log_in(directory: &Path, category: &str, message: &str) -> bool {
    let sanitize = |value: &str, maximum: usize| {
        value
            .chars()
            .take(maximum)
            .map(|character| match character {
                '\r' | '\n' | '\t' => ' ',
                _ => character,
            })
            .collect::<String>()
    };
    let log_directory = directory.join("Logs");
    if fs::create_dir_all(&log_directory).is_err() {
        return false;
    }
    let _guard = CLIENT_LOG_LOCK.get_or_init(|| Mutex::new(())).lock().ok();
    let timestamp_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let Ok(mut file) = OpenOptions::new()
        .create(true)
        .append(true)
        .open(log_directory.join("brawlback-client.log"))
    else {
        return false;
    };
    writeln!(
        file,
        "{timestamp_ms} [{}] {}",
        sanitize(category, 48),
        sanitize(message, 2048)
    )
    .is_ok()
}

#[tauri::command]
fn write_client_log(category: String, message: String) -> Result<(), String> {
    if category.is_empty() || category.len() > 64 || message.len() > 4096 {
        return Err("Invalid client log entry".into());
    }
    append_client_log(&category, &message);
    Ok(())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ClientRuntimeInfo {
    version: &'static str,
    executable_path: String,
    previous_update_error: Option<String>,
}

fn update_error_path() -> Result<PathBuf, String> {
    let executable = bundled_dolphin::client_path()?;
    let install_directory = executable
        .parent()
        .ok_or_else(|| "Could not locate the client installation directory".to_string())?;
    Ok(install_directory.join(".brawlback-update-error.txt"))
}

#[tauri::command]
fn client_runtime_info() -> Result<ClientRuntimeInfo, String> {
    let executable = bundled_dolphin::client_path()?;
    let previous_update_error = fs::read_to_string(update_error_path()?)
        .ok()
        .and_then(|error| {
            error
                .lines()
                .map(str::trim)
                .find(|line| !line.is_empty())
                .map(|line| line.chars().take(512).collect::<String>())
        })
        .filter(|error| !error.is_empty());
    let info = ClientRuntimeInfo {
        version: env!("CARGO_PKG_VERSION"),
        executable_path: executable.to_string_lossy().into_owned(),
        previous_update_error,
    };
    append_client_log(
        "app",
        &format!(
            "runtime version={} executable={}",
            info.version, info.executable_path
        ),
    );
    Ok(info)
}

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
#[serde(rename_all = "camelCase")]
struct PeerPingRequest {
    challenge_id: String,
    probe_id: String,
    player_id: String,
    token: String,
    secret: String,
    rendezvous_addr: String,
}

pub fn run_peer_ping_request_file(input: &Path, output: &Path) -> Result<(), String> {
    let request: PeerPingRequest = serde_json::from_slice(
        &fs::read(input).map_err(|error| format!("Could not read peer-ping request: {error}"))?,
    )
    .map_err(|error| format!("Invalid peer-ping request: {error}"))?;
    let result = run_peer_ping(
        request.challenge_id,
        request.probe_id,
        request.player_id,
        request.token,
        request.secret,
        request.rendezvous_addr,
    );
    fs::write(
        output,
        serde_json::to_vec_pretty(&result)
            .map_err(|error| format!("Could not encode peer-ping result: {error}"))?,
    )
    .map_err(|error| format!("Could not write peer-ping result: {error}"))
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
    let unavailable_with_reason = |reason: &str| {
        append_client_log(
            "peer-ping",
            &format!(
                "unavailable candidate={} reason={reason}",
                &challenge_id[..challenge_id.len().min(8)]
            ),
        );
        unavailable()
    };
    let Some(rendezvous) = rendezvous_addr
        .to_socket_addrs()
        .ok()
        .and_then(|mut addresses| addresses.next())
    else {
        return unavailable_with_reason("rendezvous address could not be resolved");
    };

    let wildcard = if rendezvous.is_ipv6() {
        "[::]:0"
    } else {
        "0.0.0.0:0"
    };
    let Ok(route_socket) = UdpSocket::bind(wildcard) else {
        return unavailable_with_reason("route socket bind failed");
    };
    if route_socket.connect(rendezvous).is_err() {
        return unavailable_with_reason("rendezvous route failed");
    }
    let Ok(local_ip) = route_socket.local_addr().map(|address| address.ip()) else {
        return unavailable_with_reason("local route address unavailable");
    };
    // Listen on every local interface so a peer on this machine can use the server-provided
    // loopback endpoint while LAN and Internet peers can still reach the same socket. Advertise
    // the routed interface address rather than the wildcard bind address.
    let Ok(socket) = UdpSocket::bind(wildcard) else {
        return unavailable_with_reason("measurement socket bind failed");
    };
    let _ = socket.set_read_timeout(Some(Duration::from_millis(40)));
    let Ok(bound_endpoint) = socket.local_addr() else {
        return unavailable_with_reason("measurement socket address unavailable");
    };
    let local_endpoint = SocketAddr::new(local_ip, bound_endpoint.port());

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
    let peer_endpoints = loop {
        let now = Instant::now();
        if now >= registration_deadline {
            return unavailable_with_reason("rendezvous manifest timed out");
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
        let endpoints: Vec<SocketAddr> = manifest
            .players
            .into_iter()
            .filter(|candidate| candidate.player_id != player_id)
            .filter_map(|candidate| candidate.endpoint.parse::<SocketAddr>().ok())
            .collect();
        if endpoints.is_empty() {
            continue;
        }
        break endpoints;
    };
    append_client_log(
        "peer-ping",
        &format!(
            "manifest candidate={} peers={}",
            &challenge_id[..challenge_id.len().min(8)],
            peer_endpoints.len()
        ),
    );

    let measurement_deadline = Instant::now() + Duration::from_millis(2200);
    let mut next_probe = Instant::now();
    let mut nonce = 0u64;
    let mut sent: HashMap<(SocketAddr, u64), Instant> = HashMap::new();
    let mut samples: HashMap<SocketAddr, Vec<(u64, u64)>> = peer_endpoints
        .iter()
        .copied()
        .map(|endpoint| (endpoint, Vec::new()))
        .collect();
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
            for endpoint in &peer_endpoints {
                if socket.send_to(payload.as_bytes(), endpoint).is_ok() {
                    sent.insert((*endpoint, nonce), Instant::now());
                }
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
            if let Some(started) = sent.remove(&(source, packet.nonce)) {
                if let Some(peer_samples) = samples.get_mut(&source) {
                    peer_samples.push((packet.nonce, started.elapsed().as_micros() as u64));
                }
            }
        }
    }

    if samples.values().any(Vec::is_empty) {
        return unavailable_with_reason("one or more peers returned no samples");
    }
    let sent_count = nonce.max(1) as u32;
    let mut worst_median_us = 0;
    let mut worst_jitter_us = 0;
    let mut worst_loss_percent = 0;
    for peer_samples in samples.values_mut() {
        peer_samples.sort_by_key(|sample| sample.0);
        let mut sorted_rtts: Vec<u64> = peer_samples.iter().map(|sample| sample.1).collect();
        sorted_rtts.sort_unstable();
        worst_median_us = worst_median_us.max(sorted_rtts[sorted_rtts.len() / 2]);
        let jitter_us = if peer_samples.len() > 1 {
            peer_samples
                .windows(2)
                .map(|pair| pair[1].1.abs_diff(pair[0].1))
                .sum::<u64>()
                / (peer_samples.len() as u64 - 1)
        } else {
            0
        };
        worst_jitter_us = worst_jitter_us.max(jitter_us);
        let received = peer_samples.len() as u32;
        worst_loss_percent =
            worst_loss_percent.max(((sent_count - received) * 100 + sent_count / 2) / sent_count);
    }
    PeerPingResult {
        challenge_id,
        state: "complete".into(),
        ping_ms: Some(((worst_median_us + 500) / 1000) as u32),
        jitter_ms: Some(((worst_jitter_us + 500) / 1000) as u32),
        loss_percent: Some(worst_loss_percent),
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
        append_client_log(
            "peer-ping",
            &format!(
                "started candidate={}",
                &challenge_id[..challenge_id.len().min(8)]
            ),
        );
        let result = run_peer_ping(
            challenge_id,
            probe_id,
            player_id,
            token,
            secret,
            rendezvous_addr,
        );
        append_client_log(
            "peer-ping",
            &format!(
                "finished candidate={} state={} ping_ms={:?} jitter_ms={:?} loss_percent={:?}",
                &result.challenge_id[..result.challenge_id.len().min(8)],
                result.state,
                result.ping_ms,
                result.jitter_ms,
                result.loss_percent
            ),
        );
        let _ = app.emit("peer-ping-result", result);
    });
    Ok(())
}

#[tauri::command]
fn detect_connection_type() -> Option<String> {
    let interface = netdev::Interface::default().ok()?;
    if interface.is_tun()
        || matches!(
            interface.if_type,
            InterfaceType::Tunnel | InterfaceType::Ppp
        )
    {
        return None;
    }
    match interface.if_type {
        InterfaceType::Wireless80211 => Some("wifi".to_string()),

        InterfaceType::Ethernet
        | InterfaceType::GigabitEthernet
        | InterfaceType::FastEthernetT
        | InterfaceType::FastEthernetFx
        | InterfaceType::Ethernet3Megabit => Some("ethernet".to_string()),
        _ => None,
    }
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

    open_system_url(url)
}

/// Starts a program from the host desktop rather than from Brawlback's AppImage runtime.
///
/// linuxdeploy AppImages prepend their bundled libraries to `LD_LIBRARY_PATH`. That environment is
/// correct for Brawlback itself, but passing it to `xdg-open` can make a host or Flatpak browser load
/// incompatible libraries and fail before opening a window.
pub(crate) fn host_command(program: &str) -> Command {
    let command = Command::new(program);
    #[cfg(target_os = "linux")]
    {
        let mut command = command;
        command.env_remove("LD_LIBRARY_PATH");
        command.env_remove("LD_PRELOAD");
        command
    }
    #[cfg(not(target_os = "linux"))]
    {
        command
    }
}

fn open_system_url(url: &str) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    let result = host_command("rundll32.exe")
        .arg("url.dll,FileProtocolHandler")
        .arg(url)
        .spawn();
    #[cfg(target_os = "macos")]
    let result = host_command("open").arg(url).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let result = host_command("xdg-open").arg(url).spawn();

    result
        .map(|_| ())
        .map_err(|error| format!("Could not open the browser: {error}"))
}

const WORKOS_AUTHORIZE_URL: &str = "https://api.workos.com/user_management/authorize";
const WORKOS_CLIENT_ID: &str = match option_env!("BRAWLBACK_WORKOS_CLIENT_ID") {
    Some(value) => value,
    None => "client_01M5CREEBWWMBRPJMWK3DYD7Z5",
};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct WorkOSAuthResult {
    code: String,
    code_verifier: String,
}

enum WorkOSCallback {
    Ignore,
    Complete(Result<String, String>),
}

fn random_url_token(bytes: usize) -> String {
    let mut value = vec![0u8; bytes];
    rand::rng().fill_bytes(&mut value);
    URL_SAFE_NO_PAD.encode(value)
}

fn workos_authorize_url(
    mode: &str,
    redirect_uri: &str,
    state: &str,
    challenge: &str,
) -> Result<url::Url, String> {
    if mode != "sign-in" && mode != "sign-up" {
        return Err("Invalid authentication mode".into());
    }
    let mut authorize = url::Url::parse(WORKOS_AUTHORIZE_URL).map_err(|error| error.to_string())?;
    authorize
        .query_pairs_mut()
        .append_pair("response_type", "code")
        .append_pair("client_id", WORKOS_CLIENT_ID)
        .append_pair("redirect_uri", redirect_uri)
        .append_pair("provider", "authkit")
        .append_pair("screen_hint", mode)
        .append_pair("prompt", "login")
        .append_pair("max_age", "0")
        .append_pair("state", state)
        .append_pair("code_challenge", challenge)
        .append_pair("code_challenge_method", "S256");
    Ok(authorize)
}

fn read_loopback_request_target(
    stream: &mut std::net::TcpStream,
) -> Result<Option<String>, String> {
    // A browser may establish the loopback connection before it sends the request. In particular,
    // Firefox is more likely than Chromium to expose that timing. Read through the complete HTTP
    // headers instead of treating the first socket read as the complete callback.
    stream
        .set_nonblocking(false)
        .map_err(|error| format!("Could not configure the authentication callback: {error}"))?;
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .map_err(|error| format!("Could not configure the authentication callback: {error}"))?;

    let mut request = Vec::with_capacity(2048);
    let mut chunk = [0u8; 2048];
    loop {
        match stream.read(&mut chunk) {
            Ok(0) => return Ok(None),
            Ok(count) => {
                request.extend_from_slice(&chunk[..count]);
                if request.windows(4).any(|window| window == b"\r\n\r\n") {
                    break;
                }
                if request.len() >= 16 * 1024 {
                    return Err("Authentication callback request was too large".into());
                }
            }
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                return Ok(None)
            }
            Err(error) => {
                return Err(format!(
                    "Could not read the authentication callback: {error}"
                ))
            }
        }
    }

    let request_text = String::from_utf8_lossy(&request);
    let first_line = request_text
        .lines()
        .next()
        .unwrap_or("");
    let mut fields = first_line.split_whitespace();
    if fields.next() != Some("GET") {
        return Ok(None);
    }
    Ok(fields.next().map(str::to_owned))
}

fn parse_workos_callback(target: &str, expected_state: &str) -> WorkOSCallback {
    let Ok(callback) = url::Url::parse(&format!("http://127.0.0.1{target}")) else {
        return WorkOSCallback::Ignore;
    };
    if callback.path() != "/auth/callback" {
        return WorkOSCallback::Ignore;
    }
    let parameters: HashMap<String, String> = callback.query_pairs().into_owned().collect();
    if !parameters
        .get("state")
        .is_some_and(|value| value == expected_state)
    {
        // Do not let a speculative request or an unrelated local process consume the one-time
        // callback. The matching callback can still arrive before the overall deadline.
        return WorkOSCallback::Ignore;
    }
    if let Some(error) = parameters
        .get("error_description")
        .or_else(|| parameters.get("error"))
    {
        return WorkOSCallback::Complete(Err(error.clone()));
    }
    WorkOSCallback::Complete(
        parameters
            .get("code")
            .cloned()
            .ok_or_else(|| "Authentication code was missing".to_string()),
    )
}

fn write_loopback_response(stream: &mut std::net::TcpStream, status: &str, body: &str) {
    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\n\r\n{}",
        body.len(),
        body
    );
    let _ = stream.write_all(response.as_bytes());
    let _ = stream.flush();
}

fn authenticate_with_workos_blocking(mode: &str) -> Result<WorkOSAuthResult, String> {
    let listener = TcpListener::bind("127.0.0.1:0")
        .map_err(|error| format!("Could not start the authentication callback: {error}"))?;
    listener
        .set_nonblocking(true)
        .map_err(|error| error.to_string())?;
    let port = listener
        .local_addr()
        .map_err(|error| error.to_string())?
        .port();
    let redirect_uri = format!("http://127.0.0.1:{port}/auth/callback");
    let state = random_url_token(32);
    let verifier = random_url_token(48);
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    let authorize = workos_authorize_url(mode, &redirect_uri, &state, &challenge)?;
    append_client_log(
        "auth",
        &format!("Opening WorkOS {mode} flow with loopback callback port {port}"),
    );
    open_system_url(authorize.as_str())?;

    let deadline = Instant::now() + Duration::from_secs(180);
    let code = loop {
        if Instant::now() >= deadline {
            return Err("Authentication timed out".into());
        }
        match listener.accept() {
            Ok((mut stream, _)) => {
                let Some(target) = read_loopback_request_target(&mut stream)? else {
                    append_client_log("auth", "Ignored an incomplete loopback browser connection");
                    continue;
                };
                match parse_workos_callback(&target, &state) {
                    WorkOSCallback::Ignore => {
                        append_client_log("auth", "Ignored an unrelated loopback browser request");
                        write_loopback_response(&mut stream, "404 Not Found", "Not found.");
                    }
                    WorkOSCallback::Complete(outcome) => {
                        let body = if outcome.is_ok() {
                            append_client_log("auth", "Received a valid WorkOS callback");
                            "Authentication complete. You can return to Brawlback."
                        } else {
                            append_client_log("auth", "WorkOS returned an authentication error");
                            "Authentication failed. You can return to Brawlback."
                        };
                        write_loopback_response(&mut stream, "200 OK", body);
                        break outcome?;
                    }
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(50))
            }
            Err(error) => return Err(format!("Authentication callback failed: {error}")),
        }
    };

    Ok(WorkOSAuthResult {
        code,
        code_verifier: verifier,
    })
}

#[cfg(test)]
mod workos_auth_tests {
    use super::*;

    #[cfg(target_os = "linux")]
    #[test]
    fn host_programs_do_not_inherit_appimage_loader_overrides() {
        let command = host_command("xdg-open");
        let overrides = command
            .get_envs()
            .map(|(name, value)| (name.to_string_lossy().into_owned(), value.is_none()))
            .collect::<std::collections::HashMap<_, _>>();
        assert_eq!(overrides.get("LD_LIBRARY_PATH"), Some(&true));
        assert_eq!(overrides.get("LD_PRELOAD"), Some(&true));
    }

    #[test]
    fn authorization_requires_fresh_interactive_authentication() {
        let url = workos_authorize_url(
            "sign-up",
            "http://127.0.0.1:8484/auth/callback",
            "state-value",
            "challenge-value",
        )
        .expect("valid authorization URL");
        let query: std::collections::HashMap<_, _> = url.query_pairs().into_owned().collect();
        assert_eq!(
            query.get("screen_hint").map(String::as_str),
            Some("sign-up")
        );
        assert_eq!(query.get("max_age").map(String::as_str), Some("0"));
        assert_eq!(query.get("prompt").map(String::as_str), Some("login"));
        assert_eq!(
            query.get("code_challenge_method").map(String::as_str),
            Some("S256")
        );
    }

    #[test]
    fn callback_parser_ignores_requests_that_do_not_belong_to_the_auth_flow() {
        assert!(matches!(
            parse_workos_callback("/favicon.ico", "expected"),
            WorkOSCallback::Ignore
        ));
        assert!(matches!(
            parse_workos_callback("/auth/callback?code=wrong&state=other", "expected"),
            WorkOSCallback::Ignore
        ));
    }

    #[test]
    fn callback_parser_accepts_matching_pkce_state() {
        match parse_workos_callback(
            "/auth/callback?code=authorization-code&state=expected",
            "expected",
        ) {
            WorkOSCallback::Complete(Ok(code)) => assert_eq!(code, "authorization-code"),
            _ => panic!("matching callback was not accepted"),
        }
    }

    #[test]
    fn loopback_reader_waits_for_fragmented_browser_request() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind callback listener");
        let address = listener.local_addr().expect("callback address");
        let writer = thread::spawn(move || {
            let mut stream = std::net::TcpStream::connect(address).expect("connect callback");
            stream.write_all(b"GET /auth/call").expect("first fragment");
            thread::sleep(Duration::from_millis(20));
            stream
                .write_all(b"back?code=test&state=value HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
                .expect("second fragment");
        });
        let (mut stream, _) = listener.accept().expect("accept callback");
        let target = read_loopback_request_target(&mut stream)
            .expect("read callback")
            .expect("callback target");
        writer.join().expect("writer completed");
        assert_eq!(target, "/auth/callback?code=test&state=value");
    }
}

#[tauri::command]
async fn authenticate_with_workos(mode: String) -> Result<WorkOSAuthResult, String> {
    tauri::async_runtime::spawn_blocking(move || authenticate_with_workos_blocking(&mode))
        .await
        .map_err(|error| format!("Authentication task failed: {error}"))?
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
#[serde(deny_unknown_fields)]
struct DolphinStatus {
    schema_version: u8,
    match_id: String,
    sequence: u64,
    state: String,
    #[serde(default)]
    reason: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    error_code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    process_id: Option<u32>,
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
    #[serde(default = "default_enable_in_game_chat")]
    enable_in_game_chat: bool,
    #[serde(default = "default_enable_discord_rich_presence")]
    enable_discord_rich_presence: bool,
    #[serde(default)]
    disable_project_plus_music: bool,
    #[serde(default = "default_enable_deep_logging")]
    enable_deep_logging: bool,
    #[serde(default = "default_enable_netplay_replays")]
    enable_netplay_replays: bool,
    #[serde(default)]
    enable_random_inputs: bool,
    #[serde(default)]
    remote_ram_match: bool,
    #[serde(default)]
    start_fullscreen: bool,
    #[serde(default = "default_aspect_ratio")]
    aspect_ratio: u8,
    #[serde(default = "default_video_backend")]
    video_backend: String,
    #[serde(default = "default_internal_resolution")]
    internal_resolution: u8,
    #[serde(default)]
    controller_type: ControllerType,
    #[serde(default)]
    controller_tag_profile: ControllerTagProfile,
    #[serde(default)]
    latency_mode: LatencyMode,
    #[serde(default)]
    latency_override_enabled: bool,
    #[serde(default = "default_latency_override_delay")]
    latency_override_delay: u32,
    #[serde(default = "default_latency_override_rollback")]
    latency_override_rollback: u32,
    #[serde(default = "default_maximum_match_ping_ms")]
    maximum_match_ping_ms: u32,
    #[serde(default)]
    brawl_iso_path: String,
    #[serde(default)]
    project_plus_sd_path: String,
    #[serde(default)]
    other_games_path: String,
    /// Individual discs the player added, such as one chosen while importing a game config.
    #[serde(default)]
    extra_game_files: Vec<String>,
    #[serde(default)]
    setup_complete: bool,
}

fn default_save_replays() -> bool {
    true
}

fn default_enable_in_game_chat() -> bool {
    true
}

fn default_enable_discord_rich_presence() -> bool {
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

fn default_maximum_match_ping_ms() -> u32 {
    150
}

fn default_aspect_ratio() -> u8 {
    5
}

fn default_video_backend() -> String {
    "Vulkan".into()
}

fn default_internal_resolution() -> u8 {
    1
}

fn default_rumble() -> bool {
    true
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

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum ControllerType {
    #[default]
    Gamecube,
    Wiimote,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ControllerTagProfile {
    enabled: bool,
    tag: String,
    #[serde(default = "default_rumble")]
    rumble: bool,
    l: u8,
    r: u8,
    z: u8,
    taunt_up: u8,
    taunt_side: u8,
    taunt_down: u8,
    a: u8,
    b: u8,
    c_stick: u8,
    y: u8,
    x: u8,
    tap_jump: bool,
}

impl Default for ControllerTagProfile {
    fn default() -> Self {
        Self {
            enabled: false,
            tag: String::new(),
            rumble: default_rumble(),
            l: 3,
            r: 3,
            z: 4,
            taunt_up: 10,
            taunt_side: 11,
            taunt_down: 12,
            a: 0,
            b: 1,
            c_stick: 5,
            y: 2,
            x: 2,
            tap_jump: true,
        }
    }
}

impl Default for ClientSettings {
    fn default() -> Self {
        Self {
            // App.tsx supplies the build's authoritative server URL. Keeping the native default
            // empty prevents a stale endpoint compiled into Rust from overriding that value.
            server_url: String::new(),
            settings_defaults_version: CLIENT_SETTINGS_DEFAULTS_VERSION,
            save_replays: default_save_replays(),
            enable_in_game_chat: default_enable_in_game_chat(),
            enable_discord_rich_presence: true,
            disable_project_plus_music: false,
            enable_deep_logging: default_enable_deep_logging(),
            enable_netplay_replays: default_enable_netplay_replays(),
            enable_random_inputs: false,
            remote_ram_match: false,
            start_fullscreen: false,
            aspect_ratio: default_aspect_ratio(),
            video_backend: default_video_backend(),
            internal_resolution: default_internal_resolution(),
            controller_type: ControllerType::Gamecube,
            controller_tag_profile: ControllerTagProfile::default(),
            latency_mode: LatencyMode::Safe,
            latency_override_enabled: false,
            latency_override_delay: default_latency_override_delay(),
            latency_override_rollback: default_latency_override_rollback(),
            maximum_match_ping_ms: default_maximum_match_ping_ms(),
            brawl_iso_path: String::new(),
            project_plus_sd_path: String::new(),
            other_games_path: String::new(),
            extra_game_files: Vec::new(),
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
    controller_type: ControllerType,
    controller_tag: String,
    controller_profile: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct MatchAssignmentV1 {
    #[serde(rename = "type")]
    event_type: String,
    contract_version: u8,
    match_id: String,
    player_id: String,
    seat: u8,
    players: Vec<RosterPlayer>,
    rendezvous_addr: String,
    rendezvous_token: String,
    expires_at: String,
    test_solo: bool,
    game: String,
    input_delay_mode: LatencyMode,
    rollback_window_override: Option<u32>,
    frame_boundary: u8,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ManagedLaunchTicketV1 {
    schema_version: u8,
    mode: String,
    match_id: String,
    player_id: String,
    seat: u8,
    players: Vec<RosterPlayer>,
    rendezvous_addr: String,
    rendezvous_token: String,
    expires_at: String,
    test_solo: bool,
    game: String,
    input_delay_mode: LatencyMode,
    #[serde(skip_serializing_if = "Option::is_none")]
    input_delay_override: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    rollback_window_override: Option<u32>,
    enable_deep_logging: bool,
    enable_netplay_replays: bool,
    enable_random_inputs: bool,
    remote_ram_match: bool,
    aspect_ratio: u8,
    video_backend: String,
    internal_resolution: u8,
    frame_boundary: u8,
    gecko_codes_path: String,
    wii_save_data_bin_path: String,
    disable_project_plus_music: bool,
    brawl_iso_path: String,
    project_plus_sd_path: String,
    sd_card_path: String,
    game_path: String,
    game_id: String,
    game_revision: u16,
    game_platform: u8,
    status_path: String,
    replay_output_path: String,
    save_replays: bool,
    start_fullscreen: bool,
    gamecube_memory_card_path: String,
    wii_nand_path: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    base_disc_path: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    replay_game_name: String,
    /// Identifies a player-selected SD card whose bytes differ per player but must match a shared
    /// manifest. It feeds the session fingerprint and is not part of the ticket.
    #[serde(skip)]
    sd_card_identity: Option<String>,
    #[serde(default)]
    session_fingerprint: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    replay_input_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    stress_test: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    simulate_remote_p2: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    native_stress: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    stress_interval: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    full_scan_benchmark: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    full_scan_keep_tracking: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    parallel_dirty_compare: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tracked_bitmap_clear: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    compare_confirmed_ram: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    compare_confirmed_video: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    stop_ram_compare_on_mismatch: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    coarse_fifo_timing: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    late_vi_guard: Option<bool>,
}

impl From<MatchAssignmentV1> for ManagedLaunchTicketV1 {
    fn from(assignment: MatchAssignmentV1) -> Self {
        Self {
            schema_version: 1,
            mode: "netplay".into(),
            match_id: assignment.match_id,
            player_id: assignment.player_id,
            seat: assignment.seat,
            players: assignment.players,
            rendezvous_addr: assignment.rendezvous_addr,
            rendezvous_token: assignment.rendezvous_token,
            expires_at: assignment.expires_at,
            test_solo: assignment.test_solo,
            game: assignment.game,
            input_delay_mode: assignment.input_delay_mode,
            input_delay_override: None,
            rollback_window_override: assignment.rollback_window_override,
            enable_deep_logging: false,
            enable_netplay_replays: false,
            enable_random_inputs: false,
            remote_ram_match: false,
            aspect_ratio: default_aspect_ratio(),
            video_backend: default_video_backend(),
            internal_resolution: default_internal_resolution(),
            frame_boundary: assignment.frame_boundary,
            disable_project_plus_music: false,
            gecko_codes_path: String::new(),
            wii_save_data_bin_path: String::new(),
            brawl_iso_path: String::new(),
            project_plus_sd_path: String::new(),
            sd_card_path: String::new(),
            game_path: String::new(),
            game_id: String::new(),
            game_revision: 0,
            game_platform: default_wii_platform(),
            status_path: String::new(),
            replay_output_path: String::new(),
            save_replays: true,
            start_fullscreen: false,
            gamecube_memory_card_path: String::new(),
            wii_nand_path: String::new(),
            base_disc_path: String::new(),
            replay_game_name: String::new(),
            sd_card_identity: None,
            session_fingerprint: String::new(),
            replay_input_path: None,
            stress_test: None,
            simulate_remote_p2: None,
            native_stress: None,
            stress_interval: None,
            full_scan_benchmark: None,
            full_scan_keep_tracking: None,
            parallel_dirty_compare: None,
            tracked_bitmap_clear: None,
            compare_confirmed_ram: None,
            compare_confirmed_video: None,
            stop_ram_compare_on_mismatch: None,
            coarse_fifo_timing: None,
            late_vi_guard: None,
        }
    }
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
    player_names: Vec<String>,
    characters: Vec<String>,
}

const REPLAY_HEADER_SIZE: usize = 32;
const NETPLAY_REPLAY_HEADER_SIZE: usize = 160;
const NETPLAY_REPLAY_MIN_VERSION: u32 = 2;
const NETPLAY_REPLAY_MAX_VERSION: u32 = 4;
const NETPLAY_REPLAY_MAGIC: &[u8; 8] = b"BBNPR\0\r\n";

fn default_wii_platform() -> u8 {
    2
}

fn validate_match_contract_version(version: u8) -> Result<(), String> {
    if version == 1 {
        Ok(())
    } else {
        Err(format!(
            "Unsupported matchmaking contract version {version}; this client supports version 1"
        ))
    }
}

fn write_file_atomic(path: &Path, contents: &[u8]) -> Result<(), String> {
    let file_name = path
        .file_name()
        .and_then(|value| value.to_str())
        .ok_or_else(|| format!("Invalid output path: {}", path.display()))?;
    let temporary = path.with_file_name(format!(".{file_name}.{}.tmp", std::process::id()));
    let _ = fs::remove_file(&temporary);
    let result = (|| {
        let mut file = OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&temporary)
            .map_err(|error| format!("Could not create {}: {error}", temporary.display()))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            file.set_permissions(fs::Permissions::from_mode(0o600))
                .map_err(|error| format!("Could not restrict {}: {error}", temporary.display()))?;
        }
        file.write_all(contents)
            .map_err(|error| format!("Could not write {}: {error}", temporary.display()))?;
        file.sync_all()
            .map_err(|error| format!("Could not flush {}: {error}", temporary.display()))?;
        fs::rename(&temporary, path).map_err(|error| {
            format!(
                "Could not publish {} as {}: {error}",
                temporary.display(),
                path.display()
            )
        })
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

fn publish_launch_ticket<T: Serialize>(path: &Path, ticket: &T) -> Result<(), String> {
    let encoded = serde_json::to_vec(ticket)
        .map_err(|error| format!("Could not encode the managed launch ticket: {error}"))?;
    write_file_atomic(path, &encoded)
}

fn unique_launch_suffix() -> Result<String, String> {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|error| format!("The system clock is invalid: {error}"))?
        .as_nanos();
    Ok(format!("{}-{nanos}", std::process::id()))
}

fn hash_managed_asset(path: &str, normalize_gecko_text: bool) -> Result<Option<String>, String> {
    if path.is_empty() {
        return Ok(None);
    }
    let metadata = fs::metadata(path)
        .map_err(|error| format!("Could not fingerprint managed asset {path}: {error}"))?;
    if metadata.len() > 64 * 1024 * 1024 {
        return Err(format!(
            "Managed metadata asset is unexpectedly large: {path}"
        ));
    }
    let contents = fs::read(path)
        .map_err(|error| format!("Could not fingerprint managed asset {path}: {error}"))?;
    if !normalize_gecko_text {
        return Ok(Some(format!("{:x}", Sha256::digest(contents))));
    }

    // Git may check text files out with CRLF on Windows and LF on Linux/macOS. Dolphin parses
    // both forms identically, so the managed-session identity must not distinguish them.
    let mut canonical = Vec::with_capacity(contents.len());
    let mut index = 0;
    while index < contents.len() {
        if contents[index] == b'\r' && contents.get(index + 1).is_some_and(|byte| *byte == b'\n') {
            canonical.push(b'\n');
            index += 2;
        } else {
            canonical.push(contents[index]);
            index += 1;
        }
    }

    // Older Brawlback releases wrote "$[project] Code name". Dolphin's canonical syntax is
    // "$Code name [creator]", but the compatibility parser treats both forms identically. Hash
    // them identically too, otherwise an updated existing install cannot match a fresh install.
    if let Ok(text) = std::str::from_utf8(&canonical) {
        let mut normalized = String::with_capacity(text.len());
        for line in text.split_inclusive('\n') {
            let (body, newline) = line
                .strip_suffix('\n')
                .map_or((line, ""), |body| (body, "\n"));
            let (enabled, header) = body
                .strip_prefix("+$[")
                .map(|header| ("+", header))
                .or_else(|| body.strip_prefix("$[").map(|header| ("", header)))
                .unwrap_or(("", ""));
            if !header.is_empty() {
                if let Some((legacy_creator, name)) = header.split_once(']') {
                    let name = name.trim_start();
                    normalized.push_str(enabled);
                    normalized.push('$');
                    normalized.push_str(name);
                    if !name.ends_with(']') {
                        normalized.push_str(" [");
                        normalized.push_str(legacy_creator);
                        normalized.push(']');
                    }
                    normalized.push_str(newline);
                    continue;
                }
            }
            normalized.push_str(body);
            normalized.push_str(newline);
        }
        canonical = normalized.into_bytes();
    }
    Ok(Some(format!("{:x}", Sha256::digest(canonical))))
}

fn managed_session_fingerprint(ticket: &ManagedLaunchTicketV1) -> Result<String, String> {
    let sd_size = if ticket.sd_card_path.is_empty() {
        None
    } else {
        Some(
            fs::metadata(&ticket.sd_card_path)
                .map_err(|error| {
                    format!(
                        "Could not fingerprint managed SD card {}: {error}",
                        ticket.sd_card_path
                    )
                })?
                .len(),
        )
    };
    let shared = serde_json::json!({
        "contract": 1,
        "game": ticket.game,
        "game_id": ticket.game_id,
        "game_revision": ticket.game_revision,
        "game_platform": ticket.game_platform,
        "players": ticket.players,
        "input_delay_mode": ticket.input_delay_mode,
        "rollback_window_override": ticket.rollback_window_override,
        "frame_boundary": ticket.frame_boundary,
        "gecko_codes_sha256": hash_managed_asset(&ticket.gecko_codes_path, true)?,
        "wii_save_sha256": hash_managed_asset(&ticket.wii_save_data_bin_path, false)?,
        "sd_size": sd_size,
        "project_plus_sd_sha256": ticket.sd_card_identity,
        "save_mode": if !ticket.gamecube_memory_card_path.is_empty() {
            "gamecube_memory_card"
        } else if !ticket.wii_nand_path.is_empty() {
            "wii_nand"
        } else {
            "default"
        },
    });
    let encoded = serde_json::to_vec(&shared).map_err(|error| error.to_string())?;
    Ok(format!("{:x}", Sha256::digest(encoded)))
}

fn finalize_managed_launch_ticket(ticket: &mut ManagedLaunchTicketV1) -> Result<(), String> {
    if ticket.schema_version != 1 || ticket.mode != "netplay" {
        return Err("Only Managed Launch V1 netplay tickets can be finalized".into());
    }
    if ticket.match_id.is_empty()
        || ticket.player_id.is_empty()
        || ticket.game.is_empty()
        || ticket.rendezvous_addr.is_empty()
        || ticket.rendezvous_token.is_empty()
        || ticket.status_path.is_empty()
    {
        return Err("The managed launch identity is incomplete".into());
    }
    if ticket.players.is_empty()
        || ticket.players.len() > 4
        || ticket.seat == 0
        || usize::from(ticket.seat) > ticket.players.len()
    {
        return Err("The managed launch roster is invalid".into());
    }
    let mut seats = std::collections::BTreeSet::new();
    let mut ids = std::collections::BTreeSet::new();
    for player in &ticket.players {
        if player.player_id.is_empty()
            || player.display_name.is_empty()
            || player.seat == 0
            || player.seat > 4
            || !seats.insert(player.seat)
            || !ids.insert(player.player_id.as_str())
        {
            return Err("The managed launch roster contains duplicate or invalid players".into());
        }
    }
    if seats.iter().copied().ne(1..=ticket.players.len() as u8)
        || ticket.test_solo != (ticket.players.len() == 1)
    {
        return Err("The managed launch roster is not contiguous".into());
    }
    if ticket.aspect_ratio > 5
        || !(1..=12).contains(&ticket.internal_resolution)
        || ticket.frame_boundary > 5
        || !matches!(
            ticket.video_backend.as_str(),
            "D3D" | "D3D12" | "Vulkan" | "OGL"
        )
        || ticket.input_delay_override.is_some_and(|value| value > 60)
        || ticket
            .rollback_window_override
            .is_some_and(|value| !(1..=10).contains(&value))
    {
        return Err("The managed launch settings are outside their supported ranges".into());
    }
    if !ticket.gamecube_memory_card_path.is_empty() && !ticket.wii_nand_path.is_empty() {
        return Err(
            "A managed launch cannot use a GameCube memory card and Wii NAND override together"
                .into(),
        );
    }
    let stress = ticket.stress_test.unwrap_or(false);
    let native_stress = ticket.native_stress.unwrap_or(false);
    let simulated_peer = ticket.simulate_remote_p2.unwrap_or(false);
    if (native_stress || simulated_peer) && (ticket.players.len() != 1 || ticket.seat != 1) {
        return Err("Solo rollback diagnostics require a one-player seat-one roster".into());
    }
    if native_stress && (!stress || simulated_peer) {
        return Err("Native rollback stress settings are inconsistent".into());
    }
    if stress && ticket.rollback_window_override.is_none() {
        return Err("Rollback stress requires an explicit rollback window".into());
    }
    ticket.session_fingerprint = managed_session_fingerprint(ticket)?;
    Ok(())
}

/// Headless entry point used by developer harnesses. It uses the same strict model, validation,
/// fingerprinting, atomic publication, and permissions as a production managed launch.
pub fn build_managed_ticket_file(input_path: &Path, output_path: &Path) -> Result<(), String> {
    let encoded = fs::read(input_path)
        .map_err(|error| format!("Could not read {}: {error}", input_path.display()))?;
    let mut ticket: ManagedLaunchTicketV1 = serde_json::from_slice(&encoded)
        .map_err(|error| format!("The managed launch request is invalid: {error}"))?;
    if let Some(config) = load_game_configs()?.by_key(&ticket.game)? {
        ticket.sd_card_identity = sd_card_identity(config)?;
    }
    finalize_managed_launch_ticket(&mut ticket)?;
    publish_launch_ticket(output_path, &ticket)
}

#[cfg(test)]
mod managed_contract_tests {
    use super::*;

    fn assignment_json() -> serde_json::Value {
        serde_json::json!({
            "type": "match_found",
            "contract_version": 1,
            "match_id": "match-fixture",
            "player_id": "player-one",
            "seat": 1,
            "players": [{
                "player_id": "player-one",
                "display_name": "Player One",
                "seat": 1,
                "controller_type": "gamecube",
                "controller_tag": "P1",
                "controller_profile": "001122"
            }],
            "rendezvous_addr": "match.example.invalid:9000",
            "rendezvous_token": "fixture-token",
            "expires_at": "2026-10-19T12:00:00Z",
            "test_solo": true,
            "game": "project-plus",
            "input_delay_mode": "safe",
            "frame_boundary": 1
        })
    }

    fn launch_command_request_json() -> serde_json::Value {
        serde_json::json!({
            "assignment": assignment_json(),
            "saveReplays": true,
            "enableDeepLogging": false,
            "enableNetplayReplays": true,
            "enableRandomInputs": false,
            "remoteRamMatch": false,
            "disableProjectPlusMusic": true,
            "startFullscreen": false,
            "aspectRatio": 5,
            "videoBackend": "D3D",
            "internalResolution": 1,
            "latencyOverrideEnabled": false,
            "latencyOverrideDelay": 1,
            "baseDiscPath": "fixtures/brawl.iso",
            "projectPlusSdPath": "fixtures/sd.raw",
            "gamecubeMemoryCardPath": "",
            "wiiNandPath": "",
            "customGamePath": "",
            "customGameId": "",
            "customGameRevision": 0,
            "customGamePlatform": 2
        })
    }

    #[test]
    fn tauri_launch_command_accepts_the_exact_typescript_envelope() {
        let request: ManagedLaunchRequest = serde_json::from_value(launch_command_request_json())
            .expect("deserialize the launch_dolphin request envelope");
        assert_eq!(request.assignment.frame_boundary, 1);
        assert!(request.disable_project_plus_music);
        assert_eq!(request.assignment.contract_version, 1);
        assert!(request.enable_netplay_replays);
    }

    #[test]
    fn tauri_launch_command_rejects_assignment_without_frame_boundary() {
        let mut request = launch_command_request_json();
        request["assignment"]
            .as_object_mut()
            .expect("assignment object")
            .remove("frame_boundary");
        let error = serde_json::from_value::<ManagedLaunchRequest>(request)
            .err()
            .expect("missing negotiated boundary must fail");
        assert!(error.to_string().contains("frame_boundary"));
    }

    #[test]
    fn local_server_override_accepts_loopback_ports_only() {
        for url in [
            "ws://127.0.0.1:8080",
            "ws://127.0.0.1:18080",
            "ws://localhost:49152",
        ] {
            let arguments = ["--test-server-url".to_string(), url.to_string()];
            assert_eq!(
                test_server_override_from_args(arguments),
                Some(url.to_string())
            );
        }
        for url in [
            "ws://15.204.91.26:8080",
            "wss://127.0.0.1:8080",
            "ws://127.0.0.1:0",
            "ws://127.0.0.1:8080/path",
            "ws://localhost:not-a-port",
        ] {
            let arguments = ["--test-server-url".to_string(), url.to_string()];
            assert_eq!(test_server_override_from_args(arguments), None);
        }
    }

    #[test]
    fn local_test_player_accepts_only_supported_seats() {
        for player in 1..=4 {
            let arguments = ["--test-player".to_string(), player.to_string()];
            assert_eq!(test_player_number_from_args(arguments), Some(player));
        }
        for player in ["0", "5", "not-a-seat"] {
            let arguments = ["--test-player".to_string(), player.to_string()];
            assert_eq!(test_player_number_from_args(arguments), None);
        }
    }

    #[test]
    fn native_settings_do_not_embed_a_server_endpoint() {
        assert!(ClientSettings::default().server_url.is_empty());
        assert_eq!(ClientSettings::default().video_backend, "Vulkan");
        assert!(ClientSettings::default().enable_in_game_chat);
    }

    #[test]
    fn older_settings_default_to_ingame_chat_enabled() {
        let settings: ClientSettings =
            serde_json::from_value(serde_json::json!({ "serverUrl": "" }))
                .expect("deserialize older client settings");
        assert!(settings.enable_in_game_chat);
    }

    #[test]
    fn dolphin_chat_preference_updates_only_its_ini_key() {
        let original = "[Core]\r\nCPUThread = True\r\n\r\n[NetPlay]\r\nNickname = Nyx\r\n";
        let disabled = set_ini_value(original, "NetPlay", "EnableInGameChat", "False");
        assert!(disabled.contains("Nickname = Nyx\r\nEnableInGameChat = False\r\n"));
        assert!(disabled.contains("[Core]\r\nCPUThread = True"));

        let enabled = set_ini_value(&disabled, "NetPlay", "EnableInGameChat", "True");
        assert!(enabled.contains("EnableInGameChat = True"));
        assert_eq!(enabled.matches("EnableInGameChat").count(), 1);
    }

    #[test]
    fn dolphin_chat_preference_uses_the_bundled_runtime_profile() {
        let root = tempfile::tempdir().unwrap();
        let user = root.path().join("User");
        let settings = ClientSettings { enable_in_game_chat: false, ..ClientSettings::default() };
        let active = user.join("Config/Dolphin.ini");
        fs::create_dir_all(active.parent().unwrap()).unwrap();
        fs::write(&active, "[Core]\nCPUThread = True\n[NetPlay]\nNickname = Player\n").unwrap();
        persist_dolphin_settings_at(&user, &settings).unwrap();
        let contents = fs::read_to_string(&active).unwrap();
        assert!(contents.contains("CPUThread = True"));
        assert!(contents.contains("Nickname = Player"));
        assert!(contents.contains("EnableInGameChat = False"));
    }

    #[test]
    fn canonical_managed_launch_fixture_matches_ticket_contract() {
        let fixture_path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../protocol/testdata/managed-launch-v1.json");
        let fixture: serde_json::Value =
            serde_json::from_slice(&fs::read(fixture_path).expect("read managed launch fixture"))
                .expect("parse managed launch fixture");

        let assignment: MatchAssignmentV1 =
            serde_json::from_value(assignment_json()).expect("parse assignment fixture");
        let mut ticket = ManagedLaunchTicketV1::from(assignment);
        ticket.players.push(RosterPlayer {
            player_id: "player-two".into(),
            display_name: "Player Two".into(),
            seat: 2,
            controller_type: ControllerType::Gamecube,
            controller_tag: "P2".into(),
            controller_profile: "001122".into(),
        });
        ticket.test_solo = false;
        ticket.input_delay_override = Some(1);
        ticket.rollback_window_override = Some(5);
        ticket.enable_netplay_replays = true;
        ticket.disable_project_plus_music = true;
        ticket.frame_boundary = 1;
        ticket.brawl_iso_path = "fixtures/brawl.iso".into();
        ticket.project_plus_sd_path = "fixtures/sd.raw".into();
        ticket.game_id = "RSBE01".into();
        ticket.status_path = "fixtures/session.status.json".into();
        ticket.replay_output_path = "fixtures/replays".into();
        ticket.wii_nand_path = "fixtures/nand".into();
        ticket.session_fingerprint =
            "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef".into();

        assert_eq!(
            serde_json::to_value(ticket).expect("serialize ticket"),
            fixture
        );
    }

    #[test]
    fn canonical_managed_status_fixture_matches_status_contract() {
        let fixture_path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../protocol/testdata/managed-status-v1.json");
        let status: DolphinStatus =
            serde_json::from_slice(&fs::read(fixture_path).expect("read managed status fixture"))
                .expect("parse managed status fixture");
        assert_eq!(status.schema_version, 1);
        assert_eq!(status.sequence, 3);
        assert_eq!(status.state, "synchronizing");
    }

    #[test]
    fn accepts_only_the_supported_matchmaking_contract() {
        assert!(validate_match_contract_version(1).is_ok());
        for unsupported in [0, 2, u8::MAX] {
            assert!(validate_match_contract_version(unsupported).is_err());
        }
    }

    #[test]
    fn assignment_is_strict_and_separate_from_the_launch_ticket() {
        let assignment: MatchAssignmentV1 =
            serde_json::from_value(assignment_json()).expect("valid assignment");
        let launch = ManagedLaunchTicketV1::from(assignment);
        let encoded = serde_json::to_value(launch).expect("serialize managed launch");
        assert_eq!(encoded["schema_version"], 1);
        assert_eq!(encoded["mode"], "netplay");
        assert!(encoded.get("contract_version").is_none());
        assert!(encoded.get("type").is_none());
        assert_eq!(encoded["frame_boundary"], 1);

        let mut missing_version = assignment_json();
        missing_version
            .as_object_mut()
            .expect("assignment object")
            .remove("contract_version");
        assert!(serde_json::from_value::<MatchAssignmentV1>(missing_version).is_err());

        let mut polluted_assignment = assignment_json();
        polluted_assignment["input_delay_override"] = serde_json::json!(1);
        assert!(serde_json::from_value::<MatchAssignmentV1>(polluted_assignment).is_err());

        let mut negotiated_assignment = assignment_json();
        negotiated_assignment["rollback_window_override"] = serde_json::json!(5);
        let assignment: MatchAssignmentV1 =
            serde_json::from_value(negotiated_assignment).expect("negotiated assignment");
        let launch = ManagedLaunchTicketV1::from(assignment);
        assert_eq!(launch.rollback_window_override, Some(5));
    }

    #[test]
    fn atomic_write_publishes_only_the_complete_document() {
        let directory = std::env::temp_dir().join(format!(
            "brawlback-managed-ticket-test-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(&directory).expect("create ticket test directory");
        let path = directory.join("ticket.json");
        write_file_atomic(&path, br#"{"schema_version":1}"#).expect("publish ticket");
        assert_eq!(
            fs::read(&path).expect("read published ticket"),
            br#"{"schema_version":1}"#
        );
        assert_eq!(
            fs::read_dir(&directory)
                .expect("read ticket test directory")
                .count(),
            1
        );
        fs::remove_dir_all(directory).expect("remove ticket test directory");
    }

    #[test]
    fn session_fingerprint_excludes_local_settings() {
        let assignment: MatchAssignmentV1 =
            serde_json::from_value(assignment_json()).expect("valid assignment");
        let mut first = ManagedLaunchTicketV1::from(assignment);
        first.frame_boundary = 1;
        first.rollback_window_override = Some(5);
        first.input_delay_override = Some(1);
        let first_hash = managed_session_fingerprint(&first).expect("first fingerprint");

        first.input_delay_override = Some(4);
        assert_eq!(
            managed_session_fingerprint(&first).expect("local-delay fingerprint"),
            first_hash
        );

        first.disable_project_plus_music = !first.disable_project_plus_music;
        assert_eq!(
            managed_session_fingerprint(&first).expect("local-music fingerprint"),
            first_hash
        );
        first.disable_project_plus_music = !first.disable_project_plus_music;

        first.rollback_window_override = Some(4);
        assert_ne!(
            managed_session_fingerprint(&first).expect("rollback fingerprint"),
            first_hash
        );
    }

    #[test]
    fn session_fingerprint_canonicalizes_gecko_code_line_endings() {
        let directory = std::env::temp_dir().join(format!(
            "brawlback-managed-code-fingerprint-test-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(&directory).expect("create fingerprint test directory");
        let lf_path = directory.join("codes-lf.ini");
        let crlf_path = directory.join("codes-crlf.ini");
        let legacy_path = directory.join("codes-legacy.ini");
        let changed_path = directory.join("codes-changed.ini");
        let canonical_codes = b"[Gecko]\n$Test [Brawlback]\n04000000 60000000\n\
$Disable Challenger Approaches [ds22]\n04000004 60000000\n";
        fs::write(&lf_path, canonical_codes).expect("write LF codes");
        fs::write(
            &crlf_path,
            b"[Gecko]\r\n$Test [Brawlback]\r\n04000000 60000000\r\n\
$Disable Challenger Approaches [ds22]\r\n04000004 60000000\r\n",
        )
        .expect("write CRLF codes");
        fs::write(
            &legacy_path,
            b"[Gecko]\n$[Brawlback] Test\n04000000 60000000\n\
$[vBrawl] Disable Challenger Approaches [ds22]\n04000004 60000000\n",
        )
        .expect("write legacy-title codes");
        fs::write(
            &changed_path,
            b"[Gecko]\n$Test [Brawlback]\n04000000 60000001\n\
$Disable Challenger Approaches [ds22]\n04000004 60000000\n",
        )
        .expect("write changed codes");

        let assignment: MatchAssignmentV1 =
            serde_json::from_value(assignment_json()).expect("valid assignment");
        let mut ticket = ManagedLaunchTicketV1::from(assignment);
        ticket.gecko_codes_path = lf_path.to_string_lossy().into_owned();
        let lf_hash = managed_session_fingerprint(&ticket).expect("LF fingerprint");
        ticket.gecko_codes_path = crlf_path.to_string_lossy().into_owned();
        assert_eq!(
            managed_session_fingerprint(&ticket).expect("CRLF fingerprint"),
            lf_hash
        );
        ticket.gecko_codes_path = legacy_path.to_string_lossy().into_owned();
        assert_eq!(
            managed_session_fingerprint(&ticket).expect("legacy-title fingerprint"),
            lf_hash
        );
        ticket.gecko_codes_path = changed_path.to_string_lossy().into_owned();
        assert_ne!(
            managed_session_fingerprint(&ticket).expect("changed-code fingerprint"),
            lf_hash
        );

        fs::remove_dir_all(directory).expect("remove fingerprint test directory");
    }
}

const CHARACTER_OFFSETS: [usize; 4] = [0xB0, 0x10C, 0x168, 0x1C4];

fn netplay_replay_metadata(path: &Path) -> Option<(String, usize)> {
    let mut file = fs::File::open(path).ok()?;
    let mut header = [0_u8; NETPLAY_REPLAY_HEADER_SIZE];
    file.read_exact(&mut header).ok()?;
    let version = u32::from_le_bytes(header[8..12].try_into().ok()?);
    if &header[0..8] != NETPLAY_REPLAY_MAGIC
        || !(NETPLAY_REPLAY_MIN_VERSION..=NETPLAY_REPLAY_MAX_VERSION).contains(&version)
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

fn replay_game_name(catalog: Option<&GameConfigCatalog>, game_key: &str) -> String {
    catalog
        .and_then(|catalog| catalog.by_key(game_key).ok().flatten())
        .and_then(|config| config.name.clone().or_else(|| config.replay_folder.clone()))
        .unwrap_or_else(|| game_key.into())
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
        0x35 => "Knuckles",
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

fn replay_player_names(file_name: &str) -> Vec<String> {
    let stem = Path::new(file_name)
        .file_stem()
        .and_then(|value| value.to_str())
        .unwrap_or(file_name);

    let encoded_names = if let Some(replay_marker) = stem.rfind(" rp_") {
        let before_replay = &stem[..replay_marker];
        const EXPORTED_AT_LENGTH: usize = 20;
        if before_replay.len() <= EXPORTED_AT_LENGTH {
            return Vec::new();
        }
        let (names, exported_at) = before_replay.split_at(before_replay.len() - EXPORTED_AT_LENGTH);
        let bytes = exported_at.as_bytes();
        let timestamp_shape_matches = bytes.len() == EXPORTED_AT_LENGTH
            && bytes[0] == b' '
            && bytes[5] == b'-'
            && bytes[8] == b'-'
            && bytes[11] == b' '
            && bytes[14] == b'_'
            && bytes[17] == b'_'
            && bytes.iter().enumerate().all(|(index, byte)| {
                matches!(index, 0 | 5 | 8 | 11 | 14 | 17) || byte.is_ascii_digit()
            });
        if !timestamp_shape_matches {
            return Vec::new();
        }
        names
    } else if stem.ends_with("-p1")
        || stem.ends_with("-p2")
        || stem.ends_with("-p3")
        || stem.ends_with("-p4")
    {
        return Vec::new();
    } else if let Some((recording_id, names)) = stem.split_once(' ') {
        let valid_recording_id = recording_id
            .strip_suffix("-p1")
            .or_else(|| recording_id.strip_suffix("-p2"))
            .or_else(|| recording_id.strip_suffix("-p3"))
            .or_else(|| recording_id.strip_suffix("-p4"))
            .is_some_and(|match_id| {
                match_id.len() == 32 && match_id.bytes().all(|byte| byte.is_ascii_hexdigit())
            });
        if !valid_recording_id {
            return Vec::new();
        }
        names
    } else {
        return Vec::new();
    };

    encoded_names
        .split("_vs_")
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .collect()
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
    fn maps_project_plus_character_ids() {
        assert_eq!(character_name(0x32), Some("Roy"));
        assert_eq!(character_name(0x35), Some("Knuckles"));
    }

    #[test]
    fn export_sections_copy_present_files_and_mark_missing_ones() {
        let root = tempfile::tempdir().unwrap();
        let present = root.path().join("present.log");
        fs::write(&present, "first line\nsecond line\n").unwrap();
        let mut report = Vec::new();
        write_export_section(&mut report, "Present", &present).unwrap();
        write_export_section(&mut report, "Missing", &root.path().join("absent.log")).unwrap();
        let text = String::from_utf8(report).unwrap();
        assert!(text.contains("===== Present ("));
        assert!(text.contains("first line\nsecond line\n"));
        assert!(text.contains("===== Missing ("));
        assert!(text.contains("(no file)"));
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
    fn reads_display_names_from_native_and_netplay_replay_names() {
        assert_eq!(
            replay_player_names(
                "XynTheSword_vs_NyxTheShield 2026-10-21 06_31_33 rp_261021_0630_29.bin"
            ),
            vec!["XynTheSword", "NyxTheShield"]
        );
        assert_eq!(
            replay_player_names(
                "e47be7adbbd9c2086967f6d6c8a923ec-p2 XynTheSword_vs_NyxTheShield.npr"
            ),
            vec!["XynTheSword", "NyxTheShield"]
        );
        assert!(replay_player_names("e47be7adbbd9c2086967f6d6c8a923ec-p2.npr").is_empty());
        assert!(replay_player_names("rp_261021_0630_29.bin").is_empty());
    }

    #[test]
    fn reads_netplay_replay_header() {
        let path = std::env::temp_dir().join(format!(
            "brawlback-netplay-replay-header-{}.npr",
            std::process::id()
        ));
        let mut header = [0_u8; NETPLAY_REPLAY_HEADER_SIZE];
        header[0..8].copy_from_slice(NETPLAY_REPLAY_MAGIC);
        header[8..12].copy_from_slice(&NETPLAY_REPLAY_MAX_VERSION.to_le_bytes());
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
struct ManagedReplayLaunchTicketV1 {
    schema_version: u8,
    mode: &'static str,
    match_id: String,
    game: String,
    brawl_iso_path: String,
    project_plus_sd_path: String,
    sd_card_path: String,
    game_path: String,
    base_disc_path: String,
    gecko_codes_path: String,
    wii_save_data_bin_path: String,
    replay_game_name: String,
    controller_tag: String,
    controller_profile: String,
    replay_path: String,
    status_path: String,
    aspect_ratio: u8,
    video_backend: String,
    internal_resolution: u8,
    disable_project_plus_music: bool,
    start_fullscreen: bool,
    gamecube_memory_card_path: String,
    wii_nand_path: String,
    save_replays: bool,
}

struct ReplayTicketRequest {
    native_replay: bool,
    launch_id: String,
    game: String,
    replay_path: String,
    status_path: String,
    start_fullscreen: bool,
    aspect_ratio: u8,
    video_backend: String,
    internal_resolution: u8,
    disable_project_plus_music: bool,
    controller_tag: String,
    controller_profile: String,
}

fn prepare_replay_launch_ticket(
    request: ReplayTicketRequest,
    launch: &LaunchGame,
    paths: ConfigLaunchPaths,
    gamecube_memory_card_path: String,
    wii_nand_path: String,
) -> Result<ManagedReplayLaunchTicketV1, String> {
    let replay_game_name = if request.native_replay {
        launch
            .config
            .as_ref()
            .and_then(|config| config.replay_folder.clone())
            .ok_or_else(|| "This game does not support in-game replays".to_string())?
    } else {
        paths.replay_game_name.clone()
    };
    let user_sd_card = launch
        .config
        .as_ref()
        .is_some_and(|config| matches!(config.sd_card, Some(ResolvedSdCard::UserFile(_))));
    let ticket = ManagedReplayLaunchTicketV1 {
        schema_version: 1,
        mode: if request.native_replay {
            "replay"
        } else {
            "netplay_replay"
        },
        match_id: request.launch_id,
        game: request.game,
        brawl_iso_path: paths.base_disc_path.clone(),
        project_plus_sd_path: if user_sd_card {
            paths.sd_card_path.clone()
        } else {
            String::new()
        },
        sd_card_path: paths.sd_card_path,
        game_path: launch.game_path.to_string_lossy().into_owned(),
        base_disc_path: paths.base_disc_path,
        gecko_codes_path: paths.gecko_codes_path,
        wii_save_data_bin_path: paths.wii_save_data_bin_path,
        replay_game_name,
        controller_tag: if request.native_replay {
            request.controller_tag
        } else {
            String::new()
        },
        controller_profile: if request.native_replay {
            request.controller_profile
        } else {
            String::new()
        },
        replay_path: request.replay_path,
        status_path: request.status_path,
        aspect_ratio: request.aspect_ratio,
        video_backend: request.video_backend,
        internal_resolution: request.internal_resolution,
        disable_project_plus_music: request.disable_project_plus_music,
        start_fullscreen: request.start_fullscreen,
        gamecube_memory_card_path,
        wii_nand_path,
        save_replays: false,
    };
    validate_replay_launch_ticket(&ticket)?;
    Ok(ticket)
}

fn validate_replay_launch_ticket(ticket: &ManagedReplayLaunchTicketV1) -> Result<(), String> {
    if ticket.schema_version != 1 || !matches!(ticket.mode, "replay" | "netplay_replay") {
        return Err("Only Managed Launch V1 replay tickets are supported".into());
    }
    if ticket.match_id.is_empty()
        || ticket.game.is_empty()
        || ticket.replay_path.is_empty()
        || ticket.status_path.is_empty()
    {
        return Err("The managed replay launch identity is incomplete".into());
    }
    if ticket.aspect_ratio > 5
        || !(1..=12).contains(&ticket.internal_resolution)
        || !matches!(
            ticket.video_backend.as_str(),
            "D3D" | "D3D12" | "Vulkan" | "OGL"
        )
    {
        return Err("The managed replay launch settings are outside their supported ranges".into());
    }
    if !ticket.gamecube_memory_card_path.is_empty() && !ticket.wii_nand_path.is_empty() {
        return Err(
            "A managed launch cannot use a GameCube memory card and Wii NAND override together"
                .into(),
        );
    }
    if ticket.mode == "replay"
        && (ticket.brawl_iso_path.is_empty() || ticket.replay_game_name.is_empty())
    {
        return Err("The in-game replay configuration is incomplete".into());
    }
    if ticket.controller_tag.is_empty() != ticket.controller_profile.is_empty() {
        return Err("The replay controller profile is incomplete".into());
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct OfflineLaunchRequest {
    game: String,
    start_fullscreen: bool,
    aspect_ratio: u8,
    video_backend: String,
    internal_resolution: u8,
    controller_type: ControllerType,
    disable_project_plus_music: bool,
    base_disc_path: String,
    project_plus_sd_path: String,
    custom_game_path: String,
    custom_game_id: String,
    custom_game_revision: u16,
    controller_tag: String,
    controller_profile: String,
}

/// A game played alone, outside matchmaking. It boots on Dolphin's own save folder, which a game
/// config's save is seeded into, and never touches the fixed saves matches and replays start from.
#[derive(Serialize)]
struct ManagedOfflineLaunchTicketV1 {
    schema_version: u8,
    mode: &'static str,
    match_id: String,
    game: String,
    game_path: String,
    /// The identity of `game_path`, which Dolphin checks before booting it.
    game_id: String,
    game_revision: u16,
    brawl_iso_path: String,
    project_plus_sd_path: String,
    sd_card_path: String,
    base_disc_path: String,
    gecko_codes_path: String,
    wii_save_data_bin_path: String,
    replay_game_name: String,
    controller_tag: String,
    controller_profile: String,
    status_path: String,
    aspect_ratio: u8,
    video_backend: String,
    internal_resolution: u8,
    controller_type: ControllerType,
    /// Offline play has no peer to wait for, so it never adds input delay.
    input_delay_override: u32,
    disable_project_plus_music: bool,
    start_fullscreen: bool,
    /// Empty, so Dolphin keeps the player's own memory card and NAND.
    gamecube_memory_card_path: String,
    wii_nand_path: String,
    save_replays: bool,
}

/// Brawl mods boot their offline launcher, or their netplay launcher when they name none, with the
/// config's SD card and Gecko codes. Any other game boots its disc as Dolphin would.
fn prepare_offline_launch_ticket(
    request: OfflineLaunchRequest,
    launch_id: String,
    status_path: String,
    launch: &LaunchGame,
    paths: ConfigLaunchPaths,
) -> Result<ManagedOfflineLaunchTicketV1, String> {
    let brawl_mod = launch
        .config
        .as_ref()
        .filter(|config| config.category == game_config::GameConfigType::BrawlMod);
    let (game_path, game_id, game_revision) =
        match brawl_mod.and_then(|config| config.offline_launcher_path.clone()) {
            Some(Ok(path)) => {
                let file_name = path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .ok_or_else(|| "The offline launcher has no usable file name".to_string())?;
                let game_id = game_config::launcher_game_id(file_name);
                (path, game_id, 0)
            }
            Some(Err(error)) => return Err(format!("This game can't be played offline: {error}")),
            None => (launch.game_path.clone(), launch.game_id.clone(), launch.revision),
        };
    let paths = if brawl_mod.is_some() {
        paths
    } else {
        ConfigLaunchPaths::default()
    };
    let user_sd_card = brawl_mod
        .is_some_and(|config| matches!(config.sd_card, Some(ResolvedSdCard::UserFile(_))));
    let ticket = ManagedOfflineLaunchTicketV1 {
        schema_version: 1,
        mode: "offline",
        match_id: launch_id,
        game: request.game,
        game_path: game_path.to_string_lossy().into_owned(),
        game_id,
        game_revision,
        brawl_iso_path: paths.base_disc_path.clone(),
        project_plus_sd_path: if user_sd_card {
            paths.sd_card_path.clone()
        } else {
            String::new()
        },
        sd_card_path: paths.sd_card_path,
        base_disc_path: paths.base_disc_path,
        gecko_codes_path: paths.gecko_codes_path,
        // A game config's save is seeded into Dolphin's own folder before launch, and that folder is
        // the save offline, so no override is sent.
        wii_save_data_bin_path: String::new(),
        replay_game_name: paths.replay_game_name,
        controller_tag: request.controller_tag,
        controller_profile: request.controller_profile,
        status_path,
        aspect_ratio: request.aspect_ratio,
        video_backend: request.video_backend,
        internal_resolution: request.internal_resolution,
        controller_type: request.controller_type,
        input_delay_override: 0,
        disable_project_plus_music: request.disable_project_plus_music,
        start_fullscreen: request.start_fullscreen,
        gamecube_memory_card_path: String::new(),
        wii_nand_path: String::new(),
        save_replays: false,
    };
    validate_offline_launch_ticket(&ticket)?;
    Ok(ticket)
}

fn validate_offline_launch_ticket(ticket: &ManagedOfflineLaunchTicketV1) -> Result<(), String> {
    if ticket.schema_version != 1
        || ticket.mode != "offline"
        || ticket.match_id.is_empty()
        || ticket.game.is_empty()
        || ticket.game_path.is_empty()
        || ticket.game_id.is_empty()
        || ticket.status_path.is_empty()
    {
        return Err("The managed offline launch identity is incomplete".into());
    }
    if ticket.aspect_ratio > 5
        || !(1..=12).contains(&ticket.internal_resolution)
        || !matches!(
            ticket.video_backend.as_str(),
            "D3D" | "D3D12" | "Vulkan" | "OGL"
        )
    {
        return Err(
            "The managed offline launch settings are outside their supported ranges".into(),
        );
    }
    if ticket.input_delay_override != 0 {
        return Err("Offline play never adds input delay".into());
    }
    if ticket.save_replays
        || !ticket.gamecube_memory_card_path.is_empty()
        || !ticket.wii_nand_path.is_empty()
        || !ticket.wii_save_data_bin_path.is_empty()
    {
        return Err("Offline play keeps the player's own saves".into());
    }
    if ticket.controller_tag.is_empty() != ticket.controller_profile.is_empty() {
        return Err("The offline controller profile is incomplete".into());
    }
    Ok(())
}

fn game_data_root() -> Result<PathBuf, String> {
    Ok(client_directory()?.join("GameData"))
}

fn game_data_nand_path(game_id: &str, revision: u16) -> Result<PathBuf, String> {
    let path = game_saves::game_directory(&game_data_root()?, game_id, revision).join("NAND");
    fs::create_dir_all(&path).map_err(|error| {
        format!(
            "Could not create the isolated game NAND {}: {error}",
            path.display()
        )
    })?;
    Ok(path)
}

fn bundled_launcher_directory() -> Result<PathBuf, String> {
    bundled_dolphin::launcher_directory()
}

fn game_config_roots() -> Result<GameConfigRoots, String> {
    let mut roots =
        GameConfigRoots::in_directory(&client_directory()?, bundled_launcher_directory().ok());
    if let Some(client) = CLIENT_PATHS.get() {
        roots.bundled = client.bundled_configs.clone();
    }
    // `tauri dev` runs from target/debug, where a hand-copied GameConfigs falls behind the
    // repository. Debug builds read the repository's configs so they always match the source.
    #[cfg(debug_assertions)]
    {
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../game-configs");
        if source.is_dir() {
            roots.bundled = source;
        }
    }
    Ok(roots)
}

fn load_game_configs() -> Result<GameConfigCatalog, String> {
    GameConfigCatalog::load(&game_config_roots()?)
}

/// The file Dolphin boots for a matchmaking game, its identity, and the config that adjusts it.
struct LaunchGame {
    game_path: PathBuf,
    game_id: String,
    revision: u16,
    config: Option<ResolvedGameConfig>,
}

/// Game-list discs (`dolphin:` keys) boot the disc the player selected; every other key boots the
/// launcher of the config that declares it.
fn resolve_launch_game(
    catalog: &GameConfigCatalog,
    game: &str,
    disc_path: &str,
    disc_game_id: &str,
    disc_revision: u16,
) -> Result<LaunchGame, String> {
    if game.starts_with("dolphin:") {
        validate_game_config_identity(disc_game_id)?;
        if disc_path.is_empty() || !Path::new(disc_path).is_file() {
            return Err("The selected game is missing from Dolphin's game list".into());
        }
        return Ok(LaunchGame {
            game_path: PathBuf::from(disc_path),
            game_id: disc_game_id.into(),
            revision: disc_revision,
            config: catalog.by_identity(disc_game_id, disc_revision)?.cloned(),
        });
    }
    let config = catalog
        .by_key(game)?
        .ok_or_else(|| format!("No game config is installed for \"{game}\""))?
        .clone();
    let game_path = config
        .launcher_path
        .clone()
        .ok_or_else(|| format!("The game config for \"{game}\" has no launcher"))?;
    Ok(LaunchGame {
        game_path,
        game_id: config.game_id.clone(),
        revision: config.revision,
        config: Some(config),
    })
}

/// Ticket paths contributed by a game config. Matches and replays share these.
#[derive(Default)]
struct ConfigLaunchPaths {
    gecko_codes_path: String,
    sd_card_path: String,
    base_disc_path: String,
    wii_save_data_bin_path: String,
    replay_game_name: String,
    sd_card_identity: Option<String>,
}

/// A launcher's base disc comes from Dolphin's game list, which identified it by ID. An
/// uncompressed image is checked again here; Dolphin validates compressed formats when it boots.
fn validate_base_disc(path: &Path, accepted_ids: &[String]) -> Result<(), String> {
    if !path.is_file() {
        return Err(format!(
            "This game needs one of these discs in your Dolphin game list: {}",
            accepted_ids.join(", ")
        ));
    }
    let uncompressed = path
        .extension()
        .and_then(|value| value.to_str())
        .is_some_and(|value| {
            value.eq_ignore_ascii_case("iso") || value.eq_ignore_ascii_case("gcm")
        });
    if uncompressed {
        let mut disc_id = [0_u8; 6];
        File::open(path)
            .and_then(|mut file| file.read_exact(&mut disc_id))
            .map_err(|_| "The selected base disc is not a valid disc image".to_string())?;
        let disc_id = String::from_utf8_lossy(&disc_id);
        if !accepted_ids.iter().any(|accepted| *accepted == disc_id) {
            return Err(format!(
                "The selected base disc is {disc_id}, but this game needs one of: {}",
                accepted_ids.join(", ")
            ));
        }
    }
    Ok(())
}

/// Player-selected SD cards are verified against a shared manifest during setup, so peers compare
/// that manifest's digest rather than their own copies.
fn sd_card_identity(config: &ResolvedGameConfig) -> Result<Option<String>, String> {
    Ok(match config.sd_card {
        Some(ResolvedSdCard::UserFile(GameConfigUserFile::ProjectPlusSd)) => {
            Some(project_plus_sd_manifest()?.sha256.to_ascii_lowercase())
        }
        _ => None,
    })
}

fn config_launch_paths(
    config: &ResolvedGameConfig,
    project_plus_sd_path: &str,
    base_disc_path: &str,
    gamecube_memory_card_path: &mut String,
    wii_nand_path: &mut String,
) -> Result<ConfigLaunchPaths, String> {
    let path_string = |path: &PathBuf| path.to_string_lossy().into_owned();
    let mut paths = ConfigLaunchPaths {
        gecko_codes_path: config
            .gecko_codes_path
            .as_ref()
            .map(path_string)
            .unwrap_or_default(),
        replay_game_name: config.replay_folder.clone().unwrap_or_default(),
        ..ConfigLaunchPaths::default()
    };
    match &config.sd_card {
        Some(ResolvedSdCard::File(path)) => paths.sd_card_path = path_string(path),
        Some(ResolvedSdCard::UserFile(GameConfigUserFile::ProjectPlusSd)) => {
            validate_project_plus_sd_path(Path::new(project_plus_sd_path))?;
            paths.sd_card_path = project_plus_sd_path.into();
        }
        None => {}
    }
    paths.sd_card_identity = sd_card_identity(config)?;
    if !config.base_disc.is_empty() {
        validate_base_disc(Path::new(base_disc_path), &config.base_disc)?;
        paths.base_disc_path = base_disc_path.into();
    }
    if let Some(path) = &config.wii_save_data_bin_path {
        paths.wii_save_data_bin_path = path_string(path);
    }
    // Other games play online from their save's fixed online copy; see `apply_online_game_save`.
    if config.category != game_config::GameConfigType::BrawlMod {
        return Ok(paths);
    }
    if let Some(path) = &config.gamecube_memory_card_path {
        *gamecube_memory_card_path = path_string(path);
        wii_nand_path.clear();
    }
    if let Some(path) = &config.wii_nand_path {
        *wii_nand_path = path_string(path);
        gamecube_memory_card_path.clear();
    }
    if config.wii_save_data_bin_path.is_some() {
        *wii_nand_path = path_string(&game_data_nand_path(&config.game_id, config.revision)?);
        gamecube_memory_card_path.clear();
    }
    // A launcher without its own save would otherwise play from the player's NAND, whose save the
    // offline launchers create and change. An empty isolated NAND makes Dolphin use its bundled
    // deterministic save on every peer instead.
    if config.launcher_path.is_some()
        && config.gamecube_memory_card_path.is_none()
        && config.wii_nand_path.is_none()
        && config.wii_save_data_bin_path.is_none()
    {
        *wii_nand_path = path_string(&game_data_nand_path(&config.game_id, config.revision)?);
        gamecube_memory_card_path.clear();
    }
    Ok(paths)
}

/// Online matches and their replays never play a non-Brawl game from Dolphin's own save folder,
/// which offline play changes. They use the fixed online copy of the config's save, or a blank
/// save. `platform` is the disc's Dolphin platform. Brawl mods keep their config's paths.
fn apply_online_game_save(
    launch: &LaunchGame,
    platform: u8,
    gamecube_memory_card_path: &mut String,
    wii_nand_path: &mut String,
) -> Result<(), String> {
    let config = launch.config.as_ref();
    if config.is_some_and(|config| config.category == game_config::GameConfigType::BrawlMod) {
        return Ok(());
    }
    let save = game_saves::online_save(
        &game_data_root()?,
        &launch.game_id,
        launch.revision,
        config,
        platform,
    )?;
    *gamecube_memory_card_path = save.gamecube_memory_card_path;
    *wii_nand_path = save.wii_nand_path;
    Ok(())
}

/// Runs the bundled Dolphin to replace one game's save in its own user folder.
fn dolphin_import_save(request: &game_saves::ImportRequest) -> Result<(), String> {
    let output_path = std::env::temp_dir().join(format!(
        "brawlback-import-save-{}-{}.json",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |time| time.as_nanos())
    ));
    let kind = match request.kind {
        game_config::GameConfigSaveType::GamecubeMemoryCard => "gamecube_memory_card",
        game_config::GameConfigSaveType::WiiNand => "wii_nand",
        game_config::GameConfigSaveType::WiiDataBin => "wii_data_bin",
    };
    let status = bundled_dolphin::command(&bundled_dolphin_path()?)?
        .arg("--brawlback-import-save")
        .arg(request.source)
        .arg("--brawlback-import-save-type")
        .arg(kind)
        .arg("--brawlback-import-game-id")
        .arg(request.game_id)
        .arg("--brawlback-import-backup")
        .arg(request.backup_directory)
        .arg("--brawlback-import-save-output")
        .arg(&output_path)
        .status()
        .map_err(|error| format!("Could not start Dolphin to import the save: {error}"))?;
    let result = fs::read(&output_path);
    let _ = fs::remove_file(&output_path);

    #[derive(Deserialize)]
    struct ImportSaveResult {
        error: Option<String>,
    }
    let result: Option<ImportSaveResult> = result
        .ok()
        .and_then(|encoded| serde_json::from_slice(&encoded).ok());
    match result {
        Some(ImportSaveResult { error: None }) if status.success() => Ok(()),
        Some(ImportSaveResult {
            error: Some(error),
        }) => Err(format!("Could not import the save into Dolphin: {error}")),
        _ => Err(format!(
            "Dolphin could not import the save (exit code {})",
            status
                .code()
                .map_or_else(|| "unknown".into(), |code| code.to_string())
        )),
    }
}

/// Seeds the save of the config a launch uses into Dolphin's folder, if it changed.
fn seed_launch_game_save(launch: &LaunchGame) -> Result<(), String> {
    match &launch.config {
        Some(config) => {
            game_saves::seed(&game_data_root()?, config, &dolphin_import_save).map(|_| ())
        }
        None => Ok(()),
    }
}

/// Seeds every non-Brawl config whose save changed. One config's failure does not stop the rest.
fn seed_all_game_saves() -> Result<(), String> {
    let root = game_data_root()?;
    let errors: Vec<String> = load_game_configs()?
        .entries
        .iter()
        .filter_map(|entry| entry.resolved.as_ref().ok().map(|config| (entry, config)))
        .filter_map(|(entry, config)| {
            game_saves::seed(&root, config, &dolphin_import_save)
                .err()
                .map(|error| format!("{}: {error}", entry.label()))
        })
        .collect();
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("\n"))
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct MatchSessionConfig {
    frame_boundary: u8,
}

#[tauri::command]
fn resolve_match_session_config(
    game: String,
    custom_game_id: String,
    custom_game_revision: u16,
) -> Result<MatchSessionConfig, String> {
    let catalog = load_game_configs()?;
    let config = catalog.for_game(&game, &custom_game_id, custom_game_revision)?;
    if config.is_none() && !game.starts_with("dolphin:") {
        return Err(format!("No game config is installed for \"{game}\""));
    }
    Ok(MatchSessionConfig {
        frame_boundary: config
            .and_then(|config| config.frame_boundary)
            .unwrap_or(DEFAULT_FRAME_BOUNDARY),
    })
}

#[tauri::command]
async fn list_game_configs() -> Result<GameConfigCatalogView, String> {
    tauri::async_runtime::spawn_blocking(|| {
        let roots = game_config_roots()?;
        Ok(GameConfigCatalog::load(&roots)?.view(&roots))
    })
    .await
    .map_err(|error| format!("Game-config listing failed: {error}"))?
}

#[tauri::command]
async fn read_game_config(
    source: GameConfigSource,
    folder: String,
) -> Result<GameConfigDocument, String> {
    tauri::async_runtime::spawn_blocking(move || {
        game_config::read_document(&game_config_roots()?, source, &folder)
    })
    .await
    .map_err(|error| format!("Game-config read failed: {error}"))?
}

fn dolphin_is_running(process_state: &DolphinProcessState) -> bool {
    process_state
        .0
        .lock()
        .map_or(true, |active| active.is_some())
}

/// A save imported with a config is seeded into Dolphin's folder right away. While Dolphin runs it
/// is left for the next launch, which seeds it before Dolphin starts.
fn seed_after_config_change(dolphin_running: bool) -> Result<(), String> {
    if dolphin_running {
        return Ok(());
    }
    seed_all_game_saves().map_err(|error| {
        format!("The config was saved, but its save could not be imported into Dolphin.\n{error}")
    })
}

#[tauri::command]
async fn save_game_config(
    process_state: State<'_, DolphinProcessState>,
    request: SaveGameConfigRequest,
) -> Result<String, String> {
    let dolphin_running = dolphin_is_running(&process_state);
    tauri::async_runtime::spawn_blocking(move || {
        let folder = game_config::save_user_config(&game_config_roots()?, &request)?;
        seed_after_config_change(dolphin_running)?;
        Ok(folder)
    })
    .await
    .map_err(|error| format!("Game-config save failed: {error}"))?
}

#[tauri::command]
async fn delete_game_config(folder: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        game_config::delete_user_config(&game_config_roots()?, &folder)
    })
    .await
    .map_err(|error| format!("Game-config deletion failed: {error}"))?
}

#[tauri::command]
async fn import_game_config(
    process_state: State<'_, DolphinProcessState>,
    path: String,
) -> Result<String, String> {
    let dolphin_running = dolphin_is_running(&process_state);
    tauri::async_runtime::spawn_blocking(move || {
        let folder = game_config::import_user_config(&game_config_roots()?, Path::new(path.trim()))?;
        seed_after_config_change(dolphin_running)?;
        Ok(folder)
    })
    .await
    .map_err(|error| format!("Game-config import failed: {error}"))?
}

/// Set by `cancel_game_config_export` and checked as a zipped export copies its files.
static GAME_CONFIG_EXPORT_CANCELLED: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Serialize)]
struct GameConfigExportProgress {
    written: u64,
    total: u64,
}

#[tauri::command]
async fn export_game_config(
    app: tauri::AppHandle,
    folder: String,
    destination: String,
    with_files: bool,
) -> Result<(), String> {
    GAME_CONFIG_EXPORT_CANCELLED.store(false, Ordering::SeqCst);
    tauri::async_runtime::spawn_blocking(move || {
        let mut destination = PathBuf::from(destination.trim());
        let extension = if with_files { "zip" } else { "json" };
        if !destination
            .extension()
            .is_some_and(|value| value.eq_ignore_ascii_case(extension))
        {
            destination.as_mut_os_string().push(format!(".{extension}"));
        }
        let roots = game_config_roots()?;
        if with_files {
            let mut last_progress = Instant::now();
            game_config::export_user_config_zip(
                &roots,
                &folder,
                &destination,
                &mut |written, total| {
                    if last_progress.elapsed() >= Duration::from_millis(50) || written == total {
                        let _ = app.emit(
                            "game-config-export-progress",
                            GameConfigExportProgress { written, total },
                        );
                        last_progress = Instant::now();
                    }
                },
                &|| GAME_CONFIG_EXPORT_CANCELLED.load(Ordering::SeqCst),
            )
        } else {
            game_config::export_user_config(&roots, &folder, &destination)
        }
    })
    .await
    .map_err(|error| format!("Game-config export failed: {error}"))?
}

/// Stops a zipped export in progress; it fails with "Export cancelled" and removes its partial zip.
#[tauri::command]
fn cancel_game_config_export() {
    GAME_CONFIG_EXPORT_CANCELLED.store(true, Ordering::SeqCst);
}

#[tauri::command]
async fn search_game_titles(
    query: String,
    page: usize,
    preferred: Vec<String>,
) -> Result<GameTitlePage, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let cache_path = client_directory()?
            .join(game_titles::CACHE_DIRECTORY)
            .join(game_titles::CACHE_FILE);
        game_titles::search_cached(&cache_path, &query, page, &preferred)
    })
    .await
    .map_err(|error| format!("Game title search failed: {error}"))?
}

const FILE_HASH_CACHE_NAME: &str = "brawlback-file-hashes.json";
static FILE_HASH_CACHE_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

/// A digest the cache remembers per file.
#[derive(Clone, Copy)]
enum FileDigest {
    /// SHA-256 of the file's bytes, for launchers and SD cards.
    Sha256,
    /// MD5 of a disc image as Dolphin's Verify tab computes it, which Redump lists.
    DiscMd5,
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct CachedFileHash {
    size: u64,
    modified_ns: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    disc_md5: Option<String>,
}

impl CachedFileHash {
    fn digest(&mut self, kind: FileDigest) -> &mut Option<String> {
        match kind {
            FileDigest::Sha256 => &mut self.sha256,
            FileDigest::DiscMd5 => &mut self.disc_md5,
        }
    }
}

type FileHashCache = std::collections::BTreeMap<String, CachedFileHash>;

fn file_hash_cache_path() -> Result<PathBuf, String> {
    Ok(client_directory()?.join(FILE_HASH_CACHE_NAME))
}

fn hex_digest(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn decode_hex_digest(value: &str, bytes: usize) -> Result<Vec<u8>, String> {
    if value.len() != bytes * 2 || !value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(format!("Invalid {}-byte digest: {value}", bytes));
    }
    (0..value.len())
        .step_by(2)
        .map(|index| {
            u8::from_str_radix(&value[index..index + 2], 16).map_err(|error| error.to_string())
        })
        .collect()
}

fn sha256_file(path: &Path, salt: &[u8]) -> Result<[u8; 32], String> {
    let mut file =
        File::open(path).map_err(|error| format!("Could not hash {}: {error}", path.display()))?;
    let mut hasher = Sha256::new();
    hasher.update(salt);
    let mut buffer = vec![0_u8; 1024 * 1024];
    loop {
        let read = file
            .read(&mut buffer)
            .map_err(|error| format!("Could not hash {}: {error}", path.display()))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hasher.finalize().into())
}

/// Size and modification time identify an unchanged file without rereading it. A zero timestamp
/// means the platform could not report one, so that file is never served from the cache.
fn file_hash_stamp(path: &Path) -> Result<(u64, u64), String> {
    let metadata = fs::metadata(path)
        .map_err(|error| format!("Could not read {}: {error}", path.display()))?;
    let modified_ns = metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |value| value.as_nanos() as u64);
    Ok((metadata.len(), modified_ns))
}

/// Disc images and SD cards are gigabytes, so their digests persist across client restarts.
fn cached_file_digest(
    cache_path: &Path,
    path: &Path,
    kind: FileDigest,
    compute: impl FnOnce(&Path) -> Result<String, String>,
) -> Result<String, String> {
    let path = path
        .canonicalize()
        .map_err(|error| format!("Could not open {}: {error}", path.display()))?;
    let key = path.to_string_lossy().into_owned();
    let (size, modified_ns) = file_hash_stamp(&path)?;
    let lock = FILE_HASH_CACHE_LOCK.get_or_init(|| Mutex::new(()));
    let read_cache = || -> FileHashCache {
        fs::read(cache_path)
            .ok()
            .and_then(|encoded| serde_json::from_slice(&encoded).ok())
            .unwrap_or_default()
    };
    let unchanged =
        |cached: &CachedFileHash| cached.size == size && cached.modified_ns == modified_ns;
    if modified_ns != 0 {
        let _guard = lock
            .lock()
            .map_err(|_| "The file hash cache is unavailable".to_string())?;
        if let Some(mut cached) = read_cache().remove(&key).filter(unchanged) {
            if let Some(digest) = cached.digest(kind).take() {
                return Ok(digest);
            }
        }
    }

    let digest = compute(&path)?;
    // A file rewritten while it was being read has no trustworthy digest to remember.
    if modified_ns != 0 && file_hash_stamp(&path)? == (size, modified_ns) {
        let _guard = lock
            .lock()
            .map_err(|_| "The file hash cache is unavailable".to_string())?;
        let mut cache = read_cache();
        cache.retain(|cached_path, _| Path::new(cached_path).is_file());
        let mut entry = cache
            .remove(&key)
            .filter(unchanged)
            .unwrap_or(CachedFileHash {
                size,
                modified_ns,
                ..CachedFileHash::default()
            });
        *entry.digest(kind) = Some(digest.clone());
        cache.insert(key, entry);
        if let Ok(encoded) = serde_json::to_vec_pretty(&cache) {
            if let Err(error) = write_file_atomic(cache_path, &encoded) {
                append_client_log("hash", &format!("could not save file hash cache: {error}"));
            }
        }
    }
    Ok(digest)
}

fn cached_file_sha256(cache_path: &Path, path: &Path) -> Result<String, String> {
    cached_file_digest(cache_path, path, FileDigest::Sha256, |path| {
        Ok(hex_digest(&sha256_file(path, &[])?))
    })
}

fn is_launcher_file(path: &Path) -> bool {
    path.extension()
        .and_then(|value| value.to_str())
        .is_some_and(|value| value.eq_ignore_ascii_case("dol") || value.eq_ignore_ascii_case("elf"))
}

/// A launcher only loads code from its SD card, so the SD card's digest is prepended as a salt;
/// the same launcher with a different SD card is a different game.
fn launcher_digest(
    cache_path: &Path,
    launcher_path: &Path,
    sd_card_path: Option<&Path>,
) -> Result<Vec<u8>, String> {
    let salt = match sd_card_path {
        Some(sd_card_path) => {
            decode_hex_digest(&cached_file_sha256(cache_path, sd_card_path)?, 32)?
        }
        None => Vec::new(),
    };
    Ok(sha256_file(launcher_path, &salt)?.to_vec())
}

/// Hashes a disc image with Dolphin's own verifier. Dolphin hashes the raw disc its blob reader
/// reconstructs, so an ISO and a lossless RVZ, WIA, GCZ, or CISO of one dump give the MD5 that
/// Redump lists for it. Reading a dual-layer disc takes a while, so the result is cached.
fn dolphin_disc_md5(disc_path: &Path) -> Result<String, String> {
    let output_path = std::env::temp_dir().join(format!(
        "brawlback-disc-hash-{}-{}.json",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |time| time.as_nanos())
    ));
    let status = bundled_dolphin::command(&bundled_dolphin_path()?)?
        .arg("--brawlback-disc-hash")
        .arg(disc_path)
        .arg("--brawlback-disc-hash-output")
        .arg(&output_path)
        .status()
        .map_err(|error| format!("Could not start Dolphin to hash the disc: {error}"))?;
    let result = fs::read(&output_path);
    let _ = fs::remove_file(&output_path);

    #[derive(Deserialize)]
    struct DiscHashResult {
        md5: Option<String>,
        error: Option<String>,
    }
    let result: Option<DiscHashResult> = result
        .ok()
        .and_then(|encoded| serde_json::from_slice(&encoded).ok());
    match result {
        Some(DiscHashResult { md5: Some(md5), .. })
            if status.success() && game_config::is_disc_hash(&md5) =>
        {
            Ok(md5)
        }
        Some(DiscHashResult {
            error: Some(error), ..
        }) => Err(format!("Could not hash {}: {error}", disc_path.display())),
        _ => Err(format!(
            "Dolphin could not hash {} (exit code {})",
            disc_path.display(),
            status
                .code()
                .map_or_else(|| "unknown".into(), |code| code.to_string())
        )),
    }
}

/// Matchmaking identity of one disc (or no disc) with an optional launcher in front of it.
fn combined_game_hash(launcher: Option<&[u8]>, disc_md5: Option<&[u8]>) -> String {
    let mut hasher = Sha256::new();
    hasher.update(launcher.unwrap_or_default());
    hasher.update(disc_md5.unwrap_or_default());
    hex_digest(&hasher.finalize())
}

#[derive(Debug)]
struct LaunchedGameFiles {
    game_path: PathBuf,
    sd_card_path: Option<PathBuf>,
    base_disc_path: Option<PathBuf>,
    known_good_hashes: Vec<String>,
}

/// Mirrors the boot selection in Dolphin's managed launch: the file it starts, the SD card it
/// mounts, and the base disc a launcher chain-loads, resolved from the game configs as a launch
/// resolves them.
fn launched_game_files(
    catalog: &GameConfigCatalog,
    game: &str,
    project_plus_sd_path: &str,
    base_disc_path: &str,
    custom_game_path: &str,
    custom_game_id: &str,
    custom_game_revision: u16,
) -> Result<LaunchedGameFiles, String> {
    let launch = resolve_launch_game(
        catalog,
        game,
        custom_game_path,
        custom_game_id,
        custom_game_revision,
    )?;
    let sd_card = match launch
        .config
        .as_ref()
        .and_then(|config| config.sd_card.as_ref())
    {
        Some(ResolvedSdCard::File(path)) => Some(path.clone()),
        Some(ResolvedSdCard::UserFile(GameConfigUserFile::ProjectPlusSd)) => {
            let path = PathBuf::from(project_plus_sd_path);
            validate_project_plus_sd_path(&path)?;
            Some(path)
        }
        None => None,
    };
    let base_disc = match launch.config.as_ref() {
        Some(config) if !config.base_disc.is_empty() => {
            let path = PathBuf::from(base_disc_path);
            if base_disc_path.is_empty() || !path.is_file() {
                return Err(format!(
                    "Add one of these discs to Dolphin's game list: {}",
                    config.base_disc.join(", ")
                ));
            }
            // The complete ISO was verified when the player selected it. Matchmaking only checks
            // its cheap disc identity here; launcher compatibility fingerprints the launcher and
            // SD card without rereading the multi-gigabyte base ISO.
            let disc_id = validated_brawl_disc_id(&path)?;
            if !config.base_disc.contains(&disc_id) {
                return Err(format!(
                    "The selected Brawl ISO is {disc_id}, but {} requires one of: {}",
                    config.name.as_deref().unwrap_or(&config.game_id),
                    config.base_disc.join(", ")
                ));
            }
            Some(path)
        }
        _ => None,
    };
    Ok(LaunchedGameFiles {
        game_path: launch.game_path,
        sd_card_path: sd_card,
        base_disc_path: base_disc,
        known_good_hashes: launch
            .config
            .map(|config| config.known_good_hashes)
            .unwrap_or_default(),
    })
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
struct GameHashes {
    game_hash: String,
    /// Alternate hashes accepted for directly booted discs. Launcher-based Brawl mods deliberately
    /// leave this empty because their validated base-disc dump is not part of queue compatibility.
    accepted_game_hashes: Vec<String>,
}

/// The queue's view of a game. A directly booted disc uses its Dolphin MD5. A launcher-based
/// Brawl mod uses only the launcher plus SD digest: the base Brawl ISO is validated locally, but
/// different valid Brawl dumps must not split players into separate matchmaking pools.
fn game_hashes(
    cache_path: &Path,
    files: &LaunchedGameFiles,
    disc_md5: impl Fn(&Path) -> Result<String, String>,
) -> Result<GameHashes, String> {
    let (launcher, disc_path) = if is_launcher_file(&files.game_path) {
        (
            Some(launcher_digest(
                cache_path,
                &files.game_path,
                files.sd_card_path.as_deref(),
            )?),
            None,
        )
    } else {
        (None, Some(files.game_path.as_path()))
    };
    let Some(disc_path) = disc_path else {
        return Ok(GameHashes {
            game_hash: combined_game_hash(launcher.as_deref(), None),
            accepted_game_hashes: Vec::new(),
        });
    };
    let disc = decode_hex_digest(
        &cached_file_digest(cache_path, disc_path, FileDigest::DiscMd5, disc_md5)?,
        16,
    )?;
    let accepted_game_hashes = files
        .known_good_hashes
        .iter()
        .map(|hash| {
            Ok(combined_game_hash(
                launcher.as_deref(),
                Some(&decode_hex_digest(hash, 16)?),
            ))
        })
        .collect::<Result<_, String>>()?;
    Ok(GameHashes {
        game_hash: combined_game_hash(launcher.as_deref(), Some(&disc)),
        accepted_game_hashes,
    })
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
async fn resolve_game_hash(
    game: String,
    project_plus_sd_path: String,
    base_disc_path: String,
    custom_game_path: String,
    custom_game_id: String,
    custom_game_revision: u16,
) -> Result<GameHashes, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let files = launched_game_files(
            &load_game_configs()?,
            &game,
            &project_plus_sd_path,
            &base_disc_path,
            &custom_game_path,
            &custom_game_id,
            custom_game_revision,
        )?;
        game_hashes(&file_hash_cache_path()?, &files, dolphin_disc_md5)
    })
    .await
    .map_err(|error| format!("Game file hashing failed: {error}"))?
}

/// The disc MD5 Dolphin's Verify tab shows for `path`, for adding to a config's known-good list.
#[tauri::command]
async fn hash_disc(path: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        cached_file_digest(
            &file_hash_cache_path()?,
            Path::new(&path),
            FileDigest::DiscMd5,
            dolphin_disc_md5,
        )
    })
    .await
    .map_err(|error| format!("Disc hashing failed: {error}"))?
}

#[cfg(test)]
mod game_hash_tests {
    use super::*;

    #[test]
    fn brawl_sd_manifest_matches_its_pinned_vbrawl_release() {
        // brawl-sd.json says which vBrawl release players get their SD card from. We ask GitHub
        // for that exact release and make sure the size and SHA-256 we check imports against are
        // the ones it actually publishes. This needs internet, which CI always has.
        let manifest = brawl_sd_manifest().expect("Brawl SD manifest");
        // I don't want this to live in some random folder we need to update, but want a fix for now.
        // This should ideally live in the gameconfig, as it isn't brawl-specific
        let raw: serde_json::Value =
            serde_json::from_str(include_str!("../resources/brawl-sd.json")).unwrap();
        let release = raw["release"].as_str().expect("brawl-sd.json needs a release link");
        let file = raw["file"].as_str().expect("brawl-sd.json needs the SD card's file name");
        let (repository, tag) = release
            .strip_prefix("https://github.com/")
            .and_then(|rest| rest.split_once("/releases/tag/"))
            .expect("the release link should look like https://github.com/owner/repo/releases/tag/v1");

        let client = reqwest::blocking::Client::builder()
            .timeout(std::time::Duration::from_secs(30))
            .user_agent(concat!("Brawlback/", env!("CARGO_PKG_VERSION")))
            .build()
            .unwrap();
        let mut request = client
            .get(format!("https://api.github.com/repos/{repository}/releases/tags/{tag}"))
            .header("Accept", "application/vnd.github+json");
        // A token isn't needed for a public repo, but it keeps CI clear of the anonymous rate limit.
        if let Ok(token) = std::env::var("GH_TOKEN").or_else(|_| std::env::var("GITHUB_TOKEN")) {
            request = request.bearer_auth(token);
        }
        let published: serde_json::Value = request
            .send()
            .and_then(reqwest::blocking::Response::error_for_status)
            .and_then(reqwest::blocking::Response::json)
            .unwrap_or_else(|error| panic!("couldn't read the {repository} {tag} release: {error}"));

        let asset = published["assets"]
            .as_array()
            .and_then(|assets| assets.iter().find(|asset| asset["name"] == file))
            .unwrap_or_else(|| panic!("the {tag} release has no {file}"));
        assert_eq!(
            asset["size"].as_u64(),
            Some(manifest.size_bytes),
            "{file} in {tag} is a different size than brawl-sd.json says"
        );
        assert_eq!(
            asset["digest"].as_str(),
            Some(format!("sha256:{}", manifest.sha256).as_str()),
            "{file} in {tag} has a different SHA-256 than brawl-sd.json says"
        );
    }

    #[test]
    fn brawl_sd_manifest_is_well_formed() {
        let manifest = brawl_sd_manifest().expect("Brawl SD manifest");
        assert!(manifest.size_bytes > 0);
        assert_eq!(manifest.sha256.len(), 64);
        assert!(manifest.sha256.bytes().all(|byte| byte.is_ascii_hexdigit()));
        assert!(expected_sd_card("brawl").is_ok());
        assert!(expected_sd_card("project-plus").is_err());

        // A file that isn't the right size gets turned away before we bother hashing it.
        let root = test_root("brawl-sd");
        let wrong = root.join("vBrawl_V4.raw");
        fs::write(&wrong, b"not an SD card").unwrap();
        let error = check_sd_card_matches(&wrong, &manifest).unwrap_err();
        assert!(error.contains("unexpected file size"), "{error}");
        fs::remove_dir_all(root).expect("remove fixture");
    }

    fn test_root(name: &str) -> PathBuf {
        let root =
            std::env::temp_dir().join(format!("brawlback-game-hash-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("create hash fixture");
        root
    }

    /// Stands in for Dolphin: a disc's "MD5" is its first 16 bytes, repeated as needed.
    fn fake_disc_md5(path: &Path) -> Result<String, String> {
        let bytes = fs::read(path).map_err(|error| error.to_string())?;
        Ok(hex_digest(
            &bytes.iter().copied().cycle().take(16).collect::<Vec<_>>(),
        ))
    }

    fn known_good_brawl_hash(index: usize) -> String {
        brawl_known_good_md5s().expect("bundled Brawl ISO allowlist")[index].clone()
    }

    fn files(game: &Path, sd: Option<&Path>, disc: Option<&Path>) -> LaunchedGameFiles {
        LaunchedGameFiles {
            game_path: game.to_path_buf(),
            sd_card_path: sd.map(Path::to_path_buf),
            base_disc_path: disc.map(Path::to_path_buf),
            known_good_hashes: Vec::new(),
        }
    }

    #[test]
    fn setup_accepts_only_known_good_brawl_isos() {
        let root = test_root("brawl-setup-validation");
        for disc_id in [b"RSBE01", b"RSBP01", b"RSBJ01", b"RSBK01"] {
            let iso = root.join(format!("{}.iso", String::from_utf8_lossy(disc_id)));
            fs::write(&iso, disc_id).expect("write Brawl ISO fixture");
            assert_eq!(
                PathBuf::from(
                    validate_setup_file_with_brawl_validator(
                        "brawl",
                        &iso.to_string_lossy(),
                        |path| validate_brawl_iso_with(path, |_| Ok(known_good_brawl_hash(0))),
                    )
                    .expect("accept known-good Brawl ISO")
                ),
                iso
            );
        }

        let unknown_dump = root.join("unknown-brawl.iso");
        fs::write(&unknown_dump, b"RSBE01 unknown Brawl dump")
            .expect("write unknown Brawl fixture");
        let unknown_hash = "5c418285fc4498ccb1f05b8bfa9c7216";
        let error = validate_setup_file_with_brawl_validator(
            "brawl",
            &unknown_dump.to_string_lossy(),
            |path| validate_brawl_iso_with(path, |_| Ok(unknown_hash.into())),
        )
        .expect_err("reject a Brawl ID with an unknown disc hash");
        assert!(error.contains("not a verified known-good dump"));
        assert!(error.contains(unknown_hash));

        let other_game = root.join("other.iso");
        fs::write(&other_game, b"GALE01").expect("write non-Brawl fixture");
        assert!(validate_setup_file_with_brawl_validator(
            "brawl",
            &other_game.to_string_lossy(),
            |path| validate_brawl_iso_with(path, |_| panic!("must reject before hashing")),
        )
        .unwrap_err()
        .contains("not Super Smash Bros. Brawl"));

        let compressed = root.join("brawl.rvz");
        fs::write(&compressed, b"RSBE01").expect("write compressed fixture");
        assert!(validate_setup_file_with_brawl_validator(
            "brawl",
            &compressed.to_string_lossy(),
            |path| validate_brawl_iso_with(path, |_| panic!("must reject before hashing")),
        )
        .unwrap_err()
        .contains("uncompressed"));
        fs::remove_dir_all(root).expect("remove setup validation fixture");
    }

    #[test]
    fn bundled_brawl_configs_use_the_setup_allowlist() {
        let allowlist = brawl_known_good_md5s().expect("bundled Brawl ISO allowlist");
        for encoded in [
            include_str!("../../game-configs/project-plus/game.json"),
            include_str!("../../game-configs/vbrawl/game.json"),
        ] {
            let manifest: game_config::GameConfigManifest =
                serde_json::from_str(encoded).expect("parse bundled Brawl config");
            assert_eq!(manifest.known_good_hashes, allowlist);
        }
    }

    #[test]
    fn discs_hash_as_dolphin_verifies_them_and_ignore_the_sd_card() {
        let root = test_root("disc");
        let cache = root.join("cache.json");
        let iso = root.join("game.iso");
        let sd = root.join("sd.raw");
        fs::write(&iso, b"disc image").expect("write disc");
        fs::write(&sd, b"sd card").expect("write SD");

        let disc_md5 = decode_hex_digest(&fake_disc_md5(&iso).unwrap(), 16).unwrap();
        let expected = format!("{:x}", Sha256::digest(&disc_md5));
        let hashes = game_hashes(&cache, &files(&iso, None, None), fake_disc_md5).unwrap();
        assert_eq!(hashes.game_hash, expected);
        assert!(hashes.accepted_game_hashes.is_empty());
        let with_sd = game_hashes(&cache, &files(&iso, Some(&sd), None), fake_disc_md5).unwrap();
        assert_eq!(with_sd.game_hash, expected);
        fs::remove_dir_all(root).expect("remove hash fixture");
    }

    #[test]
    fn launchers_are_salted_with_the_sd_card_but_not_their_validated_base_disc() {
        let root = test_root("launcher");
        let cache = root.join("cache.json");
        let launcher = root.join("Launcher.DOL");
        let first_sd = root.join("first.raw");
        let second_sd = root.join("second.raw");
        let first_disc = root.join("first.iso");
        let second_disc = root.join("second.rvz");
        fs::write(&launcher, b"launcher code").expect("write launcher");
        fs::write(&first_sd, b"first sd").expect("write first SD");
        fs::write(&second_sd, b"second sd").expect("write second SD");
        fs::write(&first_disc, b"first disc").expect("write first disc");
        fs::write(&second_disc, b"second disc").expect("write second disc");

        let mut salted = Sha256::digest(b"first sd").to_vec();
        salted.extend_from_slice(b"launcher code");
        let launcher_only = Sha256::digest(&salted).to_vec();
        let hash = |sd: &Path, disc: Option<&Path>| {
            game_hashes(&cache, &files(&launcher, Some(sd), disc), fake_disc_md5)
                .unwrap()
                .game_hash
        };
        assert_eq!(
            hash(&first_sd, None),
            format!("{:x}", Sha256::digest(&launcher_only))
        );
        assert_eq!(
            hash(&first_sd, Some(&first_disc)),
            format!("{:x}", Sha256::digest(&launcher_only))
        );
        assert_ne!(
            hash(&first_sd, Some(&first_disc)),
            hash(&second_sd, Some(&first_disc))
        );
        assert_eq!(
            hash(&first_sd, Some(&first_disc)),
            hash(&first_sd, Some(&second_disc))
        );
        fs::remove_dir_all(root).expect("remove hash fixture");
    }

    #[test]
    fn any_known_good_brawl_iso_matches_for_the_same_launcher_and_sd() {
        let root = test_root("launcher-base-disc-independence");
        let cache = root.join("cache.json");
        let launcher = root.join("Launcher.dol");
        let sd = root.join("sd.raw");
        let first_disc = root.join("first.iso");
        let second_disc = root.join("second.iso");
        fs::write(&launcher, b"shared launcher").expect("write launcher");
        fs::write(&sd, b"shared sd").expect("write SD");
        fs::write(&first_disc, b"RSBE01 first valid Brawl dump").expect("write first disc");
        fs::write(&second_disc, b"RSBE01 completely different valid Brawl dump")
            .expect("write second disc");

        // This is the same ID + known-good-hash validation performed before resolving a
        // Brawl-mod queue hash. Different approved revisions remain in one matchmaking pool.
        assert_eq!(
            validate_brawl_iso_with(&first_disc, |_| Ok(known_good_brawl_hash(0))).unwrap(),
            "RSBE01"
        );
        assert_eq!(
            validate_brawl_iso_with(&second_disc, |_| Ok(known_good_brawl_hash(3))).unwrap(),
            "RSBE01"
        );

        let hash_for = |disc: &Path| {
            game_hashes(&cache, &files(&launcher, Some(&sd), Some(disc)), |_| {
                panic!("a launcher-based queue hash must never read or hash the validated base ISO")
            })
            .expect("resolve launcher matchmaking hash")
        };
        let first = hash_for(&first_disc);
        let second = hash_for(&second_disc);
        assert_eq!(first.game_hash, second.game_hash);
        assert!(first.accepted_game_hashes.is_empty());
        assert!(second.accepted_game_hashes.is_empty());

        fs::remove_dir_all(root).expect("remove hash fixture");
    }

    #[test]
    fn known_good_discs_list_the_setups_a_player_accepts() {
        let root = test_root("known-good");
        let cache = root.join("cache.json");
        let rev1 = root.join("rev1.iso");
        let rev2 = root.join("rev2.rvz");
        fs::write(&rev1, b"revision one disc").expect("write first disc");
        fs::write(&rev2, b"revision two disc").expect("write second disc");
        let known_good = vec![fake_disc_md5(&rev1).unwrap(), fake_disc_md5(&rev2).unwrap()];

        let player = |disc: &Path| {
            let mut files = files(disc, None, None);
            files.known_good_hashes = known_good.clone();
            game_hashes(&cache, &files, fake_disc_md5).unwrap()
        };
        let (first, second) = (player(&rev1), player(&rev2));
        assert_ne!(first.game_hash, second.game_hash);
        // Each player's accepted list holds the other's game hash, as the server requires.
        assert!(first.accepted_game_hashes.contains(&second.game_hash));
        assert!(second.accepted_game_hashes.contains(&first.game_hash));
        assert_eq!(first.accepted_game_hashes, second.accepted_game_hashes);
        fs::remove_dir_all(root).expect("remove hash fixture");
    }

    #[test]
    fn hashed_files_follow_the_game_configs() {
        let root = test_root("configs");
        let roots = GameConfigRoots::in_directory(&root, Some(root.join("Launcher")));
        fs::create_dir_all(root.join("Launcher")).expect("create launcher folder");
        fs::write(
            root.join("Launcher").join("vBrawl Netplay Launcher.dol"),
            b"vbrawl",
        )
        .expect("write vBrawl launcher");
        fs::write(
            root.join("Launcher").join("Project+ Netplay Launcher.dol"),
            b"p+",
        )
        .expect("write Project+ launcher");
        let brawl = roots.bundled.join("brawl");
        fs::create_dir_all(&brawl).expect("create Brawl config");
        fs::write(brawl.join("vBrawl.raw"), b"vbrawl sd").expect("write vBrawl SD");
        fs::write(
            brawl.join("game.json"),
            serde_json::to_vec(&serde_json::json!({
                "schema_version": 2, "type": "brawl_mod", "key": "brawl",
                "game_id": "ID-vBrawl Netplay Launcher", "revision": 0,
                "launcher": { "bundled": "vBrawl Netplay Launcher.dol" }, "sd_card": "vBrawl.raw",
                "base_disc": ["RSBE01"], "known_good_hashes": ["ab".repeat(16)]
            }))
            .unwrap(),
        )
        .expect("write Brawl config");
        let project_plus = roots.bundled.join("project-plus");
        fs::create_dir_all(&project_plus).expect("create Project+ config");
        fs::write(
            project_plus.join("game.json"),
            serde_json::to_vec(&serde_json::json!({
                "schema_version": 2, "type": "brawl_mod", "key": "project-plus",
                "game_id": "ID-Project+ Netplay Launcher", "revision": 0,
                "launcher": { "bundled": "Project+ Netplay Launcher.dol" },
                "sd_card": { "user_file": "project_plus_sd" }
            }))
            .unwrap(),
        )
        .expect("write Project+ config");
        let player_sd = root.join("Project+ SD.raw");
        fs::write(&player_sd, b"player sd").expect("write player SD");
        let brawl_disc = root.join("brawl.iso");
        fs::write(&brawl_disc, b"RSBE01").expect("write Brawl disc");
        let wrong_region_brawl_disc = root.join("brawl-pal.iso");
        fs::write(&wrong_region_brawl_disc, b"RSBP01").expect("write PAL Brawl disc");
        let disc = root.join("melee.iso");
        fs::write(&disc, b"GALE01").expect("write disc");
        let catalog = GameConfigCatalog::load(&roots).expect("load catalog");
        let brawl_disc_path = brawl_disc.to_string_lossy();

        // A launcher hashes with its config's SD card and its base disc, and carries the config's
        // known-good discs; it cannot hash without the base disc.
        let brawl_files = launched_game_files(&catalog, "brawl", "", &brawl_disc_path, "", "", 0)
            .expect("Brawl files");
        assert!(brawl_files
            .game_path
            .ends_with("vBrawl Netplay Launcher.dol"));
        assert!(brawl_files
            .sd_card_path
            .as_ref()
            .is_some_and(|path| path.ends_with("vBrawl.raw")));
        assert_eq!(brawl_files.base_disc_path, Some(brawl_disc.clone()));
        assert_eq!(brawl_files.known_good_hashes, vec!["ab".repeat(16)]);
        assert!(launched_game_files(&catalog, "brawl", "", "", "", "", 0)
            .unwrap_err()
            .contains("RSBE01"));
        assert!(launched_game_files(
            &catalog,
            "brawl",
            "",
            &wrong_region_brawl_disc.to_string_lossy(),
            "",
            "",
            0,
        )
        .unwrap_err()
        .contains("RSBP01"));

        // Project+ uses the player's SD card; this fixture names no base disc.
        let project_plus_files = launched_game_files(
            &catalog,
            "project-plus",
            &player_sd.to_string_lossy(),
            "",
            "",
            "",
            0,
        )
        .expect("Project+ files");
        assert!(project_plus_files
            .game_path
            .ends_with("Project+ Netplay Launcher.dol"));
        assert_eq!(project_plus_files.sd_card_path, Some(player_sd.clone()));
        assert_eq!(project_plus_files.base_disc_path, None);
        assert!(project_plus_files.known_good_hashes.is_empty());
        assert!(launched_game_files(&catalog, "project-plus", "", "", "", "", 0).is_err());

        // A disc from the game list hashes on its own; an unknown key is refused.
        let disc_files = launched_game_files(
            &catalog,
            "dolphin:GALE01:2:0:0:0:0",
            "",
            "",
            &disc.to_string_lossy(),
            "GALE01",
            2,
        )
        .expect("disc files");
        assert_eq!(
            (disc_files.game_path, disc_files.sd_card_path),
            (disc, None)
        );
        assert!(launched_game_files(&catalog, "missing", "", "", "", "", 0)
            .unwrap_err()
            .contains("No game config is installed"));
        fs::remove_dir_all(root).expect("remove hash fixture");
    }

    #[test]
    fn cached_digests_are_reused_until_the_file_changes() {
        let root = test_root("cache");
        let cache = root.join("cache.json");
        let iso = root.join("game.iso");
        fs::write(&iso, b"original").expect("write disc");
        let original = cached_file_sha256(&cache, &iso).unwrap();
        let disc_md5 =
            cached_file_digest(&cache, &iso, FileDigest::DiscMd5, fake_disc_md5).unwrap();

        // Prove the cache is consulted by planting sentinel digests for the unchanged file.
        let mut entries: FileHashCache =
            serde_json::from_slice(&fs::read(&cache).expect("read cache")).expect("decode cache");
        assert_eq!(entries.len(), 1);
        let entry = entries.values_mut().next().unwrap();
        assert_eq!(entry.sha256.as_deref(), Some(original.as_str()));
        assert_eq!(entry.disc_md5.as_deref(), Some(disc_md5.as_str()));
        entry.sha256 = Some("0".repeat(64));
        entry.disc_md5 = Some("1".repeat(32));
        fs::write(&cache, serde_json::to_vec(&entries).unwrap()).expect("plant sentinel");
        assert_eq!(cached_file_sha256(&cache, &iso).unwrap(), "0".repeat(64));
        assert_eq!(
            cached_file_digest(&cache, &iso, FileDigest::DiscMd5, |_| Err(
                "Dolphin should not run for a cached disc".into()
            ))
            .unwrap(),
            "1".repeat(32)
        );

        fs::write(&iso, b"modified and longer").expect("rewrite disc");
        let changed = cached_file_sha256(&cache, &iso).unwrap();
        assert_eq!(
            changed,
            format!("{:x}", Sha256::digest(b"modified and longer"))
        );
        assert_ne!(changed, original);
        // The stale disc MD5 went with the old file.
        assert_eq!(
            cached_file_digest(&cache, &iso, FileDigest::DiscMd5, fake_disc_md5).unwrap(),
            fake_disc_md5(&iso).unwrap()
        );
        fs::remove_dir_all(root).expect("remove hash fixture");
    }
}

#[cfg(test)]
mod game_launch_tests {
    use super::*;

    fn test_root(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "brawlback-game-launch-{name}-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        root
    }

    fn write_manifest(directory: &Path, manifest: serde_json::Value) {
        fs::create_dir_all(directory).expect("create config folder");
        fs::write(
            directory.join("game.json"),
            serde_json::to_vec(&manifest).expect("encode manifest"),
        )
        .expect("write manifest");
    }

    #[test]
    fn offline_ticket_requires_complete_local_launch_settings() {
        let mut ticket = ManagedOfflineLaunchTicketV1 {
            schema_version: 1,
            mode: "offline",
            match_id: "offline-fixture".into(),
            game: "project-plus".into(),
            game_path: "Launcher/Project+ Netplay Launcher.dol".into(),
            game_id: "ID-Project+ Netplay Launcher".into(),
            game_revision: 0,
            brawl_iso_path: "brawl.iso".into(),
            project_plus_sd_path: "sd.raw".into(),
            sd_card_path: "sd.raw".into(),
            base_disc_path: "brawl.iso".into(),
            gecko_codes_path: "codes.ini".into(),
            wii_save_data_bin_path: String::new(),
            replay_game_name: "Project+".into(),
            controller_tag: "P1".into(),
            controller_profile: "001122".into(),
            status_path: "offline.status.json".into(),
            aspect_ratio: 5,
            video_backend: "Vulkan".into(),
            internal_resolution: 1,
            controller_type: ControllerType::Gamecube,
            input_delay_override: 0,
            disable_project_plus_music: false,
            start_fullscreen: false,
            gamecube_memory_card_path: String::new(),
            wii_nand_path: String::new(),
            save_replays: false,
        };
        assert!(validate_offline_launch_ticket(&ticket).is_ok());
        ticket.controller_profile.clear();
        assert!(validate_offline_launch_ticket(&ticket).is_err());
        ticket.controller_profile = "001122".into();
        ticket.input_delay_override = 2;
        assert!(validate_offline_launch_ticket(&ticket).is_err());
        ticket.input_delay_override = 0;
        // The match saves stay out of offline play.
        ticket.wii_nand_path = "nand".into();
        assert!(validate_offline_launch_ticket(&ticket).is_err());
    }

    #[test]
    fn launchers_resolve_by_key_and_discs_by_identity() {
        let root = test_root("resolve");
        let roots = GameConfigRoots::in_directory(&root, Some(root.join("Launcher")));
        fs::create_dir_all(root.join("Launcher")).expect("create launcher folder");
        fs::write(
            root.join("Launcher").join("vBrawl Netplay Launcher.dol"),
            b"dol",
        )
        .expect("write launcher");
        write_manifest(
            &roots.bundled.join("brawl"),
            serde_json::json!({
                "schema_version": 2,
                "type": "brawl_mod",
                "key": "brawl",
                "game_id": "ID-vBrawl Netplay Launcher",
                "revision": 0,
                "launcher": { "bundled": "vBrawl Netplay Launcher.dol" },
                "frame_boundary": "vi_begin_field"
            }),
        );
        write_manifest(
            &roots.bundled.join("disc"),
            serde_json::json!({ "schema_version": 1, "game_id": "GALE01", "revision": 2 }),
        );
        let disc = root.join("melee.iso");
        fs::write(&disc, b"GALE01").expect("write disc");
        let catalog = GameConfigCatalog::load(&roots).expect("load catalog");

        let brawl = resolve_launch_game(&catalog, "brawl", "", "", 0).expect("brawl");
        assert!(brawl.game_path.ends_with("vBrawl Netplay Launcher.dol"));
        assert_eq!(
            (brawl.game_id.as_str(), brawl.revision),
            ("ID-vBrawl Netplay Launcher", 0)
        );
        assert_eq!(
            brawl.config.and_then(|config| config.frame_boundary),
            Some(1)
        );

        let custom = resolve_launch_game(
            &catalog,
            "dolphin:GALE01:2:0:0:0:0",
            &disc.to_string_lossy(),
            "GALE01",
            2,
        )
        .expect("custom disc");
        assert_eq!(custom.game_path, disc);
        assert!(custom.config.is_some());
        assert!(resolve_launch_game(&catalog, "dolphin:GALE01:2", "", "GALE01", 2).is_err());

        let missing = resolve_launch_game(&catalog, "project-plus", "", "", 0)
            .err()
            .expect("unconfigured key");
        assert!(missing.contains("No game config is installed"), "{missing}");
        fs::remove_dir_all(root).expect("remove fixture");
    }

    #[test]
    fn config_paths_apply_user_sd_cards_and_base_discs() {
        let root = test_root("paths");
        fs::create_dir_all(&root).expect("create fixture");
        let brawl = root.join("brawl.iso");
        let melee = root.join("melee.iso");
        let sd = root.join("Project+.raw");
        fs::write(&brawl, b"RSBE01 disc").expect("write Brawl");
        fs::write(&melee, b"GALE01 disc").expect("write Melee");
        fs::write(&sd, b"sd").expect("write SD");
        let config = ResolvedGameConfig {
            category: game_config::GameConfigType::BrawlMod,
            key: Some("project-plus".into()),
            name: None,
            game_id: "ID-Project+ Netplay Launcher".into(),
            revision: 0,
            launcher_path: None,
            offline_launcher_path: None,
            base_disc: vec!["RSBE01".into(), "RSBP01".into()],
            frame_boundary: None,
            gecko_codes_path: None,
            sd_card: Some(ResolvedSdCard::UserFile(GameConfigUserFile::ProjectPlusSd)),
            gamecube_memory_card_path: None,
            wii_nand_path: None,
            wii_save_data_bin_path: None,
            replay_folder: Some("Project+".into()),
            known_good_hashes: Vec::new(),
        };

        let mut memory_card = "card.raw".to_string();
        let mut nand = String::new();
        let paths = config_launch_paths(
            &config,
            &sd.to_string_lossy(),
            &brawl.to_string_lossy(),
            &mut memory_card,
            &mut nand,
        )
        .expect("apply config");
        assert_eq!(paths.sd_card_path, sd.to_string_lossy());
        assert_eq!(paths.base_disc_path, brawl.to_string_lossy());
        assert_eq!(paths.replay_game_name, "Project+");
        assert_eq!(
            paths.sd_card_identity,
            Some(
                project_plus_sd_manifest()
                    .unwrap()
                    .sha256
                    .to_ascii_lowercase()
            )
        );
        assert_eq!(memory_card, "card.raw");

        let wrong_disc = config_launch_paths(
            &config,
            &sd.to_string_lossy(),
            &melee.to_string_lossy(),
            &mut memory_card,
            &mut nand,
        )
        .err()
        .expect("wrong base disc");
        assert!(wrong_disc.contains("GALE01"), "{wrong_disc}");
        assert!(config_launch_paths(
            &config,
            "",
            &brawl.to_string_lossy(),
            &mut memory_card,
            &mut nand
        )
        .is_err());
        fs::remove_dir_all(root).expect("remove fixture");
    }

    #[test]
    fn other_games_play_online_from_a_fixed_save_and_never_dolphins_own() {
        let card = std::env::temp_dir().join(format!(
            "brawlback-online-save-{}.raw",
            std::process::id()
        ));
        fs::write(&card, b"card").expect("write card");
        let game = ResolvedGameConfig {
            category: game_config::GameConfigType::Game,
            key: None,
            name: None,
            game_id: "GZZE8P".into(),
            revision: 0,
            launcher_path: None,
            offline_launcher_path: None,
            base_disc: Vec::new(),
            frame_boundary: None,
            gecko_codes_path: None,
            sd_card: None,
            gamecube_memory_card_path: Some(card.clone()),
            wii_nand_path: None,
            wii_save_data_bin_path: None,
            replay_folder: None,
            known_good_hashes: Vec::new(),
        };

        // The config's own card is never handed to a match.
        let mut memory_card = String::new();
        let mut nand = String::new();
        config_launch_paths(&game, "", "", &mut memory_card, &mut nand).expect("apply config");
        assert!(memory_card.is_empty() && nand.is_empty());

        // Until the save is seeded there is no online copy to play from.
        let launch = LaunchGame {
            game_path: PathBuf::from("game.iso"),
            game_id: game.game_id.clone(),
            revision: 0,
            config: Some(game.clone()),
        };
        let unseeded = game_saves::game_directory(&game_data_root().unwrap(), "GZZE8P", 0);
        let _ = fs::remove_dir_all(&unseeded);
        assert!(apply_online_game_save(&launch, 0, &mut memory_card, &mut nand).is_err());

        game_saves::seed(&game_data_root().unwrap(), &game, &|_| Ok(())).expect("seed");
        apply_online_game_save(&launch, 0, &mut memory_card, &mut nand).expect("online save");
        assert!(Path::new(&memory_card).starts_with(&unseeded));
        assert_eq!(fs::read(&memory_card).unwrap(), b"card");
        assert!(nand.is_empty());

        // A disc with no config plays online from a blank NAND.
        let plain = LaunchGame {
            game_path: PathBuf::from("wii.iso"),
            game_id: "RZZE8P".into(),
            revision: 0,
            config: None,
        };
        apply_online_game_save(&plain, 2, &mut memory_card, &mut nand).expect("blank save");
        assert!(memory_card.is_empty());
        assert_eq!(fs::read_dir(&nand).unwrap().count(), 0);

        let _ = fs::remove_dir_all(unseeded);
        let _ = fs::remove_dir_all(game_saves::game_directory(
            &game_data_root().unwrap(),
            "RZZE8P",
            0,
        ));
        let _ = fs::remove_file(card);
    }

    #[test]
    fn replay_tickets_preserve_resolved_game_config_files() {
        let config = ResolvedGameConfig {
            category: game_config::GameConfigType::BrawlMod,
            key: Some("project-plus".into()),
            name: Some("Project+".into()),
            game_id: "ID-Project+ Netplay Launcher".into(),
            revision: 0,
            launcher_path: Some(PathBuf::from("Launcher/Project+ Netplay Launcher.dol")),
            offline_launcher_path: None,
            base_disc: vec!["RSBE01".into()],
            frame_boundary: Some(1),
            gecko_codes_path: Some(PathBuf::from("GameConfigs/Project+/codes.ini")),
            sd_card: Some(ResolvedSdCard::UserFile(GameConfigUserFile::ProjectPlusSd)),
            gamecube_memory_card_path: None,
            wii_nand_path: Some(PathBuf::from("GameConfigs/Project+/nand")),
            wii_save_data_bin_path: Some(PathBuf::from("GameConfigs/Project+/save.bin")),
            replay_folder: Some("Project+".into()),
            known_good_hashes: Vec::new(),
        };
        let launch = LaunchGame {
            game_path: PathBuf::from("Launcher/Project+ Netplay Launcher.dol"),
            game_id: config.game_id.clone(),
            revision: 0,
            config: Some(config),
        };
        let make_paths = || ConfigLaunchPaths {
            gecko_codes_path: "GameConfigs/Project+/codes.ini".into(),
            sd_card_path: "Player Files/Project+ SD.raw".into(),
            base_disc_path: "Games/Super Smash Bros. Brawl.iso".into(),
            wii_save_data_bin_path: "GameConfigs/Project+/save.bin".into(),
            replay_game_name: "Project+".into(),
            sd_card_identity: Some("fixture".into()),
        };
        let request = |native_replay| ReplayTicketRequest {
            native_replay,
            launch_id: "replay-test".into(),
            game: "project-plus".into(),
            replay_path: if native_replay {
                "Replays/Project+/fixture.bin".into()
            } else {
                "Replays/Netplay/fixture.npr".into()
            },
            status_path: "tickets/replay-test.status.json".into(),
            start_fullscreen: false,
            aspect_ratio: 5,
            video_backend: "Vulkan".into(),
            internal_resolution: 1,
            disable_project_plus_music: true,
            controller_tag: "P1".into(),
            controller_profile: "00".repeat(46),
        };

        let native = prepare_replay_launch_ticket(
            request(true),
            &launch,
            make_paths(),
            String::new(),
            "GameConfigs/Project+/nand".into(),
        )
        .expect("native replay ticket");
        assert_eq!(native.sd_card_path, "Player Files/Project+ SD.raw");
        assert_eq!(native.project_plus_sd_path, native.sd_card_path);
        assert_eq!(native.base_disc_path, "Games/Super Smash Bros. Brawl.iso");
        assert_eq!(native.brawl_iso_path, native.base_disc_path);
        assert_eq!(native.gecko_codes_path, "GameConfigs/Project+/codes.ini");
        assert_eq!(
            native.wii_save_data_bin_path,
            "GameConfigs/Project+/save.bin"
        );
        assert_eq!(native.wii_nand_path, "GameConfigs/Project+/nand");
        assert_eq!(native.controller_tag, "P1");

        let npr = prepare_replay_launch_ticket(
            request(false),
            &launch,
            make_paths(),
            String::new(),
            "GameConfigs/Project+/nand".into(),
        )
        .expect("Netplay Replay ticket");
        assert_eq!(npr.sd_card_path, native.sd_card_path);
        assert_eq!(npr.gecko_codes_path, native.gecko_codes_path);
        assert_eq!(npr.wii_save_data_bin_path, native.wii_save_data_bin_path);
        assert_eq!(npr.wii_nand_path, native.wii_nand_path);
        assert!(npr.controller_tag.is_empty());
        assert!(npr.controller_profile.is_empty());
    }

    #[test]
    fn offline_tickets_boot_the_offline_launcher_or_fall_back_to_the_netplay_one() {
        let config = |category, offline_launcher_path| ResolvedGameConfig {
            category,
            key: Some("brawl".into()),
            name: None,
            game_id: "ID-vBrawl Netplay Launcher".into(),
            revision: 0,
            launcher_path: Some(PathBuf::from("Launcher/vBrawl Netplay Launcher.dol")),
            offline_launcher_path,
            base_disc: vec!["RSBE01".into()],
            frame_boundary: None,
            gecko_codes_path: None,
            sd_card: None,
            gamecube_memory_card_path: None,
            wii_nand_path: None,
            wii_save_data_bin_path: None,
            replay_folder: None,
            known_good_hashes: Vec::new(),
        };
        let launch = |config| LaunchGame {
            game_path: PathBuf::from("Launcher/vBrawl Netplay Launcher.dol"),
            game_id: "ID-vBrawl Netplay Launcher".into(),
            revision: 0,
            config,
        };
        let paths = || ConfigLaunchPaths {
            gecko_codes_path: "GameConfigs/vbrawl/codes.ini".into(),
            sd_card_path: "GameConfigs/vbrawl/vBrawl_V4.raw".into(),
            base_disc_path: "Games/Brawl.iso".into(),
            ..ConfigLaunchPaths::default()
        };
        let request = || OfflineLaunchRequest {
            game: "brawl".into(),
            start_fullscreen: false,
            aspect_ratio: 5,
            video_backend: "Vulkan".into(),
            internal_resolution: 1,
            controller_type: ControllerType::Gamecube,
            disable_project_plus_music: false,
            base_disc_path: "Games/Brawl.iso".into(),
            project_plus_sd_path: String::new(),
            custom_game_path: String::new(),
            custom_game_id: String::new(),
            custom_game_revision: 0,
            controller_tag: String::new(),
            controller_profile: String::new(),
        };
        let prepare = |launch: &LaunchGame| {
            prepare_offline_launch_ticket(
                request(),
                "offline-test".into(),
                "tickets/offline-test.status.json".into(),
                launch,
                paths(),
            )
        };
        let brawl_mod = game_config::GameConfigType::BrawlMod;

        let offline = prepare(&launch(Some(config(
            brawl_mod,
            Some(Ok(PathBuf::from("Launcher/vBrawl Offline Launcher.dol"))),
        ))))
        .expect("offline launcher ticket");
        assert_eq!(offline.mode, "offline");
        assert_eq!(offline.game_path, "Launcher/vBrawl Offline Launcher.dol");
        assert_eq!(offline.sd_card_path, "GameConfigs/vbrawl/vBrawl_V4.raw");
        assert_eq!(offline.gecko_codes_path, "GameConfigs/vbrawl/codes.ini");
        assert_eq!(offline.base_disc_path, "Games/Brawl.iso");
        // Dolphin checks the boot file against this identity.
        assert_eq!(offline.game_id, "ID-vBrawl Offline Launcher");
        assert_eq!(offline.input_delay_override, 0);
        assert!(offline.wii_nand_path.is_empty());

        let fallback =
            prepare(&launch(Some(config(brawl_mod, None)))).expect("netplay launcher fallback");
        assert_eq!(fallback.game_path, "Launcher/vBrawl Netplay Launcher.dol");
        assert_eq!(fallback.game_id, "ID-vBrawl Netplay Launcher");
        assert_eq!(fallback.sd_card_path, offline.sd_card_path);

        let missing = prepare(&launch(Some(config(brawl_mod, Some(Err("not found".into()))))))
            .err()
        .expect("missing offline launcher");
        assert!(missing.contains("not found"), "{missing}");

        // Other games boot their disc as Dolphin would, without the config's SD card or codes.
        let game = prepare(&LaunchGame {
            game_path: PathBuf::from("Games/Naruto.wbfs"),
            game_id: "RNEPDA".into(),
            revision: 0,
            config: Some(config(game_config::GameConfigType::Game, None)),
        })
        .expect("disc ticket");
        assert_eq!(game.game_id, "RNEPDA");
        assert_eq!(game.game_path, "Games/Naruto.wbfs");
        assert!(game.sd_card_path.is_empty());
        assert!(game.gecko_codes_path.is_empty());
        assert!(game.base_disc_path.is_empty());
    }

    #[test]
    fn unicode_paths_with_spaces_and_portable_separators_survive_ticket_round_trip() {
        let root = test_root("unicode-paths").join("Brawlback テスト");
        let game = root.join("Game Configs").join("My Game ゲーム");
        let sd = game.join("カード").join("Project+ SD.raw");
        let codes = game.join("コード").join("同期 codes.ini");
        let nand = game.join("セーブ データ").join("NAND");
        fs::create_dir_all(sd.parent().expect("SD parent")).expect("create SD directory");
        fs::create_dir_all(codes.parent().expect("codes parent")).expect("create codes directory");
        fs::create_dir_all(&nand).expect("create NAND directory");
        fs::write(&sd, b"portable SD fixture").expect("write SD fixture");
        fs::write(
            &codes,
            b"[Gecko]\n$Unicode path fixture\n04000000 60000000\n",
        )
        .expect("write Gecko fixture");
        fs::write(
            game.join("game.json"),
            r#"{
                "schema_version": 1,
                "game_id": "PATH01",
                "revision": 7,
                "frame_boundary": "vi_end_field",
                "gecko_codes": "コード/同期 codes.ini",
                "sd_card": "カード/Project+ SD.raw",
                "save": { "type": "wii_nand", "path": "セーブ データ/NAND" }
            }"#,
        )
        .expect("write game config");

        // Game-config paths deliberately use forward slashes. Path::join must interpret those
        // portable manifest paths correctly while the resolved absolute paths remain native to
        // the host OS (backslashes on Windows, forward slashes on Unix).
        let roots = GameConfigRoots {
            bundled: root.join("Game Configs"),
            user: root.join("User Game Configs"),
            launchers: None,
        };
        let catalog = GameConfigCatalog::load(&roots).expect("load Unicode game configs");
        let config = catalog
            .by_identity("PATH01", 7)
            .expect("resolve Unicode game config")
            .expect("matching Unicode game config")
            .clone();
        let Some(ResolvedSdCard::File(resolved_sd)) = config.sd_card else {
            panic!("resolved SD path");
        };
        let resolved_codes = config.gecko_codes_path.expect("resolved Gecko path");
        let resolved_nand = config.wii_nand_path.expect("resolved NAND path");
        assert_eq!(resolved_sd, sd.canonicalize().expect("canonical SD path"));
        assert_eq!(
            resolved_codes,
            codes.canonicalize().expect("canonical Gecko path")
        );
        assert_eq!(
            resolved_nand,
            nand.canonicalize().expect("canonical NAND path")
        );

        let assignment: MatchAssignmentV1 = serde_json::from_value(serde_json::json!({
            "type": "match_found",
            "contract_version": 1,
            "match_id": "unicode-path-match",
            "player_id": "player-one",
            "seat": 1,
            "players": [{
                "player_id": "player-one",
                "display_name": "プレイヤー One",
                "seat": 1,
                "controller_type": "gamecube",
                "controller_tag": "P1",
                "controller_profile": ""
            }],
            "rendezvous_addr": "127.0.0.1:43113",
            "rendezvous_token": "fixture-token",
            "expires_at": "2026-10-19T12:00:00Z",
            "test_solo": true,
            "game": "dolphin:PATH01:7",
            "input_delay_mode": "safe",
            "rollback_window_override": 5,
            "frame_boundary": 2
        }))
        .expect("construct managed assignment");
        let mut ticket = ManagedLaunchTicketV1::from(assignment);
        ticket.game_id = "PATH01".into();
        ticket.game_revision = 7;
        ticket.gecko_codes_path = resolved_codes.to_string_lossy().into_owned();
        ticket.sd_card_path = resolved_sd.to_string_lossy().into_owned();
        ticket.wii_nand_path = resolved_nand.to_string_lossy().into_owned();
        ticket.status_path = root
            .join("状態 files")
            .join("session status.json")
            .to_string_lossy()
            .into_owned();
        ticket.replay_output_path = root.join("リプレイ files").to_string_lossy().into_owned();
        finalize_managed_launch_ticket(&mut ticket).expect("finalize managed ticket");

        let ticket_path = root.join("発行 tickets").join("launch ticket.json");
        fs::create_dir_all(ticket_path.parent().expect("ticket parent"))
            .expect("create ticket directory");
        publish_launch_ticket(&ticket_path, &ticket).expect("publish managed ticket");
        let decoded: ManagedLaunchTicketV1 =
            serde_json::from_slice(&fs::read(&ticket_path).expect("read managed ticket"))
                .expect("decode managed ticket");

        assert_eq!(
            PathBuf::from(decoded.sd_card_path)
                .canonicalize()
                .expect("round-trip SD path"),
            resolved_sd
        );
        assert_eq!(
            PathBuf::from(decoded.gecko_codes_path)
                .canonicalize()
                .expect("round-trip Gecko path"),
            resolved_codes
        );
        assert_eq!(
            PathBuf::from(decoded.wii_nand_path)
                .canonicalize()
                .expect("round-trip NAND path"),
            resolved_nand
        );
        assert!(Path::new(&decoded.status_path).ends_with("session status.json"));
        assert!(Path::new(&decoded.replay_output_path).ends_with("リプレイ files"));

        fs::remove_dir_all(root.parent().expect("fixture root"))
            .expect("remove Unicode path fixture");
    }
}

const BRAWL_DISC_IDS: [&[u8; 6]; 4] = [b"RSBE01", b"RSBP01", b"RSBJ01", b"RSBK01"];

fn brawl_known_good_md5s() -> Result<Vec<String>, String> {
    let manifest: game_config::GameConfigManifest =
        serde_json::from_str(include_str!("../../game-configs/project-plus/game.json"))
            .map_err(|error| format!("The bundled Brawl ISO allowlist is invalid: {error}"))?;
    Ok(manifest.known_good_hashes)
}

fn validated_brawl_disc_id(path: &Path) -> Result<String, String> {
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
    if !BRAWL_DISC_IDS.contains(&&disc_id) {
        return Err("The selected ISO is not Super Smash Bros. Brawl".into());
    }
    String::from_utf8(disc_id.to_vec())
        .map_err(|_| "The selected file is not a valid Wii disc image".to_string())
}

fn validate_brawl_iso_with(
    path: &Path,
    disc_md5: impl FnOnce(&Path) -> Result<String, String>,
) -> Result<String, String> {
    let disc_id = validated_brawl_disc_id(path)?;
    let hash = disc_md5(path)?.to_ascii_lowercase();
    if !brawl_known_good_md5s()?.contains(&hash) {
        return Err(format!(
            "The selected Brawl ISO is not a verified known-good dump (MD5: {hash})"
        ));
    }
    Ok(disc_id)
}

/// Validates the exact raw disc Dolphin reconstructs, not merely its six-byte game ID. The cached
/// digest makes subsequent setup, queue, replay, and offline-launch checks inexpensive.
fn validate_brawl_iso(path: &Path) -> Result<String, String> {
    validate_brawl_iso_with(path, |path| {
        cached_file_digest(
            &file_hash_cache_path()?,
            path,
            FileDigest::DiscMd5,
            dolphin_disc_md5,
        )
    })
}

/// The SD card we expect a player to bring, so we can tell them right away if theirs is wrong.
#[derive(Deserialize)]
struct SdCardManifest {
    name: String,
    size_bytes: u64,
    sha256: String,
}

fn project_plus_sd_manifest() -> Result<SdCardManifest, String> {
    serde_json::from_str(include_str!("../resources/project-plus-sd.json"))
        .map_err(|error| format!("The bundled Project+ SD manifest is invalid: {error}"))
}

/// The vBrawl release we ship against. When vBrawl puts out a new SD card, update this file
/// with the vBrawl_V4.raw size and SHA-256 from the release page. CI warns when they differ from
/// the latest vBrawl release (scripts/Test-BrawlSdManifest.ps1).
fn brawl_sd_manifest() -> Result<SdCardManifest, String> {
    serde_json::from_str(include_str!("../resources/brawl-sd.json"))
        .map_err(|error| format!("The bundled Brawl SD manifest is invalid: {error}"))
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
    check_sd_card_matches(path, &project_plus_sd_manifest()?)
}

/// Checks the size first since that's quick, then the full SHA-256.
fn check_sd_card_matches(path: &Path, manifest: &SdCardManifest) -> Result<(), String> {
    let metadata = fs::metadata(path).map_err(|error| error.to_string())?;
    if metadata.len() != manifest.size_bytes {
        return Err(format!(
            "This SD card does not match {} (unexpected file size)",
            manifest.name
        ));
    }

    // Cached so the matchmaking game hash can reuse this digest instead of rereading the image.
    let actual_hash = cached_file_sha256(&file_hash_cache_path()?, path)?;
    if !actual_hash.eq_ignore_ascii_case(&manifest.sha256) {
        return Err(format!("This SD card does not match {}", manifest.name));
    }
    Ok(())
}

fn validate_setup_file_with_brawl_validator(
    kind: &str,
    path: &str,
    validate_brawl: impl FnOnce(&Path) -> Result<String, String>,
) -> Result<String, String> {
    let selected = PathBuf::from(path.trim());
    match kind {
        "brawl" => {
            validate_brawl(&selected)?;
        }
        "project-plus" => validate_project_plus_sd(&selected)?,
        _ => return Err("Unknown setup file type".into()),
    }
    Ok(selected.to_string_lossy().into_owned())
}

/// The SD card a bundled config expects the player to bring. Add a config here together with its
/// manifest file to let players import that config's SD card.
fn expected_sd_card(config_key: &str) -> Result<SdCardManifest, String> {
    match config_key {
        "brawl" => brawl_sd_manifest(),
        _ => Err(format!("No SD card image is known for the {config_key} game config")),
    }
}

/// Gets the SD card a bundled config is using right now, if there is one.
#[tauri::command]
async fn bundled_sd_card_path(config_key: String) -> Result<Option<String>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let slot = game_config_roots()?.bundled_sd_card(&config_key)?;
        Ok(slot.current.map(|path| path.to_string_lossy().into_owned()))
    })
    .await
    .map_err(|error| format!("SD card lookup failed: {error}"))?
}

/// Takes an SD card the player picked (like a vBrawl_V4.raw from an older release) and copies it
/// to where the bundled config looks for it, renamed to what the config expects.
#[tauri::command]
async fn import_bundled_sd_card(config_key: String, path: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let source = PathBuf::from(path.trim());
        if !source.is_file() {
            return Err("The selected SD card image does not exist".to_string());
        }
        if !has_sd_image_extension(&source) {
            return Err("Select a .raw or .img SD card image".into());
        }
        // Make sure it's the SD card the config expects before we copy anything.
        check_sd_card_matches(&source, &expected_sd_card(&config_key)?)?;
        let slot = game_config_roots()?.bundled_sd_card(&config_key)?;
        install_sd_image(&source, &slot.import_target)?;
        let current = game_config_roots()?
            .bundled_sd_card(&config_key)?
            .current
            .ok_or("The imported SD card image could not be found")?;
        if current != slot.import_target {
            return Err(format!(
                "This client already includes an SD card image at {}",
                current.display()
            ));
        }
        Ok(current.to_string_lossy().into_owned())
    })
    .await
    .map_err(|error| format!("SD card import failed: {error}"))?
}

fn has_sd_image_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|value| value.to_str())
        .is_some_and(|value| value.eq_ignore_ascii_case("raw") || value.eq_ignore_ascii_case("img"))
}

/// We copy to a temp file first so a failed copy doesn't leave half an SD card behind.
fn install_sd_image(source: &Path, target: &Path) -> Result<(), String> {
    if source
        .canonicalize()
        .ok()
        .is_some_and(|source| target.canonicalize().ok().as_ref() == Some(&source))
    {
        return Ok(());
    }
    let directory = target
        .parent()
        .ok_or("The SD card destination has no parent folder")?;
    fs::create_dir_all(directory)
        .map_err(|error| format!("Could not create {}: {error}", directory.display()))?;
    let temporary = directory.join(".sd-card-importing");
    fs::copy(source, &temporary).map_err(|error| {
        let _ = fs::remove_file(&temporary);
        format!("Could not copy the SD card image: {error}")
    })?;
    fs::rename(&temporary, target).map_err(|error| {
        let _ = fs::remove_file(&temporary);
        format!("Could not install the SD card image at {}: {error}", target.display())
    })
}

#[tauri::command]
async fn validate_setup_file(kind: String, path: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        validate_setup_file_with_brawl_validator(&kind, &path, validate_brawl_iso)
    })
    .await
    .map_err(|error| format!("Setup file validation failed: {error}"))?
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

fn migrate_client_data(legacy: &Path, data: &Path) -> Result<(), String> {
    fs::create_dir_all(data).map_err(|e| e.to_string())?;
    let lock = OpenOptions::new().create(true).truncate(false).read(true).write(true).open(data.join("client-import.lock")).map_err(|e| e.to_string())?;
    lock.lock().map_err(|e| e.to_string())?;
    if data.join("portable-client-imported").exists() { return Ok(()); }
    let settings = data.join("brawlback-client.json");
    if !settings.exists() && legacy.join("brawlback-client.json").is_file() {
        let temporary = data.join("brawlback-client.importing");
        fs::copy(legacy.join("brawlback-client.json"), &temporary).map_err(|e| e.to_string())?;
        fs::rename(temporary, settings).map_err(|e| e.to_string())?;
    }
    for directory in ["GameConfigs", "UserGameConfigs", "Replays", "ReplayData", "GameData"] {
        bundled_dolphin::copy_missing(&legacy.join(directory), &data.join(directory))?;
    }
    fs::write(data.join("portable-client-imported"), b"1").map_err(|e| e.to_string())
}

fn client_state_path() -> Result<PathBuf, String> {
    Ok(client_directory()?.join("brawlback-client.json"))
}

fn bundled_dolphin_path() -> Result<PathBuf, String> {
    bundled_dolphin::executable()
}

pub(crate) fn executable_directory() -> Result<PathBuf, String> {
    bundled_dolphin::client_path()?
        .parent()
        .map(Path::to_path_buf)
        .ok_or_else(|| "Could not determine the client executable directory".to_string())
}

pub fn initialize_command_line_bundle() -> Result<(), String> {
    bundled_dolphin::initialize()
}

pub(crate) fn configured_server_url() -> Option<String> {
    let path = client_state_path().ok()?;
    let encoded = fs::read(path).ok()?;
    let state: ClientState = serde_json::from_slice(&encoded).ok()?;
    let trimmed = state.settings.server_url.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

fn client_directory() -> Result<PathBuf, String> {
    if let Some(client) = CLIENT_PATHS.get() { return Ok(client.data.clone()); }
    executable_directory()
}

fn open_system_directory(directory: &Path, label: &str) -> Result<(), String> {
    fs::create_dir_all(directory)
        .map_err(|error| format!("Could not create the {label} folder: {error}"))?;

    #[cfg(target_os = "windows")]
    let child = host_command("explorer.exe").arg(directory).spawn();
    #[cfg(target_os = "macos")]
    let child = host_command("open").arg(directory).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let child = host_command("xdg-open").arg(directory).spawn();

    let mut child = child.map_err(|error| format!("Could not open the {label} folder: {error}"))?;
    thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

#[tauri::command]
fn open_client_data_directory() -> Result<(), String> {
    let directory = client_directory()?;
    open_system_directory(&directory, "Brawlback user data")
}

fn write_export_section(report: &mut impl Write, label: &str, path: &Path) -> std::io::Result<()> {
    writeln!(report, "\n===== {label} ({}) =====", path.display())?;
    match fs::File::open(path) {
        Ok(mut file) => {
            std::io::copy(&mut file, report)?;
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => writeln!(report, "(no file)")?,
        Err(error) => writeln!(report, "(could not read: {error})")?,
    }
    Ok(())
}

#[tauri::command]
async fn export_client_logs(destination: String, include_dolphin_logs: bool) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || -> Result<(), String> {
        let mut sources = vec![(
            "Brawlback client log".to_string(),
            client_directory()?.join("Logs/brawlback-client.log"),
        )];
        let update_error = update_error_path()?;
        if update_error.is_file() {
            let modified = fs::metadata(&update_error)
                .and_then(|metadata| metadata.modified())
                .ok()
                .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                .map(|since_epoch| since_epoch.as_millis().to_string())
                .unwrap_or_else(|| "unknown".to_string());
            sources.push((
                format!("Previous update error, last modified {modified} (unix ms)"),
                update_error,
            ));
        }
        if include_dolphin_logs {
            let dolphin_logs = bundled_dolphin::user_directory()?.join("Logs");
            sources.push(("Dolphin log".to_string(), dolphin_logs.join("dolphin.log")));
            sources.push((
                "Dolphin process lifecycle log".to_string(),
                dolphin_logs.join("brawlback-process-lifecycle.log"),
            ));
        }
        let destination = PathBuf::from(destination.trim());
        let export_error = |error: std::io::Error| {
            format!("Could not export logs to {}: {error}", destination.display())
        };
        let mut report = fs::File::create(&destination).map_err(&export_error)?;
        writeln!(
            report,
            "Brawlback client {}\nPlatform: {}",
            env!("CARGO_PKG_VERSION"),
            std::env::consts::OS
        )
        .map_err(&export_error)?;
        for (label, path) in &sources {
            write_export_section(&mut report, label, path).map_err(&export_error)?;
        }
        Ok(())
    })
    .await
    .map_err(|error| format!("Log export failed: {error}"))?
}

fn set_ini_value(contents: &str, section: &str, key: &str, value: &str) -> String {
    let newline = if contents.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let mut lines: Vec<String> = contents.lines().map(str::to_owned).collect();
    let section_header = format!("[{section}]");
    let section_index = lines
        .iter()
        .position(|line| line.trim().eq_ignore_ascii_case(&section_header));

    if let Some(section_index) = section_index {
        let section_end = lines[section_index + 1..]
            .iter()
            .position(|line| {
                let line = line.trim();
                line.starts_with('[') && line.ends_with(']')
            })
            .map_or(lines.len(), |offset| section_index + 1 + offset);
        if let Some(key_index) = (section_index + 1..section_end).find(|index| {
            lines[*index]
                .split_once('=')
                .is_some_and(|(name, _)| name.trim().eq_ignore_ascii_case(key))
        }) {
            lines[key_index] = format!("{key} = {value}");
        } else {
            lines.insert(section_end, format!("{key} = {value}"));
        }
    } else {
        if lines.last().is_some_and(|line| !line.trim().is_empty()) {
            lines.push(String::new());
        }
        lines.push(section_header);
        lines.push(format!("{key} = {value}"));
    }

    format!("{}{newline}", lines.join(newline))
}

fn persist_dolphin_settings(settings: &ClientSettings) -> Result<(), String> {
    persist_dolphin_settings_at(&bundled_dolphin::user_directory()?, settings)
}

fn ensure_dolphin_file_logging() -> Result<(), String> {
    ensure_dolphin_file_logging_at(&bundled_dolphin::user_directory()?)
}

fn ensure_dolphin_file_logging_at(user_directory: &Path) -> Result<(), String> {
    let config_directory = user_directory.join("Config");
    fs::create_dir_all(&config_directory)
        .map_err(|error| format!("Could not create Dolphin's logging settings folder: {error}"))?;
    let path = config_directory.join("Logger.ini");
    let contents = if path.exists() {
        fs::read_to_string(&path)
            .map_err(|error| format!("Could not read Dolphin's logging settings: {error}"))?
    } else {
        String::new()
    };
    let mut updated = contents;
    for (section, key, value) in [
        ("Options", "Verbosity", "3"),
        ("Options", "WriteToConsole", "False"),
        ("Options", "WriteToFile", "True"),
        ("Options", "WriteToWindow", "False"),
        ("Logs", "Audio", "True"),
        ("Logs", "BOOT", "True"),
        ("Logs", "COMMON", "True"),
        ("Logs", "Controller Interface", "True"),
        ("Logs", "CORE", "True"),
        ("Logs", "CP", "True"),
        ("Logs", "DVD", "True"),
        ("Logs", "EXI", "True"),
        ("Logs", "GP", "True"),
        ("Logs", "Host GPU", "True"),
        ("Logs", "IOS", "True"),
        ("Logs", "IOS_ES", "True"),
        ("Logs", "IOS_FS", "True"),
        ("Logs", "IOS_WIIMOTE", "True"),
        ("Logs", "JIT", "True"),
        ("Logs", "NETPLAY", "True"),
        ("Logs", "OSREPORT", "True"),
        ("Logs", "PE", "True"),
        ("Logs", "PowerPC", "True"),
        ("Logs", "SI", "True"),
        ("Logs", "VI", "True"),
        ("Logs", "Video", "True"),
        ("Logs", "WII_IPC", "True"),
        ("Logs", "Wiimote", "True"),
    ] {
        updated = set_ini_value(&updated, section, key, value);
    }
    fs::write(&path, updated)
        .map_err(|error| format!("Could not save Dolphin's logging settings: {error}"))
}

fn persist_dolphin_settings_at(user_directory: &Path, settings: &ClientSettings) -> Result<(), String> {
    let config_directory = user_directory.join("Config");
    fs::create_dir_all(&config_directory)
        .map_err(|error| format!("Could not create Dolphin's settings folder: {error}"))?;
    let path = config_directory.join("Dolphin.ini");
    let contents = if path.exists() {
        fs::read_to_string(&path)
            .map_err(|error| format!("Could not read Dolphin's settings: {error}"))?
    } else {
        String::new()
    };
    let updated = set_ini_value(
        &contents,
        "NetPlay",
        "EnableInGameChat",
        if settings.enable_in_game_chat {
            "True"
        } else {
            "False"
        },
    );
    fs::write(&path, updated).map_err(|error| format!("Could not save Dolphin's settings: {error}"))
}

fn replay_root() -> Result<PathBuf, String> {
    Ok(client_directory()?.join("Replays"))
}

#[tauri::command]
fn list_replays() -> Result<Vec<ReplayEntry>, String> {
    let root = replay_root()?;
    fs::create_dir_all(&root).map_err(|error| error.to_string())?;
    // Replays stay listable without configs; they just fall back to their raw keys and folders.
    let catalog = load_game_configs().ok();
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
                    replay_game_name(catalog.as_ref(), &game_key),
                    ReplayMetadata {
                        characters: Vec::new(),
                        player_count,
                    },
                )
            } else {
                let game_key = catalog
                    .as_ref()
                    .and_then(|catalog| catalog.by_replay_folder(&folder_game))
                    .and_then(|config| config.key.clone())
                    .unwrap_or_else(|| folder_game.to_ascii_lowercase());
                (game_key, folder_game, replay_metadata(&path))
            };
            entries.push(ReplayEntry {
                characters: replay_metadata.characters,
                path: path.to_string_lossy().into_owned(),
                folder,
                recorded_at: replay_recorded_at(&file_name),
                player_names: replay_player_names(&file_name),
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
        state.settings.settings_defaults_version = CLIENT_SETTINGS_DEFAULTS_VERSION;
    }
    state.settings.latency_mode = LatencyMode::Safe;
    if !state.settings.brawl_iso_path.is_empty()
        && validated_brawl_disc_id(Path::new(&state.settings.brawl_iso_path)).is_err()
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
fn test_server_override() -> Option<String> {
    test_server_override_from_args(std::env::args().skip(1))
}

#[tauri::command]
fn test_player_number() -> Option<u8> {
    test_player_number_from_args(std::env::args().skip(1))
}

fn test_player_number_from_args(arguments: impl IntoIterator<Item = String>) -> Option<u8> {
    let mut arguments = arguments.into_iter();
    while let Some(argument) = arguments.next() {
        if argument == "--test-player" {
            return arguments
                .next()
                .and_then(|value| value.parse::<u8>().ok())
                .filter(|player| (1..=4).contains(player));
        }
    }
    None
}

fn test_server_override_from_args(arguments: impl IntoIterator<Item = String>) -> Option<String> {
    let mut arguments = arguments.into_iter();
    while let Some(argument) = arguments.next() {
        if argument == "--test-server-url" {
            return arguments
                .next()
                .filter(|url| is_loopback_websocket_url(url));
        }
    }
    None
}

fn is_loopback_websocket_url(candidate: &str) -> bool {
    let Some(authority) = candidate.strip_prefix("ws://") else {
        return false;
    };
    let Some((host, port)) = authority.rsplit_once(':') else {
        return false;
    };
    matches!(host, "127.0.0.1" | "localhost")
        && !port.is_empty()
        && port.bytes().all(|byte| byte.is_ascii_digit())
        && port.parse::<u16>().is_ok_and(|value| value != 0)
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
        .map_err(|error| format!("Could not save client settings: {error}"))?;
    persist_dolphin_settings(&state.settings)
}

#[tauri::command]
fn configure_dolphin(app: tauri::AppHandle, state: State<'_, DolphinProcessState>) -> Result<(), String> {
    let mut active = state.0.lock().map_err(|e| e.to_string())?;
    if active.is_some() { return Err("Dolphin is already running".into()); }
    let mut command = bundled_dolphin::command(&bundled_dolphin_path()?)?;
    command.arg("--brawlback-controller-settings");
    let mut child = command.spawn().map_err(|e| e.to_string())?;
    let stop = Arc::new(AtomicU8::new(STOP_NONE));
    *active = Some(ActiveDolphinProcess { id: "configure".into(), stop_request: stop.clone(),
        lifecycle_log_path: bundled_dolphin::user_directory()?.join("Logs/brawlback-process-lifecycle.log") });
    thread::spawn(move || {
        loop {
            if stop.load(Ordering::Acquire) != STOP_NONE { let _ = child.kill(); let _ = child.wait(); break; }
            match child.try_wait() {
                Ok(None) => thread::sleep(Duration::from_millis(100)),
                _ => { let _ = child.wait(); break; }
            }
        }
        if let Ok(mut active) = app.state::<DolphinProcessState>().0.lock() {
            if active.as_ref().is_some_and(|p| p.id == "configure") { active.take(); }
        }
    });
    Ok(())
}

#[tauri::command]
async fn refresh_dolphin_game_list(
    app: tauri::AppHandle,
    other_games_path: String,
    brawl_iso_path: String,
    extra_game_files: Vec<String>,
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

        let mut command = bundled_dolphin::command(&executable)?;
        command.arg("--brawlback-game-list").arg(&output_path);
        if !other_games_path.is_empty() {
            command.arg("--brawlback-game-path").arg(&other_games_path);
        }
        if !brawl_iso_path.is_empty() {
            command.arg("--brawlback-game-file").arg(&brawl_iso_path);
        }
        // A moved or deleted disc drops out of the list instead of failing the whole refresh.
        for file in extra_game_files
            .iter()
            .filter(|file| Path::new(file).is_file())
        {
            command.arg("--brawlback-game-file").arg(file);
        }
        // Dolphin reads a launcher's banner from the .png beside it, so configs' own launchers
        // are listed too; the game picker shows them under their config.
        if let Ok(roots) = game_config_roots() {
            for file in game_config::config_launcher_files(&roots) {
                command.arg("--brawlback-game-file").arg(file);
            }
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

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ManagedLaunchRequest {
    assignment: MatchAssignmentV1,
    save_replays: bool,
    enable_deep_logging: bool,
    enable_netplay_replays: bool,
    enable_random_inputs: bool,
    remote_ram_match: bool,
    disable_project_plus_music: bool,
    start_fullscreen: bool,
    aspect_ratio: u8,
    video_backend: String,
    internal_resolution: u8,
    latency_override_enabled: bool,
    latency_override_delay: u32,
    base_disc_path: String,
    project_plus_sd_path: String,
    gamecube_memory_card_path: String,
    wii_nand_path: String,
    custom_game_path: String,
    custom_game_id: String,
    custom_game_revision: u16,
    custom_game_platform: u8,
}

fn validate_managed_launch_request(request: &ManagedLaunchRequest) -> Result<(), String> {
    validate_match_contract_version(request.assignment.contract_version)?;
    if request.assignment.event_type != "match_found" || request.assignment.frame_boundary > 5 {
        return Err("The matchmaking assignment is invalid".into());
    }
    Ok(())
}

pub fn validate_managed_launch_request_file(path: &Path) -> Result<(), String> {
    let encoded =
        fs::read(path).map_err(|error| format!("Could not read {}: {error}", path.display()))?;
    let request: ManagedLaunchRequest = serde_json::from_slice(&encoded)
        .map_err(|error| format!("The launch_dolphin request is invalid: {error}"))?;
    validate_managed_launch_request(&request)
}

fn prepare_managed_launch_ticket(
    request: ManagedLaunchRequest,
    status_path: &Path,
    replay_output_path: &Path,
) -> Result<ManagedLaunchTicketV1, String> {
    validate_managed_launch_request(&request)?;
    let ManagedLaunchRequest {
        assignment,
        save_replays,
        enable_deep_logging,
        enable_netplay_replays,
        enable_random_inputs,
        remote_ram_match,
        disable_project_plus_music,
        start_fullscreen,
        aspect_ratio,
        video_backend,
        internal_resolution,
        latency_override_enabled,
        latency_override_delay,
        base_disc_path,
        project_plus_sd_path,
        mut gamecube_memory_card_path,
        mut wii_nand_path,
        custom_game_path,
        custom_game_id,
        custom_game_revision,
        custom_game_platform,
    } = request;
    let mut ticket = ManagedLaunchTicketV1::from(assignment);
    if aspect_ratio > 5 {
        return Err("The selected aspect ratio is invalid".into());
    }
    if !matches!(video_backend.as_str(), "D3D" | "D3D12" | "Vulkan" | "OGL") {
        return Err("The selected video backend is invalid".into());
    }
    if !(1..=12).contains(&internal_resolution) {
        return Err("The selected internal resolution is invalid".into());
    }
    if latency_override_enabled && latency_override_delay > 60 {
        return Err("The latency override is invalid".into());
    }
    if ticket
        .rollback_window_override
        .is_some_and(|value| !(1..=10).contains(&value))
    {
        return Err("The negotiated rollback window is invalid".into());
    }

    ticket.enable_deep_logging = enable_deep_logging;
    ticket.enable_netplay_replays = enable_netplay_replays;
    ticket.enable_random_inputs = enable_random_inputs;
    ticket.remote_ram_match = remote_ram_match;
    ticket.disable_project_plus_music = disable_project_plus_music;
    ticket.aspect_ratio = aspect_ratio;
    ticket.video_backend = video_backend;
    ticket.internal_resolution = internal_resolution;
    if latency_override_enabled {
        ticket.input_delay_override = Some(latency_override_delay);
    }

    // Every peer derives the boot file and its identity from the same game key, so they launch the
    // same configuration. Launchers keep the default Wii platform; discs report their own.
    let launch = resolve_launch_game(
        &load_game_configs()?,
        &ticket.game,
        &custom_game_path,
        &custom_game_id,
        custom_game_revision,
    )?;
    if ticket.game.starts_with("dolphin:") {
        ticket.game_platform = custom_game_platform;
    }
    ticket.game_path = launch.game_path.to_string_lossy().into_owned();
    ticket.game_id = launch.game_id.clone();
    ticket.game_revision = launch.revision;
    if let Some(config) = &launch.config {
        let paths = config_launch_paths(
            config,
            &project_plus_sd_path,
            &base_disc_path,
            &mut gamecube_memory_card_path,
            &mut wii_nand_path,
        )?;
        ticket.gecko_codes_path = paths.gecko_codes_path;
        ticket.sd_card_path = paths.sd_card_path;
        ticket.base_disc_path = paths.base_disc_path;
        ticket.wii_save_data_bin_path = paths.wii_save_data_bin_path;
        ticket.replay_game_name = paths.replay_game_name;
        ticket.sd_card_identity = paths.sd_card_identity;
    }
    apply_online_game_save(
        &launch,
        ticket.game_platform,
        &mut gamecube_memory_card_path,
        &mut wii_nand_path,
    )?;
    if !gamecube_memory_card_path.is_empty() {
        validate_save_path("gamecube".into(), gamecube_memory_card_path.clone())?;
    }
    if !wii_nand_path.is_empty() {
        validate_save_path("wii".into(), wii_nand_path.clone())?;
    }
    if !gamecube_memory_card_path.is_empty() && !wii_nand_path.is_empty() {
        return Err(
            "A managed launch cannot use a GameCube memory card and Wii NAND override together"
                .into(),
        );
    }

    ticket.status_path = status_path.to_string_lossy().into_owned();
    ticket.replay_output_path = replay_output_path.to_string_lossy().into_owned();
    ticket.save_replays = save_replays;
    ticket.start_fullscreen = start_fullscreen;
    ticket.gamecube_memory_card_path = gamecube_memory_card_path;
    ticket.wii_nand_path = wii_nand_path;
    finalize_managed_launch_ticket(&mut ticket)?;
    Ok(ticket)
}

pub fn build_managed_ticket_from_launch_request_file(
    input_path: &Path,
    output_path: &Path,
) -> Result<(), String> {
    let encoded = fs::read(input_path)
        .map_err(|error| format!("Could not read {}: {error}", input_path.display()))?;
    let request: ManagedLaunchRequest = serde_json::from_slice(&encoded)
        .map_err(|error| format!("The launch_dolphin request is invalid: {error}"))?;
    let directory = output_path
        .parent()
        .ok_or_else(|| "The ticket output path has no parent directory".to_string())?;
    let status_path = output_path.with_extension("status.json");
    let ticket = prepare_managed_launch_ticket(request, &status_path, directory)?;
    publish_launch_ticket(output_path, &ticket)
}

#[tauri::command]
fn launch_dolphin(
    app: tauri::AppHandle,
    process_state: State<'_, DolphinProcessState>,
    request: ManagedLaunchRequest,
) -> Result<(), String> {
    // Serialize the complete prepare/write/spawn transition. A second request must not publish an
    // orphan ticket while another managed Dolphin is already active.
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
    let match_id = request.assignment.match_id.clone();
    let player_id = request.assignment.player_id.clone();
    let ticket_dir = app
        .path()
        .app_cache_dir()
        .map_err(|error| error.to_string())?
        .join("tickets");
    fs::create_dir_all(&ticket_dir).map_err(|error| error.to_string())?;
    // Portable client instances share the OS cache directory. Each Dolphin needs its own one-shot
    // ticket, so key the filename by both match and player rather than letting peers race on one
    // match-wide file.
    let launch_suffix = unique_launch_suffix()?;
    let ticket_path = ticket_dir.join(format!("{}-{}-{launch_suffix}.json", match_id, player_id));
    let status_path = ticket_dir.join(format!(
        "{}-{}-{launch_suffix}.status.json",
        match_id, player_id
    ));
    let replay_output_path = replay_root()?;
    seed_launch_game_save(&resolve_launch_game(
        &load_game_configs()?,
        &request.assignment.game,
        &request.custom_game_path,
        &request.custom_game_id,
        request.custom_game_revision,
    )?)?;
    let ticket = prepare_managed_launch_ticket(request, &status_path, &replay_output_path)?;
    let _ = fs::remove_file(&status_path);
    publish_launch_ticket(&ticket_path, &ticket)?;
    let executable = bundled_dolphin_path()?;

    let dolphin_log_dir = bundled_dolphin::user_directory()?.join("Logs");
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

    let mut command = bundled_dolphin::command(&executable)?;
    command.arg("--batch");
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
        let mut last_status_sequence = 0;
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
                    if status.schema_version == 1
                        && status.match_id == match_id
                        && status.sequence > last_status_sequence
                    {
                        last_status_sequence = status.sequence;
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
                if status.schema_version == 1
                    && status.match_id == match_id
                    && status.sequence > last_status_sequence
                {
                    last_status_sequence = status.sequence;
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

        if last_status != "started" && last_status != "failed" && last_status != "stopped" {
            let _ = app.emit(
                "dolphin-status",
                DolphinStatus {
                    schema_version: 1,
                    match_id: match_id.clone(),
                    sequence: last_status_sequence.saturating_add(1),
                    state: "failed".into(),
                    reason: "Dolphin closed before the game started".into(),
                    error_code: Some("process_exited_before_start".into()),
                    process_id: None,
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

fn stop_active_dolphin_for_client_exit(app: &tauri::AppHandle) {
    let active = app
        .state::<DolphinProcessState>()
        .0
        .lock()
        .ok()
        .and_then(|process| process.as_ref().cloned());
    let Some(active) = active else {
        return;
    };

    append_dolphin_lifecycle_log(
        &active.lifecycle_log_path,
        "Brawlback client is exiting; requesting Dolphin shutdown",
    );
    active.stop_request.store(STOP_LEAVE, Ordering::Release);
    for _ in 0..120 {
        let stopped = app
            .state::<DolphinProcessState>()
            .0
            .lock()
            .map(|process| {
                process
                    .as_ref()
                    .is_none_or(|process| process.id != active.id)
            })
            .unwrap_or(true);
        if stopped {
            return;
        }
        thread::sleep(Duration::from_millis(25));
    }
    append_dolphin_lifecycle_log(
        &active.lifecycle_log_path,
        "Timed out waiting for Dolphin shutdown during client exit",
    );
}

#[tauri::command]
fn launch_offline_game(
    app: tauri::AppHandle,
    process_state: State<'_, DolphinProcessState>,
    request: OfflineLaunchRequest,
) -> Result<String, String> {
    // Keep ticket publication and process creation in one serialized lifecycle transition.
    let active = process_state
        .0
        .lock()
        .map_err(|_| "Dolphin process state is unavailable".to_string())?;
    if active.is_some() {
        return Err("Dolphin is already running".into());
    }
    let executable = bundled_dolphin_path()?;
    let launch = resolve_launch_game(
        &load_game_configs()?,
        &request.game,
        &request.custom_game_path,
        &request.custom_game_id,
        request.custom_game_revision,
    )?;
    // Offline play uses Dolphin's own save folder, so a game config's save must be seeded there.
    seed_launch_game_save(&launch)?;
    // That folder is the save offline, so the save paths a match would use are dropped.
    let paths = match &launch.config {
        Some(config) if config.category == game_config::GameConfigType::BrawlMod => {
            config_launch_paths(
                config,
                &request.project_plus_sd_path,
                &request.base_disc_path,
                &mut String::new(),
                &mut String::new(),
            )?
        }
        _ => ConfigLaunchPaths::default(),
    };

    let launch_id = format!("offline-{}", unique_launch_suffix()?);
    let ticket_dir = app
        .path()
        .app_cache_dir()
        .map_err(|error| error.to_string())?
        .join("tickets");
    fs::create_dir_all(&ticket_dir).map_err(|error| error.to_string())?;
    let ticket_path = ticket_dir.join(format!("{launch_id}.json"));
    let status_path = ticket_dir.join(format!("{launch_id}.status.json"));
    let _ = fs::remove_file(&status_path);
    let ticket = prepare_offline_launch_ticket(
        request,
        launch_id.clone(),
        status_path.to_string_lossy().into_owned(),
        &launch,
        paths,
    )?;
    publish_launch_ticket(&ticket_path, &ticket)?;

    spawn_ticketed_dolphin(
        app,
        active,
        &executable,
        "offline",
        launch_id.clone(),
        ticket_path,
        status_path,
    )?;
    Ok(launch_id)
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
    disable_project_plus_music: bool,
    base_disc_path: String,
    project_plus_sd_path: String,
    custom_game_path: String,
    custom_game_id: String,
    custom_game_revision: u16,
    custom_game_platform: u8,
    controller_tag: String,
    controller_profile: String,
) -> Result<(), String> {
    // Keep ticket publication and process creation in one serialized lifecycle transition.
    let active = process_state
        .0
        .lock()
        .map_err(|_| "Dolphin process state is unavailable".to_string())?;
    if active.is_some() {
        return Err("Dolphin is already running".into());
    }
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
    let launch = resolve_launch_game(
        &load_game_configs()?,
        &game,
        &custom_game_path,
        &custom_game_id,
        custom_game_revision,
    )?;
    let mut gamecube_memory_card_path = String::new();
    let mut wii_nand_path = String::new();
    let paths = match &launch.config {
        Some(config) => config_launch_paths(
            config,
            &project_plus_sd_path,
            &base_disc_path,
            &mut gamecube_memory_card_path,
            &mut wii_nand_path,
        )?,
        None => ConfigLaunchPaths::default(),
    };
    // A replay starts from the save its match did: the online copy, never Dolphin's own folder.
    seed_launch_game_save(&launch)?;
    let platform = if game.starts_with("dolphin:") {
        custom_game_platform
    } else {
        default_wii_platform()
    };
    apply_online_game_save(
        &launch,
        platform,
        &mut gamecube_memory_card_path,
        &mut wii_nand_path,
    )?;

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
    let launch_id = format!("replay-{}", unique_launch_suffix()?);
    let ticket_dir = app
        .path()
        .app_cache_dir()
        .map_err(|error| error.to_string())?
        .join("tickets");
    fs::create_dir_all(&ticket_dir).map_err(|error| error.to_string())?;
    let ticket_path = ticket_dir.join(format!("{launch_id}.json"));
    let status_path = ticket_dir.join(format!("{launch_id}.status.json"));
    let _ = fs::remove_file(&status_path);
    let replay_path = replay.to_string_lossy().into_owned();
    let status_path_text = status_path.to_string_lossy().into_owned();
    let ticket = prepare_replay_launch_ticket(
        ReplayTicketRequest {
            native_replay: is_bin,
            launch_id: launch_id.clone(),
            game,
            replay_path,
            status_path: status_path_text,
            start_fullscreen,
            aspect_ratio,
            video_backend: video_backend.clone(),
            internal_resolution,
            disable_project_plus_music,
            controller_tag,
            controller_profile,
        },
        &launch,
        paths,
        gamecube_memory_card_path,
        wii_nand_path,
    )?;
    publish_launch_ticket(&ticket_path, &ticket)?;

    spawn_ticketed_dolphin(
        app,
        active,
        &executable,
        "replay",
        launch_id,
        ticket_path,
        status_path,
    )
}

/// Starts Dolphin on a published ticket and watches it until it exits. The caller hands over the
/// process lock it published the ticket under, so publishing and spawning stay one transition.
fn spawn_ticketed_dolphin(
    app: tauri::AppHandle,
    mut active: std::sync::MutexGuard<'_, Option<ActiveDolphinProcess>>,
    executable: &Path,
    kind: &str,
    launch_id: String,
    ticket_path: PathBuf,
    status_path: PathBuf,
) -> Result<(), String> {
    let lifecycle_log = bundled_dolphin::user_directory()?.join("Logs")
        .join("brawlback-process-lifecycle.log");
    append_dolphin_lifecycle_log(
        &lifecycle_log,
        &format!("{kind} launch requested id={launch_id}"),
    );
    let mut command = bundled_dolphin::command(&executable)?;
    command.arg("--batch");
    let mut child = command
        .arg("--brawlback-ticket")
        .arg(&ticket_path)
        .spawn()
        .map_err(|error| {
            let _ = fs::remove_file(&ticket_path);
            format!("Could not launch Dolphin: {error}")
        })?;
    append_dolphin_lifecycle_log(
        &lifecycle_log,
        &format!("{kind} process spawned id={launch_id} pid={}", child.id()),
    );
    let stop_request = Arc::new(AtomicU8::new(STOP_NONE));
    *active = Some(ActiveDolphinProcess {
        id: launch_id.clone(),
        stop_request: Arc::clone(&stop_request),
        lifecycle_log_path: lifecycle_log.clone(),
    });
    drop(active);

    let kind = kind.to_string();
    thread::spawn(move || {
        let exit = loop {
            if stop_request.load(Ordering::Acquire) != STOP_NONE {
                append_dolphin_lifecycle_log(
                    &lifecycle_log,
                    "client stop request observed; issuing OS process kill",
                );
                let _ = child.kill();
                break child.wait().ok();
            }
            match child.try_wait() {
                Ok(Some(status)) => break Some(status),
                Ok(None) => thread::sleep(Duration::from_millis(100)),
                Err(error) => {
                    append_dolphin_lifecycle_log(
                        &lifecycle_log,
                        &format!("{kind} process monitor failed error={error}"),
                    );
                    break None;
                }
            }
        };
        append_dolphin_lifecycle_log(
            &lifecycle_log,
            &format!("{kind} process exited id={launch_id} status={exit:?}"),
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

fn app_context() -> tauri::Context<tauri::Wry> {
    tauri::generate_context!()
}


/// Discord Rich Presence code
#[derive(Default)]
struct DiscordIpcState(Mutex<Option<DiscordIpcClient>>);

#[tauri::command]
async fn set_discord_ipc(
    state: State<'_, DiscordIpcState>,
    details: String,
    activity_state: String,
    started_at: i64,
) -> Result<(), String> {
    let Some(client_id) = option_env!("BRAWLBACK_DISCORD_CLIENT_ID") else {
        append_client_log(
            "discord",
            "RPC was requested, but BRAWLBACK_DISCORD_CLIENT_ID was not set at build time",
        );
        return Ok(());
    };
    let client_id = client_id.trim();
    if client_id.is_empty() {
        append_client_log("discord", "RPC is disabled because the Discord application ID is empty");
        return Ok(());
    }
    if !client_id.chars().all(|character| character.is_ascii_digit()) {
        let message = "BRAWLBACK_DISCORD_CLIENT_ID must contain only decimal digits";
        append_client_log("discord", message);
        return Err(message.into());
    }

    let mut guard = state.0.lock().map_err(|_| "Discord RPC state is unavailable".to_string())?;
    if guard.is_none() {
        let mut client = DiscordIpcClient::new(client_id);
        if let Err(error) = client.connect() {
            let message = format!("Could not connect to the Discord desktop RPC service: {error:?}");
            append_client_log("discord", &message);
            return Err(message);
        }
        append_client_log("discord", "Connected to the Discord desktop RPC service");
        *guard = Some(client);
    }

    let payload = activity::Activity::new()
        .details(details.chars().take(128).collect::<String>())
        .state(activity_state.chars().take(128).collect::<String>())
        .timestamps(activity::Timestamps::new().start(started_at));

    let result = match guard.as_mut() {
        Some(client) => client.set_activity(payload),
        None => return Err("Discord RPC connection was not initialized".into()),
    };
    if let Err(error) = result {
        let message = format!("Could not publish Discord Rich Presence activity: {error:?}");
        append_client_log("discord", &message);
        if let Some(mut client) = guard.take() {
            let _ = client.close();
        }
        return Err(message);
    }
    append_client_log("discord", "Rich Presence activity successfully published");
    Ok(())
}

#[tauri::command]
fn clear_discord_ipc(state: State<'_, DiscordIpcState>) -> Result<(), String> {
    let mut guard = state.0.lock().map_err(|_| "Discord IPC state is unavailable".to_string())?;
    if let Some(mut client) = guard.take() {
        let _ = client.clear_activity();
        let _ = client.close();
    }
    append_client_log("discord", "Rich Presence cleared");
    Ok(())
}

// The folder Tauri's app_local_data_dir() resolves to (tauri.conf.json sets no
// appDirectoriesOverride), worked out before the Tauri app exists.
fn client_data_directory(identifier: &str) -> Result<PathBuf, String> {
    dirs::data_local_dir()
        .map(|directory| directory.join(identifier).join("Client"))
        .ok_or_else(|| "Could not find the local application data folder".to_string())
}

// A `--test-player` run keeps its data, logs included, beside the executable.
fn client_data_directory_for_this_run(identifier: &str) -> Result<PathBuf, String> {
    if test_player_number_from_args(std::env::args()).is_some() {
        executable_directory()
    } else {
        client_data_directory(identifier)
    }
}

fn prepare_client(identifier: &str) -> Result<(), String> {
    bundled_dolphin::initialize()?;
    ensure_dolphin_file_logging()?;
    if test_player_number_from_args(std::env::args()).is_none() {
        let legacy = client_directory()?;
        let data = client_data_directory_for_this_run(identifier)?;
        migrate_client_data(&legacy, &data)?;
        let bundled_configs = legacy.join(game_config::BUNDLED_ROOT_NAME);
        let _ = CLIENT_PATHS.set(ClientPaths { data, bundled_configs });
    }
    Ok(())
}

// Runs before Tauri starts. An error from Tauri's setup hook becomes a panic, and release builds on
// Windows have no console, so the client would close without saying why. A blocking message box
// cannot be shown from inside Tauri on Linux either: GTK already runs on the main thread there.
fn report_startup_failure(identifier: &str, error: &str) {
    let data = client_data_directory_for_this_run(identifier).ok();
    report_startup_failure_at(data.as_deref(), error, |text| {
        rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Error)
            .set_title("Brawlback could not start")
            .set_description(text)
            .set_buttons(rfd::MessageButtons::Ok)
            .show();
    });
}

fn report_startup_failure_at(data: Option<&Path>, error: &str, show: impl FnOnce(&str)) {
    eprintln!("Brawlback could not start: {error}");
    let mut text = error.to_string();
    if let Some(data) = data.filter(|data| append_client_log_in(data, "startup", error)) {
        text.push_str(&format!(
            "\n\nThis message is also in the client log in {}",
            data.join("Logs").display()
        ));
    }
    show(&text);
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let context = app_context();
    let identifier = context.config().identifier.clone();
    if let Err(error) = prepare_client(&identifier) {
        report_startup_failure(&identifier, &error);
        std::process::exit(1);
    }
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|_app| {
            // Create the diagnostic file before the WebView starts. If WebKit itself fails during
            // initialization, relying on React's first effect would leave no client log at all.
            append_client_log("app", "native launcher initialized");
            Ok(())
        })
        .manage(DolphinProcessState::default())
        .manage(DiscordIpcState::default())
        .manage(updater::UpdateState::default())
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                if updater::install_on_close(window.app_handle()) { api.prevent_close(); }
            }
        })
        .invoke_handler(tauri::generate_handler![
            bundled_dolphin::open_dolphin_user_directory,
            open_client_data_directory,
            load_client_state,
            test_server_override,
            test_player_number,
            save_client_state,
            validate_setup_file,
            bundled_sd_card_path,
            import_bundled_sd_card,
            validate_save_path,
            configure_dolphin,
            refresh_dolphin_game_list,
            resolve_match_session_config,
            resolve_game_hash,
            hash_disc,
            list_game_configs,
            read_game_config,
            save_game_config,
            delete_game_config,
            search_game_titles,
            import_game_config,
            export_game_config,
            cancel_game_config_export,
            launch_dolphin,
            launch_offline_game,
            stop_dolphin,
            list_replays,
            launch_replay,
            open_external_url,
            authenticate_with_workos,
            updater::check_client_update,
            updater::install_client_update,
            updater::update_policy,
            updater::previous_update_result,
            updater::release_notes,
            start_peer_ping,
            client_runtime_info,
            write_client_log,
            detect_connection_type,
            set_discord_ipc,
            clear_discord_ipc,
            export_client_logs,
            detect_connection_type
        ])
        .build(context)
        .expect("error while building Brawlback client");
    app.run(|app, event| {
        if let tauri::RunEvent::ExitRequested { code, api, .. } = event {
            if code.is_none() && updater::install_on_close(app) { api.prevent_exit(); }
            else {
                if let Some(ipc) = app.try_state::<DiscordIpcState>() {
                    let _ = clear_discord_ipc(ipc);
                }
                stop_active_dolphin_for_client_exit(app);
            }
        }
    });
}
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use rand::RngCore;

#[cfg(test)]
mod data_migration_tests {
    use super::*;

    #[test]
    fn startup_failure_is_logged_and_shown_instead_of_exiting_silently() {
        let root = tempfile::tempdir().unwrap();
        let mut shown = String::new();
        report_startup_failure_at(Some(root.path()), "Could not find a complete Dolphin folder", |text| {
            shown = text.to_string()
        });
        let log = fs::read_to_string(root.path().join("Logs/brawlback-client.log")).unwrap();
        assert!(log.contains("[startup] Could not find a complete Dolphin folder"));
        assert!(shown.contains("Could not find a complete Dolphin folder"));
        assert!(shown.contains(&root.path().join("Logs").display().to_string()));
    }

    #[test]
    fn startup_failure_does_not_point_at_a_log_it_could_not_write() {
        let root = tempfile::tempdir().unwrap();
        let not_a_directory = root.path().join("file");
        fs::write(&not_a_directory, b"").unwrap();
        let mut shown = String::new();
        report_startup_failure_at(Some(&not_a_directory), "reason", |text| shown = text.to_string());
        assert_eq!(shown, "reason");
    }

    #[test]
    fn dolphin_file_logging_is_enabled_for_a_fresh_cross_platform_profile() {
        let root = std::env::temp_dir().join(format!(
            "brawlback-logger-settings-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        ensure_dolphin_file_logging_at(&root).unwrap();
        let logger = fs::read_to_string(root.join("Config/Logger.ini")).unwrap();
        assert!(logger.contains("WriteToFile = True"));
        assert!(logger.contains("NETPLAY = True"));
        assert!(logger.contains("CORE = True"));
        assert!(logger.contains("Controller Interface = True"));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn migration_preserves_existing_data_and_is_repeatable() {
        let root = std::env::temp_dir().join(format!("brawlback-client-migration-{}-{}", std::process::id(), SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));
        let legacy = root.join("legacy");
        let managed = root.join("managed");
        fs::create_dir_all(legacy.join("UserGameConfigs/custom")).unwrap();
        fs::create_dir_all(managed.join("UserGameConfigs/custom")).unwrap();
        fs::write(legacy.join("brawlback-client.json"), "portable settings").unwrap();
        fs::write(managed.join("brawlback-client.json"), "managed settings").unwrap();
        fs::write(legacy.join("UserGameConfigs/custom/game.json"), "original config").unwrap();
        fs::write(managed.join("UserGameConfigs/custom/game.json"), "edited config").unwrap();
        fs::create_dir_all(legacy.join("Replays")).unwrap();
        fs::write(legacy.join("Replays/game.npr"), "replay").unwrap();
        migrate_client_data(&legacy, &managed).unwrap();
        assert_eq!(fs::read_to_string(managed.join("brawlback-client.json")).unwrap(), "managed settings");
        assert_eq!(fs::read_to_string(managed.join("UserGameConfigs/custom/game.json")).unwrap(), "edited config");
        assert_eq!(fs::read_to_string(managed.join("Replays/game.npr")).unwrap(), "replay");
        fs::remove_file(managed.join("Replays/game.npr")).unwrap();
        migrate_client_data(&legacy, &managed).unwrap();
        assert!(!managed.join("Replays/game.npr").exists());
        assert!(legacy.join("Replays/game.npr").exists());
        fs::remove_dir_all(root).unwrap();
    }
}
