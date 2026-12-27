use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
#[cfg(windows)]
use std::ffi::c_void;
use std::fs::{File, OpenOptions};
use std::io::Write;
#[cfg(windows)]
use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
#[cfg(windows)]
use windows::core::PCWSTR;
#[cfg(windows)]
use windows::Win32::Networking::WinHttp::{
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryDataAvailable,
    WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest,
    WinHttpSetOption, WinHttpSetTimeouts, WINHTTP_ACCESS_TYPE_DEFAULT_PROXY, WINHTTP_FLAG_SECURE,
    WINHTTP_OPTION_REDIRECT_POLICY, WINHTTP_OPTION_REDIRECT_POLICY_DISALLOW_HTTPS_TO_HTTP,
    WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
};

const ALLOWED_RELEASE_DOWNLOAD_PREFIX: &str =
    "https://github.com/jorjanion/BatteryDock/releases/download/";
const CHECKSUMS_ASSET_NAME: &str = "SHA256SUMS.txt";
const MAX_RESPONSE_BYTES: usize = 100 * 1024 * 1024; // 100 MiB
const MIN_INSTALLER_BYTES: usize = 100_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateStatus {
    Idle,
    Checking,
    UpToDate,
    UpdateAvailable {
        version: String,
        download_url: String,
    },
    Downloading {
        version: String,
    },
    Installing {
        version: String,
    },
    Failed(String),
}

static CURRENT_STATUS: Mutex<Option<UpdateStatus>> = Mutex::new(None);
static CHECKSUM_URLS: Mutex<Option<HashMap<(String, String), String>>> = Mutex::new(None);
static IS_BUSY: AtomicBool = AtomicBool::new(false);
static TEMP_FILE_COUNTER: AtomicU64 = AtomicU64::new(0);

pub fn get_update_status() -> UpdateStatus {
    CURRENT_STATUS
        .lock()
        .unwrap()
        .clone()
        .unwrap_or(UpdateStatus::Idle)
}

fn set_status(status: UpdateStatus) {
    *CURRENT_STATUS.lock().unwrap() = Some(status);
}

fn cache_checksums_url(version: &str, installer_url: &str, checksums_url: &str) {
    let mut guard = CHECKSUM_URLS.lock().unwrap();
    let map = guard.get_or_insert_with(HashMap::new);
    map.insert(
        (version.to_string(), installer_url.to_string()),
        checksums_url.to_string(),
    );
}

fn lookup_cached_checksums_url(version: &str, installer_url: &str) -> Option<String> {
    let guard = CHECKSUM_URLS.lock().unwrap();
    guard
        .as_ref()?
        .get(&(version.to_string(), installer_url.to_string()))
        .cloned()
}

/// Helper struct for release info parsed from GitHub JSON
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseInfo {
    pub tag_name: String,
    pub installer_url: Option<String>,
    pub checksums_url: Option<String>,
}

#[derive(Debug, Deserialize)]
struct GitHubRelease {
    tag_name: String,
    #[serde(default)]
    assets: Vec<GitHubAsset>,
}

#[derive(Debug, Deserialize)]
struct GitHubAsset {
    name: String,
    browser_download_url: String,
}

/// Parses a semver string like "v0.1.11" or "0.1.12" into (major, minor, patch)
pub fn parse_semver(v: &str) -> Option<(u32, u32, u32)> {
    let clean = v.trim().trim_start_matches('v').trim_start_matches('V');
    let parts: Vec<&str> = clean.split('.').collect();
    if parts.len() < 3 {
        return None;
    }
    let major = parts[0].parse::<u32>().ok()?;
    let minor = parts[1].parse::<u32>().ok()?;
    let patch = parts[2]
        .split(|c: char| !c.is_ascii_digit())
        .next()?
        .parse::<u32>()
        .ok()?;
    Some((major, minor, patch))
}

/// Compares two semver strings: returns true if target is strictly newer than current
pub fn is_newer_version(current: &str, target: &str) -> bool {
    match (parse_semver(current), parse_semver(target)) {
        (Some((c_maj, c_min, c_pat)), Some((t_maj, t_min, t_pat))) => {
            (t_maj, t_min, t_pat) > (c_maj, c_min, c_pat)
        }
        _ => false,
    }
}

/// Validates a release version string for safe use in temporary filenames.
/// Allows only ASCII alphanumeric characters, `.`, `_`, and `-`.
/// Rejects empty strings, `..`, `/`, `\`, and leading `.` or `-`.
pub fn sanitize_version(version: &str) -> Result<String, String> {
    if version.is_empty() {
        return Err("Version string must not be empty".to_string());
    }
    if version.contains("..") || version.contains('/') || version.contains('\\') {
        return Err("Version string contains invalid path characters".to_string());
    }
    if version.starts_with('.') || version.starts_with('-') {
        return Err("Version string must not start with '.' or '-'".to_string());
    }
    if !version
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
    {
        return Err("Version string contains disallowed characters".to_string());
    }
    Ok(version.to_string())
}

/// Strictly validates that a release asset URL belongs to BatteryDock GitHub releases.
pub fn is_allowed_download_url(url: &str) -> bool {
    if url.trim() != url {
        return false;
    }
    let Some(rest) = url.strip_prefix(ALLOWED_RELEASE_DOWNLOAD_PREFIX) else {
        return false;
    };
    if rest.is_empty()
        || rest.contains('\\')
        || rest.contains('?')
        || rest.contains('#')
        || rest.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return false;
    }
    let segments: Vec<&str> = rest.split('/').collect();
    if segments.len() != 2 {
        return false;
    }
    !segments
        .iter()
        .any(|s| s.is_empty() || *s == "." || *s == ".." || s.contains(".."))
}

fn is_installer_asset_name(name: &str) -> bool {
    #[cfg(windows)]
    {
        name.contains("BatteryDock-Setup") && name.ends_with(".exe")
    }
    #[cfg(target_os = "macos")]
    {
        name.contains("BatteryDock") && name.ends_with(".dmg")
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        name.ends_with(".tar.gz") || name.ends_with(".zip")
    }
}

/// Extracts tag_name, installer URL, and optional SHA256SUMS.txt URL from GitHub Release JSON.
pub fn parse_github_release_json(json: &str) -> Option<ReleaseInfo> {
    let release: GitHubRelease = serde_json::from_str(json).ok()?;
    let tag_name = sanitize_version(release.tag_name.trim()).ok()?;

    let mut installer_url = None;
    let mut checksums_url = None;

    for asset in release.assets {
        let name = asset.name.as_str();
        let url = asset.browser_download_url.as_str();

        if !is_allowed_download_url(url) {
            continue;
        }

        let Some(rest) = url.strip_prefix(ALLOWED_RELEASE_DOWNLOAD_PREFIX) else {
            continue;
        };
        let Some((url_tag, url_filename)) = rest.split_once('/') else {
            continue;
        };
        if url_tag != tag_name || url_filename != name {
            continue;
        }

        if name == CHECKSUMS_ASSET_NAME && checksums_url.is_none() {
            checksums_url = Some(url.to_string());
            continue;
        }

        if installer_url.is_none() && is_installer_asset_name(name) {
            installer_url = Some(url.to_string());
        }
    }

    Some(ReleaseInfo {
        tag_name,
        installer_url,
        checksums_url,
    })
}

fn to_hex_lower(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

/// Computes the lowercase hexadecimal SHA-256 digest of `data`.
pub fn sha256_hex(data: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(data);
    to_hex_lower(&hasher.finalize())
}

/// Extracts the expected lowercase hex SHA-256 digest for `filename` from `SHA256SUMS.txt`.
/// Supports standard `<64-hex>  <filename>` and `<64-hex> *<filename>` formats.
pub fn parse_sha256_for_file(checksums_text: &str, filename: &str) -> Option<String> {
    for raw_line in checksums_text.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line.splitn(2, |c: char| c.is_ascii_whitespace());
        let hash = parts.next()?.trim();
        let rest = parts.next()?.trim_start();
        let entry_name = rest.strip_prefix('*').unwrap_or(rest).trim();

        if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
            continue;
        }

        if entry_name == filename {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

/// Verifies that the SHA-256 digest of `data` matches the entry for `filename` in `checksums_text`.
pub fn verify_sha256(data: &[u8], checksums_text: &str, filename: &str) -> Result<(), String> {
    let expected = parse_sha256_for_file(checksums_text, filename)
        .ok_or_else(|| format!("SHA-256 checksum entry not found for {filename}"))?;
    let actual = sha256_hex(data);
    if actual != expected {
        return Err(format!(
            "SHA-256 checksum mismatch for {filename}: expected {expected}, got {actual}"
        ));
    }
    Ok(())
}

#[cfg(windows)]
fn to_wide_null(s: &str) -> Vec<u16> {
    std::ffi::OsStr::new(s)
        .encode_wide()
        .chain(Some(0))
        .collect()
}

#[cfg(windows)]
struct WinHttpHandle(*mut c_void);

#[cfg(windows)]
impl Drop for WinHttpHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let _ = WinHttpCloseHandle(self.0);
            }
        }
    }
}

/// Performs a native HTTPS GET request using Windows WinHTTP
#[cfg(windows)]
pub fn winhttp_get(url: &str) -> Result<Vec<u8>, String> {
    let clean_url = url.trim();
    let without_scheme = clean_url
        .strip_prefix("https://")
        .ok_or_else(|| "Only HTTPS URLs are supported".to_string())?;

    let slash_idx = without_scheme.find('/').unwrap_or(without_scheme.len());
    let host = &without_scheme[..slash_idx];
    if host.is_empty() || host.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("Invalid HTTPS host".to_string());
    }
    let path = if slash_idx < without_scheme.len() {
        &without_scheme[slash_idx..]
    } else {
        "/"
    };

    let user_agent = to_wide_null(&format!("BatteryDock/{}", env!("CARGO_PKG_VERSION")));
    let host_wide = to_wide_null(host);
    let path_wide = to_wide_null(path);
    let verb_wide = to_wide_null("GET");
    let headers_raw =
        "User-Agent: BatteryDock\r\nAccept: application/vnd.github.v3+json, application/octet-stream\r\n";
    let headers_wide: Vec<u16> = std::ffi::OsStr::new(headers_raw).encode_wide().collect();

    unsafe {
        let session = WinHttpHandle(WinHttpOpen(
            PCWSTR(user_agent.as_ptr()),
            WINHTTP_ACCESS_TYPE_DEFAULT_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        ));
        if session.0.is_null() {
            return Err("Failed to initialize WinHttp session".to_string());
        }

        // Set sane timeouts: resolve 10s, connect 15s, send 15s, receive 60s
        if WinHttpSetTimeouts(session.0, 10_000, 15_000, 15_000, 60_000).is_err() {
            return Err("Failed to configure WinHttp timeouts".to_string());
        }

        // Allow redirects for GitHub Release asset CDN links, but block HTTPS -> HTTP downgrades
        let redirect_policy = WINHTTP_OPTION_REDIRECT_POLICY_DISALLOW_HTTPS_TO_HTTP;
        if WinHttpSetOption(
            Some(session.0),
            WINHTTP_OPTION_REDIRECT_POLICY,
            Some(&redirect_policy.to_ne_bytes()),
        )
        .is_err()
        {
            return Err("Failed to configure WinHttp redirect policy".to_string());
        }

        let connect = WinHttpHandle(WinHttpConnect(
            session.0,
            PCWSTR(host_wide.as_ptr()),
            443,
            0,
        ));
        if connect.0.is_null() {
            return Err(format!("Failed to connect to host: {host}"));
        }

        let request = WinHttpHandle(WinHttpOpenRequest(
            connect.0,
            PCWSTR(verb_wide.as_ptr()),
            PCWSTR(path_wide.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            WINHTTP_FLAG_SECURE,
        ));
        if request.0.is_null() {
            return Err("Failed to create HTTP request".to_string());
        }

        if WinHttpSendRequest(request.0, Some(&headers_wide), None, 0, 0, 0).is_err() {
            return Err("Failed to send HTTP request to GitHub".to_string());
        }

        if WinHttpReceiveResponse(request.0, std::ptr::null_mut()).is_err() {
            return Err("Failed to receive HTTP response".to_string());
        }

        let mut status_code: u32 = 0;
        let mut status_len = std::mem::size_of::<u32>() as u32;
        if WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some((&mut status_code as *mut u32).cast::<c_void>()),
            &mut status_len,
            std::ptr::null_mut(),
        )
        .is_err()
        {
            return Err("Failed to read HTTP response status code".to_string());
        }
        if !(200..300).contains(&status_code) {
            return Err(format!("HTTP request failed with status {status_code}"));
        }

        let mut body = Vec::new();
        let mut buf = [0u8; 8192];
        loop {
            let mut available = 0u32;
            if WinHttpQueryDataAvailable(request.0, &mut available).is_err() {
                return Err("Failed while reading HTTP response size".to_string());
            }
            if available == 0 {
                break;
            }
            let to_read = available.min(buf.len() as u32);
            let mut bytes_read = 0u32;
            if WinHttpReadData(
                request.0,
                buf.as_mut_ptr().cast::<c_void>(),
                to_read,
                &mut bytes_read,
            )
            .is_err()
            {
                return Err("Failed while reading HTTP response body".to_string());
            }
            if bytes_read == 0 {
                break;
            }
            let next_len = body
                .len()
                .checked_add(bytes_read as usize)
                .ok_or_else(|| "Response size overflow".to_string())?;
            if next_len > MAX_RESPONSE_BYTES {
                return Err(format!(
                    "HTTP response exceeded maximum allowed size of {MAX_RESPONSE_BYTES} bytes"
                ));
            }
            body.extend_from_slice(&buf[..bytes_read as usize]);
        }

        Ok(body)
    }
}

#[cfg(windows)]
pub fn http_get(url: &str) -> Result<Vec<u8>, String> {
    winhttp_get(url)
}

#[cfg(not(windows))]
pub fn http_get(url: &str) -> Result<Vec<u8>, String> {
    if !url.trim().starts_with("https://") {
        return Err("Only HTTPS URLs are supported".to_string());
    }

    let max_filesize = MAX_RESPONSE_BYTES.to_string();
    let output = std::process::Command::new("curl")
        .args([
            "-sL",
            "--fail",
            "--proto",
            "=https",
            "--proto-redir",
            "=https",
            "--max-time",
            "120",
            "--max-filesize",
            max_filesize.as_str(),
            "-H",
            "User-Agent: BatteryDock",
            "-H",
            "Accept: application/vnd.github.v3+json, application/octet-stream",
            "--",
            url,
        ])
        .output()
        .map_err(|e| format!("curl execution failed: {e}"))?;

    if output.status.success() {
        if output.stdout.len() > MAX_RESPONSE_BYTES {
            return Err(format!(
                "HTTP response exceeded maximum allowed size of {MAX_RESPONSE_BYTES} bytes"
            ));
        }
        Ok(output.stdout)
    } else {
        Err(format!("curl error code: {:?}", output.status.code()))
    }
}

/// Queries GitHub releases API for latest release info
pub fn fetch_latest_release() -> Result<ReleaseInfo, String> {
    let api_url = "https://api.github.com/repos/jorjanion/BatteryDock/releases/latest";
    let bytes = http_get(api_url)?;
    let text = String::from_utf8(bytes).map_err(|e| format!("Invalid UTF-8 in response: {e}"))?;
    let info = parse_github_release_json(&text)
        .ok_or_else(|| "Could not parse release info from GitHub".to_string())?;
    if let (Some(ref installer_url), Some(ref checksums_url)) =
        (&info.installer_url, &info.checksums_url)
    {
        cache_checksums_url(&info.tag_name, installer_url, checksums_url);
    }
    Ok(info)
}

fn create_unique_installer_file(version: &str) -> Result<(PathBuf, File), String> {
    let temp_dir = std::env::temp_dir();
    let pid = std::process::id();
    #[cfg(windows)]
    let ext = "exe";
    #[cfg(not(windows))]
    let ext = "dmg";

    for _ in 0..16 {
        let seq = TEMP_FILE_COUNTER.fetch_add(1, Ordering::Relaxed);
        let filename = format!("BatteryDock-Setup-{version}-{pid}-{seq}.{ext}");
        let path = temp_dir.join(filename);
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => return Ok((path, file)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("Failed to create temporary installer file: {e}")),
        }
    }

    Err("Failed to allocate unique temporary installer path".to_string())
}

/// Downloads the installer, verifies its SHA-256 against `SHA256SUMS.txt`, writes it to a
/// unique temporary file without overwriting existing files/symlinks, and launches it.
pub fn download_and_run_installer(installer_url: &str, version: &str) -> Result<(), String> {
    let cached_checksums_url = lookup_cached_checksums_url(version, installer_url);
    download_and_run_installer_with_checksum(
        installer_url,
        version,
        cached_checksums_url.as_deref(),
    )
}

fn download_and_run_installer_with_checksum(
    installer_url: &str,
    version: &str,
    checksums_url: Option<&str>,
) -> Result<(), String> {
    let safe_version = sanitize_version(version)?;

    if !is_allowed_download_url(installer_url) {
        return Err("Installer URL is not from the official BatteryDock releases".to_string());
    }

    let checksums_url = checksums_url
        .ok_or_else(|| "Missing SHA256SUMS.txt checksum URL for this release".to_string())?;
    if !is_allowed_download_url(checksums_url) {
        return Err("Checksum URL is not from the official BatteryDock releases".to_string());
    }
    if checksums_url.rsplit('/').next() != Some(CHECKSUMS_ASSET_NAME) {
        return Err("Invalid checksum asset name".to_string());
    }

    let installer_filename = installer_url
        .rsplit('/')
        .next()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Could not determine installer filename from URL".to_string())?;

    set_status(UpdateStatus::Downloading {
        version: safe_version.clone(),
    });

    let checksums_bytes = http_get(checksums_url)?;
    let checksums_text = String::from_utf8(checksums_bytes)
        .map_err(|e| format!("Invalid UTF-8 in {CHECKSUMS_ASSET_NAME}: {e}"))?;
    if parse_sha256_for_file(&checksums_text, installer_filename).is_none() {
        return Err(format!(
            "{CHECKSUMS_ASSET_NAME} does not contain a checksum for {installer_filename}"
        ));
    }

    let bytes = http_get(installer_url)?;
    if bytes.len() < MIN_INSTALLER_BYTES {
        return Err("Downloaded installer is too small or corrupt".to_string());
    }

    verify_sha256(&bytes, &checksums_text, installer_filename)?;

    let (installer_path, mut file) = create_unique_installer_file(&safe_version)?;
    if let Err(e) = file.write_all(&bytes) {
        drop(file);
        let _ = std::fs::remove_file(&installer_path);
        return Err(format!("Failed to write installer data: {e}"));
    }
    if let Err(e) = file.sync_all() {
        drop(file);
        let _ = std::fs::remove_file(&installer_path);
        return Err(format!("Failed to flush installer data: {e}"));
    }
    drop(file);

    set_status(UpdateStatus::Installing {
        version: safe_version,
    });

    #[cfg(windows)]
    let res = std::process::Command::new(&installer_path)
        .args([
            "/VERYSILENT",
            "/SUPPRESSMSGBOXES",
            "/CLOSEAPPLICATIONS",
            "/RESTARTAPPLICATIONS",
        ])
        .spawn();

    #[cfg(target_os = "macos")]
    let res = std::process::Command::new("open")
        .arg(&installer_path)
        .spawn();

    #[cfg(not(any(windows, target_os = "macos")))]
    let res: Result<std::process::Child, std::io::Error> = Err(std::io::Error::other(
        "Auto-install not supported on this platform",
    ));

    match res {
        Ok(mut child) => {
            // On Windows, let Inno Setup's CloseApplications=force close us so /RESTARTAPPLICATIONS
            // reliably relaunches the updated BatteryDock.exe once installation finishes.
            #[cfg(windows)]
            {
                let _ = child.wait();
                std::process::exit(0);
            }
            #[cfg(not(windows))]
            {
                let _ = &mut child;
                std::thread::sleep(std::time::Duration::from_millis(300));
                std::process::exit(0);
            }
        }
        Err(e) => {
            let _ = std::fs::remove_file(&installer_path);
            Err(format!("Failed to launch installer: {e}"))
        }
    }
}

/// Downloads and installs an update asynchronously in a background thread.
/// Guarded by `IS_BUSY` to prevent overlapping update operations.
pub fn install_update_async(installer_url: String, version: String) {
    if IS_BUSY.swap(true, Ordering::SeqCst) {
        return;
    }

    std::thread::spawn(move || {
        if let Err(e) = download_and_run_installer(&installer_url, &version) {
            set_status(UpdateStatus::Failed(e));
        }
        IS_BUSY.store(false, Ordering::SeqCst);
    });
}

/// Checks for updates asynchronously in a background thread.
/// If `auto_install` is true and a newer version is found, downloads and installs it automatically.
pub fn check_for_updates_async(auto_install: bool) {
    if IS_BUSY.swap(true, Ordering::SeqCst) {
        return;
    }

    set_status(UpdateStatus::Checking);

    std::thread::spawn(move || {
        let current_version = env!("CARGO_PKG_VERSION");
        match fetch_latest_release() {
            Ok(rel) => {
                if is_newer_version(current_version, &rel.tag_name) {
                    if let Some(installer_url) = rel.installer_url {
                        if auto_install {
                            if let Err(e) = download_and_run_installer_with_checksum(
                                &installer_url,
                                &rel.tag_name,
                                rel.checksums_url.as_deref(),
                            ) {
                                set_status(UpdateStatus::Failed(e));
                            }
                        } else {
                            if let Some(ref c_url) = rel.checksums_url {
                                cache_checksums_url(&rel.tag_name, &installer_url, c_url);
                            }
                            set_status(UpdateStatus::UpdateAvailable {
                                version: rel.tag_name,
                                download_url: installer_url,
                            });
                        }
                    } else {
                        #[cfg(windows)]
                        let no_asset_msg =
                            "No Windows installer (.exe) found in latest release assets";
                        #[cfg(target_os = "macos")]
                        let no_asset_msg =
                            "No macOS disk image (.dmg) found in latest release assets";
                        #[cfg(not(any(windows, target_os = "macos")))]
                        let no_asset_msg = "No installer package found in latest release assets";

                        set_status(UpdateStatus::Failed(no_asset_msg.to_string()));
                    }
                } else {
                    set_status(UpdateStatus::UpToDate);
                }
            }
            Err(e) => {
                set_status(UpdateStatus::Failed(e));
            }
        }

        IS_BUSY.store(false, Ordering::SeqCst);
    });
}

/// Starts a background thread that checks for updates every 1 hour when `auto_update` is enabled.
pub fn start_background_auto_update_loop() {
    std::thread::spawn(|| {
        const ONE_HOUR: std::time::Duration = std::time::Duration::from_secs(3600);
        loop {
            std::thread::sleep(ONE_HOUR);
            let auto_enabled = crate::config::AppConfig::try_load()
                .map(|c| c.auto_update)
                .unwrap_or(false);
            if auto_enabled {
                check_for_updates_async(true);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_semver() {
        assert_eq!(parse_semver("0.1.11"), Some((0, 1, 11)));
        assert_eq!(parse_semver("v0.1.11"), Some((0, 1, 11)));
        assert_eq!(parse_semver("v1.2.3-alpha"), Some((1, 2, 3)));
        assert_eq!(parse_semver("invalid"), None);
    }

    #[test]
    fn test_is_newer_version() {
        assert!(is_newer_version("0.1.11", "0.1.12"));
        assert!(is_newer_version("0.1.11", "v0.2.0"));
        assert!(is_newer_version("0.1.11", "1.0.0"));
        assert!(!is_newer_version("0.1.11", "0.1.11"));
        assert!(!is_newer_version("0.1.11", "0.1.10"));
        assert!(!is_newer_version("0.1.11", "0.0.9"));
    }

    #[test]
    fn test_sanitize_version() {
        assert_eq!(sanitize_version("v1.5.4").unwrap(), "v1.5.4");
        assert_eq!(sanitize_version("1.2.3-alpha.1").unwrap(), "1.2.3-alpha.1");
        assert_eq!(sanitize_version("v2.0.0_rc1").unwrap(), "v2.0.0_rc1");

        assert!(sanitize_version("").is_err());
        assert!(sanitize_version("..").is_err());
        assert!(sanitize_version("../../evil").is_err());
        assert!(sanitize_version("v1.0..0").is_err());
        assert!(sanitize_version("v1.0/../../evil").is_err());
        assert!(sanitize_version(r"v1.0\evil").is_err());
        assert!(sanitize_version(".hidden").is_err());
        assert!(sanitize_version("-flag").is_err());
        assert!(sanitize_version("v1.0.0 ").is_err());
        assert!(sanitize_version("v1.0.0\0.exe").is_err());
    }

    #[test]
    fn test_is_allowed_download_url() {
        assert!(is_allowed_download_url(
            "https://github.com/jorjanion/BatteryDock/releases/download/v1.5.5/BatteryDock-Setup-v1.5.5.exe"
        ));
        assert!(is_allowed_download_url(
            "https://github.com/jorjanion/BatteryDock/releases/download/v1.5.5/SHA256SUMS.txt"
        ));

        assert!(!is_allowed_download_url(
            "http://github.com/jorjanion/BatteryDock/releases/download/v1.5.5/BatteryDock-Setup-v1.5.5.exe"
        ));
        assert!(!is_allowed_download_url(
            "https://evil.example.com/jorjanion/BatteryDock/releases/download/v1.5.5/BatteryDock-Setup-v1.5.5.exe"
        ));
        assert!(!is_allowed_download_url(
            "https://github.com/otheruser/BatteryDock/releases/download/v1.5.5/BatteryDock-Setup-v1.5.5.exe"
        ));
        assert!(!is_allowed_download_url(
            "https://github.com/jorjanion/BatteryDock/releases/download/../evil/BatteryDock-Setup-v1.5.5.exe"
        ));
        assert!(!is_allowed_download_url(
            "https://github.com/jorjanion/BatteryDock/releases/download/v1.5.5/sub/BatteryDock-Setup-v1.5.5.exe"
        ));
        assert!(!is_allowed_download_url(
            "https://github.com/jorjanion/BatteryDock/releases/download/v1.5.5/BatteryDock-Setup-v1.5.5.exe?foo=bar"
        ));
        assert!(!is_allowed_download_url(
            " https://github.com/jorjanion/BatteryDock/releases/download/v1.5.5/BatteryDock-Setup-v1.5.5.exe"
        ));
    }

    #[test]
    fn test_parse_github_release_json() {
        let sample = r#"{
            "tag_name": "v0.1.12",
            "name": "Release v0.1.12",
            "assets": [
                {
                    "name": "BatteryDock-Windows-Portable.zip",
                    "browser_download_url": "https://github.com/jorjanion/BatteryDock/releases/download/v0.1.12/BatteryDock-Windows-Portable.zip"
                },
                {
                    "name": "BatteryDock-Setup-v0.1.12.exe",
                    "browser_download_url": "https://github.com/jorjanion/BatteryDock/releases/download/v0.1.12/BatteryDock-Setup-v0.1.12.exe"
                },
                {
                    "name": "BatteryDock-macOS.dmg",
                    "browser_download_url": "https://github.com/jorjanion/BatteryDock/releases/download/v0.1.12/BatteryDock-macOS.dmg"
                },
                {
                    "name": "SHA256SUMS.txt",
                    "browser_download_url": "https://github.com/jorjanion/BatteryDock/releases/download/v0.1.12/SHA256SUMS.txt"
                }
            ]
        }"#;

        let info = parse_github_release_json(sample).expect("Should parse");
        assert_eq!(info.tag_name, "v0.1.12");
        assert_eq!(
            info.checksums_url,
            Some("https://github.com/jorjanion/BatteryDock/releases/download/v0.1.12/SHA256SUMS.txt".to_string())
        );
        #[cfg(windows)]
        assert_eq!(
            info.installer_url,
            Some("https://github.com/jorjanion/BatteryDock/releases/download/v0.1.12/BatteryDock-Setup-v0.1.12.exe".to_string())
        );
        #[cfg(target_os = "macos")]
        assert_eq!(
            info.installer_url,
            Some("https://github.com/jorjanion/BatteryDock/releases/download/v0.1.12/BatteryDock-macOS.dmg".to_string())
        );
    }

    #[test]
    fn test_parse_github_release_ignores_fake_url_in_body() {
        let sample = r#"{
            "tag_name": "v2.0.0",
            "body": "Notes: \"browser_download_url\": \"https://evil.example/BatteryDock-Setup-v2.0.0.exe\" and \"browser_download_url\": \"https://github.com/jorjanion/BatteryDock/releases/download/v2.0.0/BatteryDock-Setup-v2.0.0.exe\"",
            "assets": [
                {
                    "name": "SHA256SUMS.txt",
                    "browser_download_url": "https://github.com/jorjanion/BatteryDock/releases/download/v2.0.0/SHA256SUMS.txt"
                }
            ]
        }"#;

        let info = parse_github_release_json(sample).expect("Should parse");
        assert_eq!(info.tag_name, "v2.0.0");
        assert_eq!(info.installer_url, None);
        assert_eq!(
            info.checksums_url,
            Some(
                "https://github.com/jorjanion/BatteryDock/releases/download/v2.0.0/SHA256SUMS.txt"
                    .to_string()
            )
        );
    }

    #[test]
    fn test_parse_github_release_rejects_untrusted_asset_urls() {
        let sample = r#"{
            "tag_name": "v2.0.0",
            "assets": [
                {
                    "name": "BatteryDock-Setup-v2.0.0.exe",
                    "browser_download_url": "https://attacker.example/BatteryDock-Setup-v2.0.0.exe"
                },
                {
                    "name": "BatteryDock-v2.0.0.dmg",
                    "browser_download_url": "https://github.com/other/BatteryDock/releases/download/v2.0.0/BatteryDock-v2.0.0.dmg"
                },
                {
                    "name": "BatteryDock-v2.0.0.tar.gz",
                    "browser_download_url": "https://github.com/jorjanion/BatteryDock/releases/download/v1.0.0/BatteryDock-v2.0.0.tar.gz"
                },
                {
                    "name": "SHA256SUMS.txt",
                    "browser_download_url": "https://attacker.example/SHA256SUMS.txt"
                }
            ]
        }"#;

        let info = parse_github_release_json(sample).expect("Should parse");
        assert_eq!(info.installer_url, None);
        assert_eq!(info.checksums_url, None);
    }

    #[test]
    fn test_parse_github_release_rejects_path_traversal_tag() {
        let sample = r#"{
            "tag_name": "../../evil",
            "assets": [
                {
                    "name": "BatteryDock-Setup-v2.0.0.exe",
                    "browser_download_url": "https://github.com/jorjanion/BatteryDock/releases/download/../../evil/BatteryDock-Setup-v2.0.0.exe"
                }
            ]
        }"#;

        assert_eq!(parse_github_release_json(sample), None);
    }

    #[test]
    fn test_verify_sha256_valid_and_mismatched() {
        let payload = b"battery-dock-installer-payload";
        let hash = sha256_hex(payload);
        let upper_hash = hash.to_ascii_uppercase();

        let sums_two_spaces = format!(
            "0000000000000000000000000000000000000000000000000000000000000000  other.exe\n\
             {hash}  BatteryDock-Setup-v2.0.0.exe\n"
        );
        assert!(verify_sha256(payload, &sums_two_spaces, "BatteryDock-Setup-v2.0.0.exe").is_ok());

        let sums_binary_star = format!("{upper_hash} *BatteryDock-Setup-v2.0.0.exe\n");
        assert!(verify_sha256(payload, &sums_binary_star, "BatteryDock-Setup-v2.0.0.exe").is_ok());

        assert!(verify_sha256(b"tampered-payload", &sums_two_spaces, "BatteryDock-Setup-v2.0.0.exe").is_err());
        assert!(verify_sha256(payload, &sums_two_spaces, "Missing.exe").is_err());

        let sums_invalid_hex = format!(
            "{}  BatteryDock-Setup-v2.0.0.exe\n",
            "z".repeat(64)
        );
        assert!(verify_sha256(payload, &sums_invalid_hex, "BatteryDock-Setup-v2.0.0.exe").is_err());
    }

    #[test]
    fn test_download_and_run_rejects_missing_checksum_and_bad_version() {
        let url = "https://github.com/jorjanion/BatteryDock/releases/download/v2.0.0/BatteryDock-Setup-v2.0.0.exe";
        assert!(download_and_run_installer_with_checksum(url, "../../evil", None).is_err());
        assert!(download_and_run_installer_with_checksum(url, "v2.0.0", None).is_err());
        assert!(download_and_run_installer_with_checksum(
            "https://attacker.example/BatteryDock-Setup-v2.0.0.exe",
            "v2.0.0",
            Some("https://github.com/jorjanion/BatteryDock/releases/download/v2.0.0/SHA256SUMS.txt")
        )
        .is_err());
    }

    #[test]
    fn test_create_unique_installer_file_never_overwrites() {
        let (p1, mut f1) = create_unique_installer_file("v9.9.9-test").expect("first file");
        f1.write_all(b"one").unwrap();
        drop(f1);

        let (p2, mut f2) = create_unique_installer_file("v9.9.9-test").expect("second file");
        f2.write_all(b"two").unwrap();
        drop(f2);

        assert_ne!(p1, p2);
        let _ = std::fs::remove_file(p1);
        let _ = std::fs::remove_file(p2);
    }
}
