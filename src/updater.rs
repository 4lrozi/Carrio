use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::HWND;
use windows::Win32::Networking::WinHttp::{
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryHeaders,
    WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetOption,
    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE, WINHTTP_OPTION_REDIRECT_POLICY,
    WINHTTP_OPTION_REDIRECT_POLICY_ALWAYS, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    MessageBoxW, IDYES, MB_ICONERROR, MB_ICONINFORMATION, MB_OK, MB_YESNO, SW_HIDE,
};

use crate::index;

pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
const RELEASES_API_URL: &str = "https://api.github.com/repos/4lrozi/Carrio/releases/latest";

static CHECKING: AtomicBool = AtomicBool::new(false);

#[derive(Debug, Clone, PartialEq)]
pub struct ReleaseInfo {
    pub tag: String,
    pub download_url: String,
}

pub fn parse_semver(tag: &str) -> Option<(u32, u32, u32)> {
    let clean = tag.trim().trim_start_matches(['v', 'V']);
    let core = clean.split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u32>().ok()?;
    let minor = parts.next()?.parse::<u32>().ok()?;
    let patch = parts.next()?.parse::<u32>().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((major, minor, patch))
}

pub fn is_newer_version(current: &str, latest_tag: &str) -> bool {
    match (parse_semver(current), parse_semver(latest_tag)) {
        (Some(cur), Some(lat)) => lat > cur,
        _ => false,
    }
}

pub fn parse_https_url(url: &str) -> Option<(String, u16, String)> {
    let rest = url.trim().strip_prefix("https://")?;
    if rest.is_empty() {
        return None;
    }
    let (host_port, path) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, "/"),
    };
    if host_port.is_empty() {
        return None;
    }
    let (host, port) = match host_port.split_once(':') {
        Some((h, p)) => (h, p.parse::<u16>().ok()?),
        None => (host_port, 443u16),
    };
    if host.is_empty() {
        return None;
    }
    Some((host.to_string(), port, path.to_string()))
}

fn extract_json_strings(json: &str, key: &str) -> Vec<String> {
    let needle = format!("\"{key}\"");
    let bytes = json.as_bytes();
    let mut out = Vec::new();
    let mut pos = 0usize;

    while let Some(found) = json[pos..].find(&needle) {
        let mut i = pos + found + needle.len();
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] != b':' {
            pos += found + needle.len();
            continue;
        }
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] != b'"' {
            pos = i;
            continue;
        }
        i += 1;

        let mut val = String::new();
        let mut chars = json[i..].char_indices();
        let mut end_rel = 0usize;
        let mut escaped = false;
        while let Some((rel, ch)) = chars.next() {
            if escaped {
                match ch {
                    '/' => val.push('/'),
                    '\\' => val.push('\\'),
                    '"' => val.push('"'),
                    'n' => val.push('\n'),
                    'r' => val.push('\r'),
                    't' => val.push('\t'),
                    other => val.push(other),
                }
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                end_rel = rel + 1;
                break;
            } else {
                val.push(ch);
            }
        }
        out.push(val);
        pos = i + end_rel.max(1);
    }

    out
}

pub fn parse_github_release_json(json: &str) -> Option<ReleaseInfo> {
    let tag = extract_json_strings(json, "tag_name").into_iter().next()?;
    let download_url = extract_json_strings(json, "browser_download_url")
        .into_iter()
        .find(|u| {
            let lower = u.to_ascii_lowercase();
            lower.starts_with("https://") && lower.ends_with("/carrio.exe")
        })?;
    Some(ReleaseInfo { tag, download_url })
}

struct WinHttpHandle(*mut c_void);

impl Drop for WinHttpHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let _ = WinHttpCloseHandle(self.0);
            }
        }
    }
}

fn to_u16_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn http_get_bytes(url: &str, max_bytes: usize) -> Result<Vec<u8>, String> {
    let (host, port, path) =
        parse_https_url(url).ok_or_else(|| "Invalid HTTPS URL".to_string())?;
    let host_w = to_u16_null(&host);
    let path_w = to_u16_null(&path);

    unsafe {
        let ua = to_u16_null(&format!("Carrio-Updater/{CURRENT_VERSION}"));
        let session_raw = WinHttpOpen(
            PCWSTR(ua.as_ptr()),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        );
        if session_raw.is_null() {
            return Err("WinHttpOpen failed".to_string());
        }
        let session = WinHttpHandle(session_raw);

        let policy = WINHTTP_OPTION_REDIRECT_POLICY_ALWAYS.to_le_bytes();
        let _ = WinHttpSetOption(
            Some(session.0),
            WINHTTP_OPTION_REDIRECT_POLICY,
            Some(&policy),
        );

        let conn_raw = WinHttpConnect(session.0, PCWSTR(host_w.as_ptr()), port, 0);
        if conn_raw.is_null() {
            return Err("WinHttpConnect failed".to_string());
        }
        let conn = WinHttpHandle(conn_raw);

        let req_raw = WinHttpOpenRequest(
            conn.0,
            w!("GET"),
            PCWSTR(path_w.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            WINHTTP_FLAG_SECURE,
        );
        if req_raw.is_null() {
            return Err("WinHttpOpenRequest failed".to_string());
        }
        let req = WinHttpHandle(req_raw);

        let headers: Vec<u16> = "Accept: application/vnd.github+json\r\n"
            .encode_utf16()
            .collect();
        WinHttpSendRequest(req.0, Some(&headers), None, 0, 0, 0)
            .map_err(|e| format!("Network request failed: {e}"))?;
        WinHttpReceiveResponse(req.0, std::ptr::null_mut())
            .map_err(|e| format!("Failed to receive response: {e}"))?;

        let mut status: u32 = 0;
        let mut status_len = std::mem::size_of::<u32>() as u32;
        let mut header_idx = 0u32;
        WinHttpQueryHeaders(
            req.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some((&mut status as *mut u32).cast::<c_void>()),
            &mut status_len,
            &mut header_idx,
        )
        .map_err(|e| format!("Failed to read HTTP status: {e}"))?;

        if status != 200 {
            return Err(format!("GitHub returned HTTP {status}"));
        }

        let mut out = Vec::new();
        let mut buf = [0u8; 16_384];
        loop {
            let mut read: u32 = 0;
            WinHttpReadData(req.0, buf.as_mut_ptr().cast::<c_void>(), buf.len() as u32, &mut read)
                .map_err(|e| format!("Failed reading download stream: {e}"))?;
            if read == 0 {
                break;
            }
            if out.len() + (read as usize) > max_bytes {
                return Err("Downloaded payload exceeded size limit".to_string());
            }
            out.extend_from_slice(&buf[..read as usize]);
        }

        Ok(out)
    }
}

pub fn check_latest_release() -> Result<Option<ReleaseInfo>, String> {
    let bytes = http_get_bytes(RELEASES_API_URL, 512 * 1024)?;
    let body = String::from_utf8(bytes).map_err(|_| "Invalid UTF-8 response".to_string())?;
    let info = parse_github_release_json(&body)
        .ok_or_else(|| "Release metadata did not include carrio.exe".to_string())?;

    if is_newer_version(CURRENT_VERSION, &info.tag) {
        Ok(Some(info))
    } else {
        Ok(None)
    }
}

pub fn download_and_apply(release: &ReleaseInfo) -> Result<(), String> {
    let bytes = http_get_bytes(&release.download_url, 20 * 1024 * 1024)?;
    if bytes.len() < 50_000 || &bytes[..2] != b"MZ" {
        return Err("Downloaded file is not a valid Windows executable".to_string());
    }

    let temp_exe = std::env::temp_dir().join("carrio-update.exe");
    std::fs::write(&temp_exe, &bytes)
        .map_err(|e| format!("Failed to write {}: {e}", temp_exe.display()))?;

    let temp_str = temp_exe.to_string_lossy();
    if !index::shell_open(&temp_str, Some("--update --quiet"), None, SW_HIDE) {
        return Err("Failed to launch downloaded updater".to_string());
    }
    Ok(())
}

fn show_msg(title: &str, body: &str, style: windows::Win32::UI::WindowsAndMessaging::MESSAGEBOX_STYLE) -> bool {
    let t = to_u16_null(title);
    let b = to_u16_null(body);
    unsafe { MessageBoxW(HWND::default(), PCWSTR(b.as_ptr()), PCWSTR(t.as_ptr()), style) == IDYES }
}

pub fn spawn_update_check(manual: bool) {
    if CHECKING
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return;
    }

    std::thread::spawn(move || {
        match check_latest_release() {
            Ok(Some(rel)) => {
                let prompt = format!(
                    "Carrio {} is available (you are running v{}).\n\nDownload and install the update now?",
                    rel.tag, CURRENT_VERSION
                );
                if show_msg("Carrio Update Available", &prompt, MB_YESNO | MB_ICONINFORMATION) {
                    if let Err(err) = download_and_apply(&rel) {
                        show_msg("Carrio Update Error", &err, MB_OK | MB_ICONERROR);
                    }
                }
            }
            Ok(None) => {
                if manual {
                    let msg = format!("Carrio v{} is already up to date.", CURRENT_VERSION);
                    show_msg("Carrio Up to Date", &msg, MB_OK | MB_ICONINFORMATION);
                }
            }
            Err(err) => {
                if manual {
                    let msg = format!("Could not check for updates:\n{err}");
                    show_msg("Carrio Update Check Failed", &msg, MB_OK | MB_ICONERROR);
                }
            }
        }
        CHECKING.store(false, Ordering::SeqCst);
        index::trim_working_set();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_semver_tags_cleanly() {
        assert_eq!(parse_semver("0.1.0"), Some((0, 1, 0)));
        assert_eq!(parse_semver("v1.2.3"), Some((1, 2, 3)));
        assert_eq!(parse_semver("V2.0.1-beta.1"), Some((2, 0, 1)));
        assert_eq!(parse_semver("1.2"), None);
        assert_eq!(parse_semver("not-a-version"), None);
    }

    #[test]
    fn compares_versions_correctly() {
        assert!(is_newer_version("0.1.0", "v0.1.1"));
        assert!(is_newer_version("0.1.0", "v0.2.0"));
        assert!(is_newer_version("0.9.9", "v1.0.0"));
        assert!(!is_newer_version("0.1.0", "v0.1.0"));
        assert!(!is_newer_version("0.2.0", "v0.1.9"));
    }

    #[test]
    fn parses_only_https_urls() {
        assert_eq!(
            parse_https_url("https://api.github.com/repos/4lrozi/Carrio/releases/latest"),
            Some((
                "api.github.com".to_string(),
                443,
                "/repos/4lrozi/Carrio/releases/latest".to_string()
            ))
        );
        assert_eq!(
            parse_https_url("https://example.com:8443/carrio.exe"),
            Some(("example.com".to_string(), 8443, "/carrio.exe".to_string()))
        );
        assert_eq!(parse_https_url("http://example.com/carrio.exe"), None);
    }

    #[test]
    fn extracts_release_tag_and_carrio_exe_asset() {
        let json = r#"{
          "tag_name": "v0.2.0",
          "assets": [
            {
              "name": "CarrioSetup.exe",
              "browser_download_url": "https:\/\/github.com\/4lrozi\/Carrio\/releases\/download\/v0.2.0\/CarrioSetup.exe"
            },
            {
              "name": "carrio.exe",
              "browser_download_url": "https:\/\/github.com\/4lrozi\/Carrio\/releases\/download\/v0.2.0\/carrio.exe"
            }
          ]
        }"#;
        assert_eq!(
            parse_github_release_json(json),
            Some(ReleaseInfo {
                tag: "v0.2.0".to_string(),
                download_url: "https://github.com/4lrozi/Carrio/releases/download/v0.2.0/carrio.exe"
                    .to_string(),
            })
        );
    }
}
