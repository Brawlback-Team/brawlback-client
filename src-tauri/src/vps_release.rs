//! Windows fallback release manifest lookup against the configured Brawlback VPS server.
use reqwest::{blocking::Client, Url};
use semver::Version;
use serde::Deserialize;
use std::time::Duration;

pub const MAX_VPS_PACKAGE: u64 = 2 * 1024 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VpsRelease {
    pub version: String,
    pub filename: String,
    pub sha256: String,
    pub size: u64,
    pub download_url: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawManifest {
    version: String,
    filename: String,
    sha256: String,
    size: u64,
    download_url: String,
}

pub fn is_loopback_host(url: &Url) -> bool {
    matches!(url.host_str(), Some("127.0.0.1" | "localhost" | "[::1]" | "::1"))
}

pub fn http_base_from_server_url(server_url: &str) -> Result<Url, String> {
    let trimmed = server_url.trim();
    if trimmed.is_empty() {
        return Err("No Brawlback server URL is configured".into());
    }
    let mut parsed =
        Url::parse(trimmed).map_err(|error| format!("Invalid Brawlback server URL: {error}"))?;
    let scheme = match parsed.scheme() {
        "wss" | "https" => "https",
        "ws" | "http" => {
            if !is_loopback_host(&parsed) {
                return Err("Non-local Brawlback release URLs must use HTTPS".into());
            }
            "http"
        }
        other => return Err(format!("Unsupported Brawlback server scheme: {other}")),
    };
    parsed
        .set_scheme(scheme)
        .map_err(|_| "Could not normalize Brawlback server scheme".to_string())?;
    parsed.set_query(None);
    parsed.set_fragment(None);
    let trimmed_path = parsed.path().trim_end_matches('/').to_string();
    parsed.set_path(&trimmed_path);
    Ok(parsed)
}

pub fn client_for_url(url: &Url, timeout: Duration) -> Result<Client, String> {
    Client::builder()
        .user_agent(concat!("Brawlback/", env!("CARGO_PKG_VERSION")))
        .https_only(!is_loopback_host(url))
        .connect_timeout(Duration::from_secs(15))
        .timeout(timeout)
        .build()
        .map_err(|error| error.to_string())
}

pub fn fetch_latest_windows(server_url: &str) -> Result<Option<VpsRelease>, String> {
    let base = http_base_from_server_url(server_url)?;
    let mut manifest_url = base.clone();
    manifest_url.set_path(&format!("{}/v1/client/latest", base.path().trim_end_matches('/')));
    let client = client_for_url(&base, Duration::from_secs(15))?;
    let response = client
        .get(manifest_url)
        .header("Cache-Control", "no-store")
        .send()
        .map_err(|error| format!("Could not check VPS release: {error}"))?;
    if response.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    let raw: RawManifest = response
        .error_for_status()
        .map_err(|error| format!("VPS release check failed: {error}"))?
        .json()
        .map_err(|error| format!("Invalid VPS release manifest: {error}"))?;
    validate_manifest(&base, raw).map(Some)
}

fn validate_manifest(base: &Url, raw: RawManifest) -> Result<VpsRelease, String> {
    let version = Version::parse(raw.version.trim().strip_prefix('v').unwrap_or(raw.version.trim()))
        .map_err(|_| "Invalid VPS release version".to_string())?;
    if !version.pre.is_empty() || !version.build.is_empty() {
        return Err("VPS release must have a stable semver version".into());
    }
    let filename = raw.filename.trim();
    if filename.is_empty()
        || !filename.to_ascii_lowercase().ends_with(".zip")
        || filename.contains('/')
        || filename.contains('\\')
        || filename.contains(':')
        || filename.contains("..")
    {
        return Err("Invalid VPS release filename".into());
    }
    let sha256 = raw.sha256.trim().to_ascii_lowercase();
    if sha256.len() != 64 || !sha256.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err("Invalid VPS release SHA-256 checksum".into());
    }
    if raw.size == 0 || raw.size > MAX_VPS_PACKAGE {
        return Err("Invalid VPS release size".into());
    }
    let mut base_with_slash = base.clone();
    if !base_with_slash.path().ends_with('/') {
        let next_path = format!("{}/", base_with_slash.path());
        base_with_slash.set_path(&next_path);
    }
    let resolved = base_with_slash
        .join(raw.download_url.trim())
        .map_err(|error| format!("Invalid VPS download URL: {error}"))?;
    if resolved.scheme() != base.scheme()
        || resolved.host_str() != base.host_str()
        || resolved.port_or_known_default() != base.port_or_known_default()
    {
        return Err("VPS release download URL points to a different origin".into());
    }
    Ok(VpsRelease {
        version: version.to_string(),
        filename: filename.to_string(),
        sha256,
        size: raw.size,
        download_url: resolved.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{Read, Write},
        net::TcpListener,
        thread,
    };

    #[test]
    fn normalizes_server_urls_and_enforces_https_for_non_loopback() {
        assert_eq!(
            http_base_from_server_url("wss://15.204.91.26/").unwrap().as_str(),
            "https://15.204.91.26/"
        );
        assert_eq!(
            http_base_from_server_url("ws://127.0.0.1:8080/").unwrap().as_str(),
            "http://127.0.0.1:8080/"
        );
        assert!(http_base_from_server_url("ws://15.204.91.26").is_err());
        assert!(http_base_from_server_url("http://15.204.91.26").is_err());
        assert!(http_base_from_server_url("").is_err());
    }

    fn serve_once(status: &str, body: &str) -> (String, thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let response = format!(
            "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let handle = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0u8; 4096];
            let _ = stream.read(&mut request);
            let _ = stream.write_all(response.as_bytes());
        });
        (format!("ws://{addr}"), handle)
    }

    #[test]
    fn fetches_valid_vps_windows_manifest_and_handles_not_found() {
        let hash = "a".repeat(64);
        let body = format!(
            r#"{{"version":"0.1.41","filename":"brawlback-latest-windows-x64.zip","sha256":"{hash}","size":1024,"downloadUrl":"/downloads/brawlback-latest-windows-x64.zip"}}"#
        );
        let (server_url, handle) = serve_once("200 OK", &body);
        let release = fetch_latest_windows(&server_url).unwrap().unwrap();
        handle.join().unwrap();
        assert_eq!(release.version, "0.1.41");
        assert_eq!(release.filename, "brawlback-latest-windows-x64.zip");
        assert_eq!(release.sha256, hash);
        assert_eq!(release.size, 1024);
        assert!(release.download_url.ends_with("/downloads/brawlback-latest-windows-x64.zip"));

        let (server_url, handle) = serve_once("404 Not Found", r#"{"error":"none"}"#);
        assert_eq!(fetch_latest_windows(&server_url).unwrap(), None);
        handle.join().unwrap();
    }

    #[test]
    fn rejects_cross_origin_or_invalid_vps_manifests() {
        let hash = "b".repeat(64);
        let base = http_base_from_server_url("wss://15.204.91.26").unwrap();
        assert!(validate_manifest(
            &base,
            RawManifest {
                version: "0.1.41".into(),
                filename: "brawlback-latest-windows-x64.zip".into(),
                sha256: hash.clone(),
                size: 1024,
                download_url: "https://evil.example/payload.zip".into(),
            }
        )
        .is_err());
        assert!(validate_manifest(
            &base,
            RawManifest {
                version: "0.1.41".into(),
                filename: "not-a-zip.exe".into(),
                sha256: hash,
                size: 1024,
                download_url: "/downloads/not-a-zip.exe".into(),
            }
        )
        .is_err());
    }
}
