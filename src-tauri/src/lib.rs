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
        atomic::{AtomicU8, Ordering},
        Arc, Mutex, OnceLock,
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tauri::{Emitter, Manager, State};
use netdev::interface::types::InterfaceType;

static CLIENT_LOG_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

fn append_client_log(category: &str, message: &str) {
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
    let Ok(executable) = std::env::current_exe() else {
        return;
    };
    let Some(directory) = executable.parent() else {
        return;
    };
    let log_directory = directory.join("Logs");
    if fs::create_dir_all(&log_directory).is_err() {
        return;
    }
    let _guard = CLIENT_LOG_LOCK.get_or_init(|| Mutex::new(())).lock().ok();
    let timestamp_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    if let Ok(mut file) = OpenOptions::new()
        .create(true)
        .append(true)
        .open(log_directory.join("brawlback-client.log"))
    {
        let _ = writeln!(
            file,
            "{timestamp_ms} [{}] {}",
            sanitize(category, 48),
            sanitize(message, 2048)
        );
    }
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

#[tauri::command]
fn client_runtime_info() -> Result<ClientRuntimeInfo, String> {
    let executable = std::env::current_exe()
        .map_err(|error| format!("Could not locate the running client: {error}"))?;
    let install_directory = executable
        .parent()
        .ok_or_else(|| "Could not locate the client installation directory".to_string())?;
    let update_error_path = install_directory.join(".brawlback-update-error.txt");
    let previous_update_error = fs::read_to_string(&update_error_path)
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

#[derive(Clone)]
struct PreparedClientUpdate {
    archive_path: PathBuf,
    work_directory: PathBuf,
}

#[derive(Default)]
struct ClientUpdateState(Mutex<Option<PreparedClientUpdate>>);

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ClientUpdateProgress {
    downloaded: u64,
    total: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ClientUpdaterConfig {
    parent_pid: u32,
    install_directory: String,
    archive_path: String,
    work_directory: String,
    executable_name: String,
    transaction_id: String,
}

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

fn open_system_url(url: &str) -> Result<(), String> {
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
    open_system_url(authorize.as_str())?;

    let deadline = Instant::now() + Duration::from_secs(180);
    let code = loop {
        if Instant::now() >= deadline {
            return Err("Authentication timed out".into());
        }
        match listener.accept() {
            Ok((mut stream, _)) => {
                let mut request = [0u8; 16 * 1024];
                let count = stream
                    .read(&mut request)
                    .map_err(|error| error.to_string())?;
                let first_line = String::from_utf8_lossy(&request[..count])
                    .lines()
                    .next()
                    .unwrap_or("")
                    .to_string();
                let target = first_line.split_whitespace().nth(1).unwrap_or("");
                let callback = url::Url::parse(&format!("http://127.0.0.1{target}"))
                    .map_err(|_| "Invalid authentication callback".to_string())?;
                let parameters: HashMap<String, String> =
                    callback.query_pairs().into_owned().collect();
                let valid_state = parameters.get("state").is_some_and(|value| value == &state);
                let outcome = if callback.path() != "/auth/callback" || !valid_state {
                    Err("Authentication callback validation failed".to_string())
                } else if let Some(error) = parameters
                    .get("error_description")
                    .or_else(|| parameters.get("error"))
                {
                    Err(error.clone())
                } else {
                    parameters
                        .get("code")
                        .cloned()
                        .ok_or_else(|| "Authentication code was missing".to_string())
                };
                let body = if outcome.is_ok() {
                    "Authentication complete. You can return to Brawlback."
                } else {
                    "Authentication failed. You can return to Brawlback."
                };
                let response = format!("HTTP/1.1 200 OK\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body);
                let _ = stream.write_all(response.as_bytes());
                break outcome?;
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
}

#[tauri::command]
async fn authenticate_with_workos(mode: String) -> Result<WorkOSAuthResult, String> {
    tauri::async_runtime::spawn_blocking(move || authenticate_with_workos_blocking(&mode))
        .await
        .map_err(|error| format!("Authentication task failed: {error}"))?
}

#[tauri::command]
async fn download_client_update(
    app: tauri::AppHandle,
    update_state: State<'_, ClientUpdateState>,
    download_url: String,
    sha256: String,
    size: u64,
) -> Result<(), String> {
    const MAX_UPDATE_SIZE: u64 = 2 * 1024 * 1024 * 1024;
    if size == 0 || size > MAX_UPDATE_SIZE {
        return Err("The update has an invalid size".into());
    }

    let expected_hash = sha256.trim().to_ascii_lowercase();
    if expected_hash.len() != 64 || !expected_hash.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err("The update has an invalid SHA-256 value".into());
    }

    let parsed_url = reqwest::Url::parse(download_url.trim())
        .map_err(|error| format!("The update URL is invalid: {error}"))?;
    if !matches!(parsed_url.scheme(), "http" | "https") {
        return Err("The update URL must use HTTP or HTTPS".into());
    }

    if let Some(previous) = update_state
        .0
        .lock()
        .map_err(|_| "The update state is unavailable".to_string())?
        .take()
    {
        let _ = fs::remove_dir_all(previous.work_directory);
    }

    let transaction_id = format!(
        "{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |duration| duration.as_millis())
    );
    let work_directory = std::env::temp_dir().join(format!("brawlback-update-{transaction_id}"));
    let archive_path = work_directory.join("update.zip");
    let partial_path = work_directory.join("update.zip.part");
    fs::create_dir_all(&work_directory)
        .map_err(|error| format!("Could not prepare the update directory: {error}"))?;

    let app_for_download = app.clone();
    let work_for_download = work_directory.clone();
    let archive_for_download = archive_path.clone();
    let result = tauri::async_runtime::spawn_blocking(move || -> Result<(), String> {
        let download_result = (|| {
            let client = reqwest::blocking::Client::builder()
                .connect_timeout(Duration::from_secs(15))
                .timeout(Duration::from_secs(15 * 60))
                .build()
                .map_err(|error| format!("Could not initialize the update download: {error}"))?;
            let mut response = client
                .get(parsed_url)
                .send()
                .and_then(reqwest::blocking::Response::error_for_status)
                .map_err(|error| format!("Could not download the update: {error}"))?;
            if let Some(content_length) = response.content_length() {
                if content_length != size {
                    return Err(format!(
                        "The update server returned {content_length} bytes, but the manifest expects {size}"
                    ));
                }
            }

            let mut output = File::create(&partial_path)
                .map_err(|error| format!("Could not create the update file: {error}"))?;
            let mut hasher = Sha256::new();
            let mut downloaded = 0u64;
            let mut buffer = [0u8; 64 * 1024];
            let mut last_progress = Instant::now() - Duration::from_secs(1);
            loop {
                let read = response
                    .read(&mut buffer)
                    .map_err(|error| format!("The update download was interrupted: {error}"))?;
                if read == 0 {
                    break;
                }
                downloaded = downloaded.saturating_add(read as u64);
                if downloaded > size {
                    return Err("The downloaded update is larger than the manifest declares".into());
                }
                output
                    .write_all(&buffer[..read])
                    .map_err(|error| format!("Could not save the update: {error}"))?;
                hasher.update(&buffer[..read]);
                if last_progress.elapsed() >= Duration::from_millis(50) || downloaded == size {
                    let _ = app_for_download.emit(
                        "client-update-progress",
                        ClientUpdateProgress {
                            downloaded,
                            total: size,
                        },
                    );
                    last_progress = Instant::now();
                }
            }
            output
                .sync_all()
                .map_err(|error| format!("Could not finish saving the update: {error}"))?;
            if downloaded != size {
                return Err(format!(
                    "The update download is incomplete ({downloaded} of {size} bytes)"
                ));
            }
            let actual_hash = format!("{:x}", hasher.finalize());
            if actual_hash != expected_hash {
                return Err("The update failed its SHA-256 verification".into());
            }
            fs::rename(&partial_path, &archive_for_download)
                .map_err(|error| format!("Could not finalize the update download: {error}"))?;
            Ok(())
        })();
        if download_result.is_err() {
            let _ = fs::remove_dir_all(&work_for_download);
        }
        download_result
    })
    .await
    .map_err(|error| format!("The update download task failed: {error}"))?;
    result?;

    *update_state
        .0
        .lock()
        .map_err(|_| "The update state is unavailable".to_string())? = Some(PreparedClientUpdate {
        archive_path,
        work_directory,
    });
    Ok(())
}

#[cfg(target_os = "windows")]
const WINDOWS_CLIENT_UPDATER: &str = r#"
param([switch]$Elevated, [switch]$TestMode)
$ErrorActionPreference = 'Stop'
$configPath = Join-Path $PSScriptRoot 'update.json'
$config = Get-Content -LiteralPath $configPath -Raw | ConvertFrom-Json
$install = [System.IO.Path]::GetFullPath([string]$config.installDirectory)
$work = [System.IO.Path]::GetFullPath([string]$config.workDirectory)
$archive = [System.IO.Path]::GetFullPath([string]$config.archivePath)
$executableName = [string]$config.executableName
$transaction = [string]$config.transactionId
$targetExecutable = Join-Path $install $executableName
$backup = Join-Path $install ('.brawlback-update-backup-' + $transaction)
$preservedUser = Join-Path $install ('.brawlback-update-user-' + $transaction)
$expanded = Join-Path $work 'expanded'
$errorFile = Join-Path $install '.brawlback-update-error.txt'
$handedOff = $false

function Test-InstallWriteAccess {
  $probe = Join-Path $install ('.brawlback-update-probe-' + $PID)
  try {
    [System.IO.File]::WriteAllText($probe, 'probe')
    Remove-Item -LiteralPath $probe -Force
    return $true
  } catch {
    return $false
  }
}

function Start-InstalledClient {
  if ($TestMode) {
    return
  }
  if (Test-Path -LiteralPath $targetExecutable -PathType Leaf) {
    Start-Process -FilePath $targetExecutable -WorkingDirectory $install
  }
}

function Remove-UpdateFiles {
  Remove-Item -LiteralPath $archive -Force -ErrorAction SilentlyContinue
  Remove-Item -LiteralPath $expanded -Recurse -Force -ErrorAction SilentlyContinue
}

function Move-DirectoryWithRetry {
  param([string]$Source, [string]$Destination)

  for ($attempt = 1; $attempt -le 20; $attempt++) {
    try {
      Move-Item -LiteralPath $Source -Destination $Destination
      return
    } catch {
      if ($attempt -eq 20) {
        throw
      }
      Start-Sleep -Milliseconds 250
    }
  }
}

function Get-Sha256Hash {
  param([string]$Path)

  # Get-FileHash is unavailable when Windows PowerShell inherits PowerShell 7's PSModulePath.
  $stream = [System.IO.File]::OpenRead($Path)
  $sha256 = [System.Security.Cryptography.SHA256]::Create()
  try {
    return [System.BitConverter]::ToString($sha256.ComputeHash($stream)).Replace('-', '')
  } finally {
    $sha256.Dispose()
    $stream.Dispose()
  }
}

function Copy-MissingTree {
  param([string]$Source, [string]$Destination)

  $sourceRoot = [System.IO.Path]::GetFullPath($Source).TrimEnd(
    [System.IO.Path]::DirectorySeparatorChar,
    [System.IO.Path]::AltDirectorySeparatorChar
  ) + [System.IO.Path]::DirectorySeparatorChar
  Get-ChildItem -LiteralPath $Source -Force -Recurse | ForEach-Object {
    $fullPath = [System.IO.Path]::GetFullPath($_.FullName)
    if (-not $fullPath.StartsWith($sourceRoot, [System.StringComparison]::OrdinalIgnoreCase)) {
      throw "GameConfigs entry is outside the source directory: $fullPath"
    }
    $relative = $fullPath.Substring($sourceRoot.Length)
    $target = Join-Path $Destination $relative
    if ($_.PSIsContainer) {
      New-Item -ItemType Directory -Path $target -Force | Out-Null
    } elseif (-not (Test-Path -LiteralPath $target)) {
      $parent = Split-Path -Parent $target
      New-Item -ItemType Directory -Path $parent -Force | Out-Null
      Copy-Item -LiteralPath $_.FullName -Destination $target
    }
  }
}

try {
  if (-not $TestMode -and -not $Elevated -and -not (Test-InstallWriteAccess)) {
    $arguments = '-NoProfile -ExecutionPolicy Bypass -File "' + $PSCommandPath + '" -Elevated'
    Start-Process -FilePath 'powershell.exe' -Verb RunAs -ArgumentList $arguments
    $handedOff = $true
    exit 0
  }

  if (-not $TestMode) {
    Wait-Process -Id ([int]$config.parentPid) -Timeout 30 -ErrorAction SilentlyContinue

    $remainingParent = Get-Process -Id ([int]$config.parentPid) -ErrorAction SilentlyContinue
    if ($remainingParent) {
      Stop-Process -Id $remainingParent.Id -Force -ErrorAction SilentlyContinue
      Wait-Process -Id $remainingParent.Id -Timeout 5 -ErrorAction SilentlyContinue
    }

    $clientProcessName = [System.IO.Path]::GetFileNameWithoutExtension($executableName)
    Get-Process -Name $clientProcessName -ErrorAction SilentlyContinue |
      Where-Object {
        try {
          $_.Path -and
          [System.IO.Path]::GetFullPath($_.Path).Equals($targetExecutable, [System.StringComparison]::OrdinalIgnoreCase)
        } catch {
          $false
        }
      } |
      ForEach-Object { Stop-Process -Id $_.Id -Force -ErrorAction SilentlyContinue }

    $dolphinProcesses = @(Get-Process -Name 'Dolphin' -ErrorAction SilentlyContinue |
      Where-Object {
        try {
          $_.Path -and
          [System.IO.Path]::GetFullPath($_.Path).StartsWith($install + [System.IO.Path]::DirectorySeparatorChar, [System.StringComparison]::OrdinalIgnoreCase)
        } catch {
          $false
        }
      })
    $dolphinProcesses | ForEach-Object {
      Stop-Process -Id $_.Id -Force -ErrorAction SilentlyContinue
    }
    $dolphinProcesses | ForEach-Object {
      Wait-Process -Id $_.Id -Timeout 10 -ErrorAction SilentlyContinue
    }
  }

  if ((Test-Path -LiteralPath $backup) -or (Test-Path -LiteralPath $preservedUser)) {
    throw 'A previous update transaction is still present in the installation directory'
  }

  Expand-Archive -LiteralPath $archive -DestinationPath $expanded -Force
  $payload = Join-Path $expanded 'Brawlback Client'
  if (-not (Test-Path -LiteralPath $payload -PathType Container)) {
    $payload = $expanded
  }
  $payloadExecutable = Join-Path $payload 'Brawlback Client.exe'
  if (-not (Test-Path -LiteralPath $payloadExecutable -PathType Leaf) -or
      -not (Test-Path -LiteralPath (Join-Path $payload 'Dolphin\Dolphin.exe') -PathType Leaf) -or
      -not (Test-Path -LiteralPath (Join-Path $payload 'GameConfigs') -PathType Container)) {
    throw 'The downloaded archive does not contain a complete Brawlback release'
  }

  New-Item -ItemType Directory -Path $backup | Out-Null
  $currentDolphin = Join-Path $install 'Dolphin'
  $currentGameConfigs = Join-Path $install 'GameConfigs'
  $currentUser = Join-Path $currentDolphin 'user'
  try {
    if (Test-Path -LiteralPath $currentUser -PathType Container) {
      Move-DirectoryWithRetry -Source $currentUser -Destination $preservedUser
    }
    if (Test-Path -LiteralPath $targetExecutable -PathType Leaf) {
      Move-Item -LiteralPath $targetExecutable -Destination (Join-Path $backup $executableName)
    }
    if (Test-Path -LiteralPath $currentDolphin) {
      Move-Item -LiteralPath $currentDolphin -Destination (Join-Path $backup 'Dolphin')
    }
    if (Test-Path -LiteralPath $currentGameConfigs) {
      Move-Item -LiteralPath $currentGameConfigs -Destination (Join-Path $backup 'GameConfigs')
    }

    Move-Item -LiteralPath (Join-Path $payload 'Dolphin') -Destination $currentDolphin
    Move-Item -LiteralPath (Join-Path $payload 'GameConfigs') -Destination $currentGameConfigs
    $previousGameConfigs = Join-Path $backup 'GameConfigs'
    if (Test-Path -LiteralPath $previousGameConfigs -PathType Container) {
      Copy-MissingTree -Source $previousGameConfigs -Destination $currentGameConfigs
    }
    $payloadHash = Get-Sha256Hash $payloadExecutable
    Move-Item -LiteralPath $payloadExecutable -Destination $targetExecutable
    $archiveExecutable = Join-Path $payload 'Brawlback Client.exe'
    if (Test-Path -LiteralPath $archiveExecutable -PathType Leaf) {
      throw 'The update executable was not moved into the installation directory'
    }
    if (-not (Test-Path -LiteralPath $targetExecutable -PathType Leaf) -or
        (Get-Item -LiteralPath $targetExecutable).Length -le 0) {
      throw 'The installed update executable is missing or empty'
    }
    $installedHash = Get-Sha256Hash $targetExecutable
    if ($installedHash -ne $payloadHash) {
      throw 'The installed update executable failed verification'
    }
    if (Test-Path -LiteralPath $preservedUser -PathType Container) {
      $packagedUser = Join-Path $currentDolphin 'user'
      Remove-Item -LiteralPath $packagedUser -Recurse -Force -ErrorAction SilentlyContinue
      Move-Item -LiteralPath $preservedUser -Destination $packagedUser
    }
  } catch {
    if (Test-Path -LiteralPath (Join-Path $backup 'Dolphin')) {
      Remove-Item -LiteralPath $currentDolphin -Recurse -Force -ErrorAction SilentlyContinue
      Move-Item -LiteralPath (Join-Path $backup 'Dolphin') -Destination $currentDolphin
    }
    if (Test-Path -LiteralPath $preservedUser -PathType Container) {
      New-Item -ItemType Directory -Path $currentDolphin -Force | Out-Null
      Remove-Item -LiteralPath (Join-Path $currentDolphin 'user') -Recurse -Force -ErrorAction SilentlyContinue
      Move-Item -LiteralPath $preservedUser -Destination (Join-Path $currentDolphin 'user')
    }
    if (Test-Path -LiteralPath (Join-Path $backup 'GameConfigs')) {
      Remove-Item -LiteralPath $currentGameConfigs -Recurse -Force -ErrorAction SilentlyContinue
      Move-Item -LiteralPath (Join-Path $backup 'GameConfigs') -Destination $currentGameConfigs
    }
    if (Test-Path -LiteralPath (Join-Path $backup $executableName)) {
      Remove-Item -LiteralPath $targetExecutable -Force -ErrorAction SilentlyContinue
      Move-Item -LiteralPath (Join-Path $backup $executableName) -Destination $targetExecutable
    }
    throw
  }

  Remove-Item -LiteralPath $backup -Recurse -Force
  Remove-Item -LiteralPath $errorFile -Force -ErrorAction SilentlyContinue
  Remove-UpdateFiles
  Start-InstalledClient
} catch {
  try { [System.IO.File]::WriteAllText($errorFile, $_.Exception.ToString()) } catch {}
  Remove-UpdateFiles
  Start-InstalledClient
} finally {
  if (-not $handedOff) {
    Remove-Item -LiteralPath $configPath -Force -ErrorAction SilentlyContinue
    Remove-Item -LiteralPath $PSCommandPath -Force -ErrorAction SilentlyContinue
    Remove-Item -LiteralPath $work -Recurse -Force -ErrorAction SilentlyContinue
  }
}
"#;

#[tauri::command]
fn install_client_update(
    app: tauri::AppHandle,
    update_state: State<'_, ClientUpdateState>,
    process_state: State<'_, DolphinProcessState>,
) -> Result<(), String> {
    let prepared = update_state
        .0
        .lock()
        .map_err(|_| "The update state is unavailable".to_string())?
        .take()
        .ok_or_else(|| "The update has not been downloaded".to_string())?;

    if let Some(active) = process_state
        .0
        .lock()
        .map_err(|_| "Dolphin process state is unavailable".to_string())?
        .as_ref()
        .cloned()
    {
        active.stop_request.store(STOP_LEAVE, Ordering::Release);
        for _ in 0..160 {
            let stopped = process_state
                .0
                .lock()
                .map_err(|_| "Dolphin process state is unavailable".to_string())?
                .is_none();
            if stopped {
                break;
            }
            thread::sleep(Duration::from_millis(25));
        }
    }

    #[cfg(not(target_os = "windows"))]
    {
        let _ = fs::remove_dir_all(prepared.work_directory);
        return Err("Automatic ZIP updates are currently available only on Windows".into());
    }

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;

        const CREATE_NO_WINDOW: u32 = 0x08000000;
        let executable = std::env::current_exe()
            .map_err(|error| format!("Could not locate the running client: {error}"))?;
        let install_directory = executable
            .parent()
            .ok_or_else(|| "Could not locate the client installation directory".to_string())?;
        let executable_name = executable
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| "The client executable name is invalid".to_string())?;
        let transaction_id = prepared
            .work_directory
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("brawlback-update")
            .trim_start_matches("brawlback-update-")
            .to_string();
        let updater_path = prepared.work_directory.join("install-update.ps1");
        let config_path = prepared.work_directory.join("update.json");
        fs::write(&updater_path, WINDOWS_CLIENT_UPDATER)
            .map_err(|error| format!("Could not create the update helper: {error}"))?;
        let config = ClientUpdaterConfig {
            parent_pid: std::process::id(),
            install_directory: install_directory.to_string_lossy().into_owned(),
            archive_path: prepared.archive_path.to_string_lossy().into_owned(),
            work_directory: prepared.work_directory.to_string_lossy().into_owned(),
            executable_name: executable_name.to_string(),
            transaction_id,
        };
        fs::write(
            &config_path,
            serde_json::to_vec(&config)
                .map_err(|error| format!("Could not serialize the update instructions: {error}"))?,
        )
        .map_err(|error| format!("Could not save the update instructions: {error}"))?;

        Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-ExecutionPolicy",
                "Bypass",
                "-File",
                updater_path
                    .to_str()
                    .ok_or_else(|| "The update helper path is invalid".to_string())?,
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(|error| format!("Could not start the update helper: {error}"))?;

        thread::spawn(move || {
            thread::sleep(Duration::from_millis(200));
            app.exit(0);
        });
        Ok(())
    }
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
    disable_project_plus_music: bool,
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
            disable_project_plus_music: assignment.disable_project_plus_music,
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

fn managed_session_fingerprint(ticket: &ManagedLaunchTicketV1) -> Result<String, String> {
    let hash_small_file = |path: &str| -> Result<Option<String>, String> {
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
        Ok(Some(format!("{:x}", Sha256::digest(contents))))
    };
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
    let project_plus_sd_identity = if ticket.game == "project-plus" {
        Some(project_plus_sd_manifest()?.sha256.to_ascii_lowercase())
    } else {
        None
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
        "disable_project_plus_music": ticket.disable_project_plus_music,
        "gecko_codes_sha256": hash_small_file(&ticket.gecko_codes_path)?,
        "wii_save_sha256": hash_small_file(&ticket.wii_save_data_bin_path)?,
        "sd_size": sd_size,
        "project_plus_sd_sha256": project_plus_sd_identity,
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
            "frame_boundary": 1,
            "disable_project_plus_music": true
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
            "startFullscreen": false,
            "aspectRatio": 5,
            "videoBackend": "D3D",
            "internalResolution": 1,
            "latencyOverrideEnabled": false,
            "latencyOverrideDelay": 1,
            "brawlIsoPath": "fixtures/brawl.iso",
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
        assert!(request.assignment.disable_project_plus_music);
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
    fn session_fingerprint_covers_shared_settings_but_not_local_delay() {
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
        assert_ne!(
            managed_session_fingerprint(&first).expect("shared-music fingerprint"),
            first_hash
        );
        first.disable_project_plus_music = !first.disable_project_plus_music;

        first.rollback_window_override = Some(4);
        assert_ne!(
            managed_session_fingerprint(&first).expect("rollback fingerprint"),
            first_hash
        );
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
    Ok(())
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[repr(u8)]
#[serde(rename_all = "snake_case")]
enum GameConfigFrameBoundary {
    BrawlHook = 0,
    ViBeginField = 1,
    ViEndField = 2,
    ViNewField = 3,
    ViPreNewField = 4,
    ViPreSiPoll = 5,
}

impl GameConfigFrameBoundary {
    const fn as_ticket_value(self) -> u8 {
        self as u8
    }
}

const DEFAULT_FRAME_BOUNDARY: u8 = GameConfigFrameBoundary::ViPreSiPoll.as_ticket_value();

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

#[derive(Clone, Debug)]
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

fn game_config_identity_for_match(
    game: &str,
    custom_game_id: &str,
    custom_game_revision: u16,
) -> Result<(String, u16), String> {
    match game {
        "project-plus" => Ok(("project-plus".into(), 0)),
        "brawl" => Ok(("ID-vBrawl Netplay Launcher".into(), 0)),
        value if value.starts_with("dolphin:") => {
            validate_game_config_identity(custom_game_id)?;
            Ok((custom_game_id.into(), custom_game_revision))
        }
        _ => Err("The selected matchmaking game is invalid".into()),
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
    let (game_id, revision) =
        game_config_identity_for_match(&game, &custom_game_id, custom_game_revision)?;
    let config = resolve_game_config(&game_id, revision)?;
    Ok(match config {
        Some(config) => MatchSessionConfig {
            frame_boundary: config.frame_boundary.unwrap_or(DEFAULT_FRAME_BOUNDARY),
        },
        None => MatchSessionConfig {
            frame_boundary: DEFAULT_FRAME_BOUNDARY,
        },
    })
}

const FILE_HASH_CACHE_NAME: &str = "brawlback-file-hashes.json";
static FILE_HASH_CACHE_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

#[derive(Clone, Serialize, Deserialize)]
struct CachedFileHash {
    size: u64,
    modified_ns: u64,
    sha256: String,
}

type FileHashCache = std::collections::BTreeMap<String, CachedFileHash>;

fn file_hash_cache_path() -> Result<PathBuf, String> {
    Ok(client_directory()?.join(FILE_HASH_CACHE_NAME))
}

fn hex_digest(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn decode_hex_digest(value: &str) -> Result<Vec<u8>, String> {
    if value.len() != 64 || !value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(format!("Invalid SHA-256 digest: {value}"));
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
fn cached_file_sha256(cache_path: &Path, path: &Path) -> Result<String, String> {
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
    if modified_ns != 0 {
        let _guard = lock
            .lock()
            .map_err(|_| "The file hash cache is unavailable".to_string())?;
        if let Some(cached) = read_cache().get(&key) {
            if cached.size == size && cached.modified_ns == modified_ns {
                return Ok(cached.sha256.clone());
            }
        }
    }

    let sha256 = hex_digest(&sha256_file(&path, &[])?);
    // A file rewritten while it was being read has no trustworthy digest to remember.
    if modified_ns != 0 && file_hash_stamp(&path)? == (size, modified_ns) {
        let _guard = lock
            .lock()
            .map_err(|_| "The file hash cache is unavailable".to_string())?;
        let mut cache = read_cache();
        cache.retain(|cached_path, _| Path::new(cached_path).is_file());
        cache.insert(
            key,
            CachedFileHash {
                size,
                modified_ns,
                sha256: sha256.clone(),
            },
        );
        if let Ok(encoded) = serde_json::to_vec_pretty(&cache) {
            if let Err(error) = write_file_atomic(cache_path, &encoded) {
                append_client_log("hash", &format!("could not save file hash cache: {error}"));
            }
        }
    }
    Ok(sha256)
}

fn is_launcher_file(path: &Path) -> bool {
    path.extension()
        .and_then(|value| value.to_str())
        .is_some_and(|value| value.eq_ignore_ascii_case("dol") || value.eq_ignore_ascii_case("elf"))
}

/// Matchmaking identity of the file Dolphin boots. A disc image is its plain SHA-256. A launcher
/// only loads code from its SD card, so the SD card's digest is prepended as a salt; the same
/// launcher with a different SD card is a different game.
fn game_file_hash(
    cache_path: &Path,
    launch_path: &Path,
    sd_card_path: Option<&Path>,
) -> Result<String, String> {
    if !is_launcher_file(launch_path) {
        return cached_file_sha256(cache_path, launch_path);
    }
    let salt = match sd_card_path {
        Some(sd_card_path) => decode_hex_digest(&cached_file_sha256(cache_path, sd_card_path)?)?,
        None => Vec::new(),
    };
    Ok(hex_digest(&sha256_file(launch_path, &salt)?))
}

fn bundled_launcher_path(file_name: &str) -> Result<PathBuf, String> {
    let dolphin = bundled_dolphin_path()?;
    let path = dolphin
        .parent()
        .ok_or_else(|| "Could not determine the bundled Dolphin directory".to_string())?
        .join("User")
        .join("Launcher")
        .join(file_name);
    if !path.is_file() {
        return Err(format!(
            "{file_name} was not found in the bundled Dolphin user folder"
        ));
    }
    Ok(path)
}

/// Mirrors the boot selection in Dolphin's managed launch: the file it starts and the SD card it
/// mounts for each matchmaking game.
fn launched_game_files(
    game: &str,
    project_plus_sd_path: &str,
    custom_game_path: &str,
    custom_game_id: &str,
    custom_game_revision: u16,
) -> Result<(PathBuf, Option<PathBuf>), String> {
    match game {
        "project-plus" => {
            let sd_card = PathBuf::from(project_plus_sd_path);
            validate_project_plus_sd_path(&sd_card)?;
            Ok((
                bundled_launcher_path("Project+ Netplay Launcher.dol")?,
                Some(sd_card),
            ))
        }
        "brawl" => {
            let sd_card = resolve_game_config("ID-vBrawl Netplay Launcher", 0)?
                .and_then(|config| config.sd_card_path)
                .ok_or_else(|| "The bundled vBrawl SD card is missing".to_string())?;
            Ok((
                bundled_launcher_path("vBrawl Netplay Launcher.dol")?,
                Some(sd_card),
            ))
        }
        value if value.starts_with("dolphin:") => {
            validate_game_config_identity(custom_game_id)?;
            if custom_game_path.is_empty() || !Path::new(custom_game_path).is_file() {
                return Err("The selected custom game is missing from Dolphin's game list".into());
            }
            let sd_card = resolve_game_config(custom_game_id, custom_game_revision)?
                .and_then(|config| config.sd_card_path);
            Ok((PathBuf::from(custom_game_path), sd_card))
        }
        _ => Err("The selected matchmaking game is invalid".into()),
    }
}

#[tauri::command]
async fn resolve_game_hash(
    game: String,
    project_plus_sd_path: String,
    custom_game_path: String,
    custom_game_id: String,
    custom_game_revision: u16,
) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let (launch_path, sd_card_path) = launched_game_files(
            &game,
            &project_plus_sd_path,
            &custom_game_path,
            &custom_game_id,
            custom_game_revision,
        )?;
        game_file_hash(
            &file_hash_cache_path()?,
            &launch_path,
            sd_card_path.as_deref(),
        )
    })
    .await
    .map_err(|error| format!("Game file hashing failed: {error}"))?
}

#[cfg(test)]
mod game_hash_tests {
    use super::*;

    fn test_root(name: &str) -> PathBuf {
        let root =
            std::env::temp_dir().join(format!("brawlback-game-hash-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("create hash fixture");
        root
    }

    #[test]
    fn disc_images_hash_their_bytes_and_ignore_the_sd_card() {
        let root = test_root("disc");
        let cache = root.join("cache.json");
        let iso = root.join("game.iso");
        let sd = root.join("sd.raw");
        fs::write(&iso, b"disc image").expect("write disc");
        fs::write(&sd, b"sd card").expect("write SD");

        let expected = format!("{:x}", Sha256::digest(b"disc image"));
        assert_eq!(game_file_hash(&cache, &iso, None).unwrap(), expected);
        assert_eq!(game_file_hash(&cache, &iso, Some(&sd)).unwrap(), expected);
        fs::remove_dir_all(root).expect("remove hash fixture");
    }

    #[test]
    fn launchers_are_salted_with_the_sd_card_digest() {
        let root = test_root("launcher");
        let cache = root.join("cache.json");
        let launcher = root.join("Launcher.DOL");
        let first_sd = root.join("first.raw");
        let second_sd = root.join("second.raw");
        fs::write(&launcher, b"launcher code").expect("write launcher");
        fs::write(&first_sd, b"first sd").expect("write first SD");
        fs::write(&second_sd, b"second sd").expect("write second SD");

        let mut salted = Sha256::digest(b"first sd").to_vec();
        salted.extend_from_slice(b"launcher code");
        let first = game_file_hash(&cache, &launcher, Some(&first_sd)).unwrap();
        assert_eq!(first, format!("{:x}", Sha256::digest(&salted)));
        assert_ne!(
            first,
            game_file_hash(&cache, &launcher, Some(&second_sd)).unwrap()
        );
        assert_eq!(
            game_file_hash(&cache, &launcher, None).unwrap(),
            format!("{:x}", Sha256::digest(b"launcher code"))
        );
        fs::remove_dir_all(root).expect("remove hash fixture");
    }

    #[test]
    fn cached_digests_are_reused_until_the_file_changes() {
        let root = test_root("cache");
        let cache = root.join("cache.json");
        let iso = root.join("game.iso");
        fs::write(&iso, b"original").expect("write disc");
        let original = cached_file_sha256(&cache, &iso).unwrap();

        // Prove the cache is consulted by planting a sentinel digest for the unchanged file.
        let mut entries: FileHashCache =
            serde_json::from_slice(&fs::read(&cache).expect("read cache")).expect("decode cache");
        assert_eq!(entries.len(), 1);
        entries
            .values_mut()
            .for_each(|entry| entry.sha256 = "0".repeat(64));
        fs::write(&cache, serde_json::to_vec(&entries).unwrap()).expect("plant sentinel");
        assert_eq!(cached_file_sha256(&cache, &iso).unwrap(), "0".repeat(64));

        fs::write(&iso, b"modified and longer").expect("rewrite disc");
        let changed = cached_file_sha256(&cache, &iso).unwrap();
        assert_eq!(
            changed,
            format!("{:x}", Sha256::digest(b"modified and longer"))
        );
        assert_ne!(changed, original);
        fs::remove_dir_all(root).expect("remove hash fixture");
    }
}

#[cfg(test)]
mod game_config_tests {
    use super::*;

    #[test]
    fn generic_boundary_defaults_to_pre_si_poll() {
        assert_eq!(DEFAULT_FRAME_BOUNDARY, 5);
        assert_eq!(GameConfigFrameBoundary::ViBeginField.as_ticket_value(), 1);
        assert_eq!(GameConfigFrameBoundary::ViPreSiPoll.as_ticket_value(), 5);
    }

    #[test]
    fn built_in_games_use_stable_game_config_identities() {
        assert_eq!(
            game_config_identity_for_match("project-plus", "", 0).unwrap(),
            ("project-plus".into(), 0)
        );
        assert_eq!(
            game_config_identity_for_match("brawl", "", 0).unwrap(),
            ("ID-vBrawl Netplay Launcher".into(), 0)
        );
        assert_eq!(
            game_config_identity_for_match("dolphin:GALE01:2", "GALE01", 2).unwrap(),
            ("GALE01".into(), 2)
        );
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
        let config = resolve_game_config_from_root(&root.join("Game Configs"), "PATH01", 7)
            .expect("resolve Unicode game config")
            .expect("matching Unicode game config");
        let resolved_sd = config.sd_card_path.expect("resolved SD path");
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
            "frame_boundary": 2,
            "disable_project_plus_music": false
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

        fs::remove_dir_all(test_root("unicode-paths")).expect("remove Unicode path fixture");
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

    // Cached so the matchmaking game hash can reuse this digest instead of rereading the image.
    let actual_hash = cached_file_sha256(&file_hash_cache_path()?, path)?;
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

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ManagedLaunchRequest {
    assignment: MatchAssignmentV1,
    save_replays: bool,
    enable_deep_logging: bool,
    enable_netplay_replays: bool,
    enable_random_inputs: bool,
    remote_ram_match: bool,
    start_fullscreen: bool,
    aspect_ratio: u8,
    video_backend: String,
    internal_resolution: u8,
    latency_override_enabled: bool,
    latency_override_delay: u32,
    brawl_iso_path: String,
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
        start_fullscreen,
        aspect_ratio,
        video_backend,
        internal_resolution,
        latency_override_enabled,
        latency_override_delay,
        brawl_iso_path,
        project_plus_sd_path,
        mut gamecube_memory_card_path,
        mut wii_nand_path,
        custom_game_path,
        custom_game_id,
        custom_game_revision,
        custom_game_platform,
    } = request;
    let mut ticket = ManagedLaunchTicketV1::from(assignment);
    let (config_game_id, config_revision) =
        game_config_identity_for_match(&ticket.game, &custom_game_id, custom_game_revision)?;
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

    let custom_game = ticket.game.starts_with("dolphin:");
    // Built-in launchers identify a DOL rather than the selected game. Keep the matchmaking game
    // identity in the managed ticket so every peer launches the same configuration.
    if !custom_game {
        ticket.game_id = config_game_id;
        ticket.game_revision = config_revision;
    }
    ticket.enable_deep_logging = enable_deep_logging;
    ticket.enable_netplay_replays = enable_netplay_replays;
    ticket.enable_random_inputs = enable_random_inputs;
    ticket.remote_ram_match = remote_ram_match;
    ticket.aspect_ratio = aspect_ratio;
    ticket.video_backend = video_backend;
    ticket.internal_resolution = internal_resolution;
    if latency_override_enabled {
        ticket.input_delay_override = Some(latency_override_delay);
    }
    if custom_game {
        if custom_game_path.is_empty() || !Path::new(&custom_game_path).is_file() {
            return Err("The selected custom game is missing from Dolphin's game list".into());
        }
        ticket.game_path = custom_game_path;
        ticket.game_id = custom_game_id;
        ticket.game_revision = custom_game_revision;
        ticket.game_platform = custom_game_platform;
        if let Some(config) = resolve_game_config(&ticket.game_id, ticket.game_revision)? {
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
        validate_brawl_iso(Path::new(&brawl_iso_path))?;
    }
    if ticket.game == "brawl" {
        let config = resolve_game_config("ID-vBrawl Netplay Launcher", 0)?
            .ok_or_else(|| "The bundled vBrawl Netplay Launcher config is missing".to_string())?;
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
    let ticket = prepare_managed_launch_ticket(request, &status_path, &replay_output_path)?;
    let _ = fs::remove_file(&status_path);
    publish_launch_ticket(&ticket_path, &ticket)?;
    let executable = bundled_dolphin_path()?;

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
    brawl_iso_path: String,
    project_plus_sd_path: String,
    custom_game_path: String,
    custom_game_id: String,
    custom_game_revision: u16,
) -> Result<(), String> {
    // Keep ticket publication and process creation in one serialized lifecycle transition.
    let mut active = process_state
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
    let ticket = ManagedReplayLaunchTicketV1 {
        schema_version: 1,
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
        aspect_ratio,
        video_backend: video_backend.clone(),
        internal_resolution,
        disable_project_plus_music,
        start_fullscreen,
        gamecube_memory_card_path,
        wii_nand_path,
        save_replays: false,
    };
    validate_replay_launch_ticket(&ticket)?;
    publish_launch_ticket(&ticket_path, &ticket)?;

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
    command.arg("--batch");
    let mut child = command
        .arg("--brawlback-ticket")
        .arg(&ticket_path)
        .spawn()
        .map_err(|error| format!("Could not launch Dolphin: {error}"))?;
    append_dolphin_lifecycle_log(
        &lifecycle_log,
        &format!("replay process spawned id={launch_id} pid={}", child.id()),
    );
    let stop_request = Arc::new(AtomicU8::new(STOP_NONE));
    *active = Some(ActiveDolphinProcess {
        id: launch_id.clone(),
        stop_request: Arc::clone(&stop_request),
        lifecycle_log_path: lifecycle_log.clone(),
    });
    drop(active);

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
                        &format!("replay process monitor failed error={error}"),
                    );
                    break None;
                }
            }
        };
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
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(DolphinProcessState::default())
        .manage(ClientUpdateState::default())
        .invoke_handler(tauri::generate_handler![
            load_client_state,
            test_server_override,
            test_player_number,
            save_client_state,
            validate_setup_file,
            validate_save_path,
            configure_dolphin,
            refresh_dolphin_game_list,
            resolve_match_session_config,
            resolve_game_hash,
            launch_dolphin,
            stop_dolphin,
            list_replays,
            launch_replay,
            open_external_url,
            authenticate_with_workos,
            download_client_update,
            install_client_update,
            start_peer_ping,
            client_runtime_info,
            write_client_log,
            detect_connection_type
        ])
        .build(tauri::generate_context!())
        .expect("error while building Brawlback client");
    app.run(|app, event| {
        if matches!(event, tauri::RunEvent::ExitRequested { .. }) {
            stop_active_dolphin_for_client_exit(app);
        }
    });
}
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use rand::RngCore;
