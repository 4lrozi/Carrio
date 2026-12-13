use std::collections::HashSet;
use std::path::Path;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{BOOLEAN, HWND};
use windows::Win32::System::Power::SetSuspendState;
use windows::Win32::System::Shutdown::LockWorkStation;
use windows::Win32::UI::Shell::SHEmptyRecycleBinW;
use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;

use crate::calc;
use crate::clipboard;
use crate::fuzzy::{self, PreparedQuery};
use crate::index::{self, AppEntry, FileMatch};

const MAX_RESULTS: usize = 8;

#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    LaunchPath(String),
    CopyText(String),
    OpenUrl(String),
    Lock,
    Sleep,
    Settings,
    Cmd,
    PowerShell,
    TaskMgr,
    EmptyBin,
    Restart,
    Shutdown,
    WebSearch(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct SearchResult {
    pub title: String,
    pub subtitle: String,
    pub badge: &'static str,
    pub action: Action,
}

pub fn is_direct_path(input: &str) -> bool {
    let s = input.trim();
    let bytes = s.as_bytes();
    let drive_path = bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/');
    let unc_path = s.starts_with(r"\\") && s.len() > 2;
    drive_path || unc_path
}

pub fn parse_url(input: &str) -> Option<String> {
    let s = input.trim();
    if s.is_empty() || s.contains(char::is_whitespace) || is_direct_path(s) {
        return None;
    }

    let lower = s.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        let after_scheme = s.split_once("://")?.1;
        if after_scheme.is_empty() {
            return None;
        }
        return Some(s.to_string());
    }

    let host_port = s.split(['/', '?', '#']).next()?;
    let host = host_port.split(':').next()?;
    let (prefix, tld) = host.rsplit_once('.')?;
    if prefix.is_empty()
        || tld.len() < 2
        || tld.len() > 12
        || !tld.bytes().all(|b| b.is_ascii_alphabetic())
    {
        return None;
    }
    if !host
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
    {
        return None;
    }

    Some(format!("https://{s}"))
}

pub fn google_search_url(query: &str) -> String {
    let mut encoded = String::with_capacity(query.len() * 2);
    for byte in query.trim().as_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                encoded.push(*byte as char);
            }
            b' ' => encoded.push('+'),
            b => {
                use std::fmt::Write;
                let _ = write!(&mut encoded, "%{b:02X}");
            }
        }
    }
    format!("https://www.google.com/search?q={encoded}")
}

struct SysCmd {
    keyword: &'static str,
    title: &'static str,
    subtitle: &'static str,
    destructive: bool,
    action: Action,
}

fn system_commands() -> [SysCmd; 9] {
    [
        SysCmd {
            keyword: "lock",
            title: "Lock Screen",
            subtitle: "Lock workstation",
            destructive: false,
            action: Action::Lock,
        },
        SysCmd {
            keyword: "sleep",
            title: "Sleep",
            subtitle: "Put PC to sleep",
            destructive: false,
            action: Action::Sleep,
        },
        SysCmd {
            keyword: "settings",
            title: "Windows Settings",
            subtitle: "Open ms-settings:",
            destructive: false,
            action: Action::Settings,
        },
        SysCmd {
            keyword: "cmd",
            title: "Command Prompt",
            subtitle: "Launch cmd.exe",
            destructive: false,
            action: Action::Cmd,
        },
        SysCmd {
            keyword: "powershell",
            title: "Windows PowerShell",
            subtitle: "Launch powershell.exe",
            destructive: false,
            action: Action::PowerShell,
        },
        SysCmd {
            keyword: "taskmgr",
            title: "Task Manager",
            subtitle: "Launch taskmgr.exe",
            destructive: false,
            action: Action::TaskMgr,
        },
        SysCmd {
            keyword: "empty bin",
            title: "Empty Recycle Bin",
            subtitle: "Clear Recycle Bin (with confirmation)",
            destructive: false,
            action: Action::EmptyBin,
        },
        SysCmd {
            keyword: "restart",
            title: "Restart PC",
            subtitle: "System Power — Reboot immediately",
            destructive: true,
            action: Action::Restart,
        },
        SysCmd {
            keyword: "shutdown",
            title: "Shut Down PC",
            subtitle: "System Power — Power off immediately",
            destructive: true,
            action: Action::Shutdown,
        },
    ]
}

pub fn match_system_commands(input: &str) -> Vec<SearchResult> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }

    let (has_prefix, body) = if let Some(rest) = trimmed.strip_prefix('>') {
        (true, rest.trim())
    } else {
        (false, trimmed)
    };
    let lower = body.to_ascii_lowercase();

    let mut out = Vec::new();
    for cmd in system_commands() {
        let matched = if cmd.destructive {
            lower == cmd.keyword
        } else if has_prefix {
            lower.is_empty() || cmd.keyword.starts_with(&lower)
        } else {
            lower == cmd.keyword
        };

        if matched {
            out.push(SearchResult {
                title: cmd.title.to_string(),
                subtitle: cmd.subtitle.to_string(),
                badge: "COMMAND",
                action: cmd.action,
            });
        }
    }
    out
}

#[allow(dead_code)]
pub fn build_results(query: &str, apps: &[AppEntry]) -> Vec<SearchResult> {
    build_results_with_files(query, apps, &[])
}

fn push_file_result(results: &mut Vec<SearchResult>, file: &FileMatch) {
    let parent = Path::new(&file.path)
        .parent()
        .and_then(|p| p.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or(if file.is_dir { "Folder" } else { "File" });
    results.push(SearchResult {
        title: file.name.clone(),
        subtitle: parent.to_string(),
        badge: if file.is_dir { "DIR" } else { "FILE" },
        action: Action::LaunchPath(file.path.clone()),
    });
}

pub fn build_results_with_files(
    query: &str,
    apps: &[AppEntry],
    files: &[FileMatch],
) -> Vec<SearchResult> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }

    let mut results = Vec::with_capacity(MAX_RESULTS);

    // Explicit `f <query>` file & folder search mode
    if trimmed.len() > 2 && trimmed[..2].eq_ignore_ascii_case("f ") {
        let q = trimmed[2..].trim();
        if !q.is_empty() {
            for f in files {
                if results.len() >= MAX_RESULTS - 1 {
                    break;
                }
                push_file_result(&mut results, f);
            }
            results.push(SearchResult {
                title: format!("Search Google for \"{q}\""),
                subtitle: "Press Enter to search in browser".to_string(),
                badge: "WEB",
                action: Action::WebSearch(q.to_string()),
            });
            return results;
        }
    }

    let mut has_explicit_search = false;
    let mut is_calc_match = false;

    // 1. Live Calculator / Unit Converter
    if let Some(c) = calc::evaluate(trimmed) {
        is_calc_match = true;
        let badge = if c.subtitle.starts_with("Unit") {
            "UNIT"
        } else {
            "CALC"
        };
        results.push(SearchResult {
            title: c.value.clone(),
            subtitle: c.subtitle,
            badge,
            action: Action::CopyText(c.value),
        });
    }

    // 2. Explicit `g <query>` Google search
    if trimmed.len() > 2 && trimmed[..2].eq_ignore_ascii_case("g ") {
        let q = trimmed[2..].trim();
        if !q.is_empty() {
            has_explicit_search = true;
            results.push(SearchResult {
                title: format!("Search Google for \"{q}\""),
                subtitle: "Open default browser".to_string(),
                badge: "WEB",
                action: Action::WebSearch(q.to_string()),
            });
        }
    }

    // 3. Direct filesystem path
    if is_direct_path(trimmed) {
        results.push(SearchResult {
            title: format!("Open {trimmed}"),
            subtitle: "Open path in Explorer".to_string(),
            badge: "PATH",
            action: Action::LaunchPath(trimmed.to_string()),
        });
    }

    // 4. Direct URL
    if let Some(url) = parse_url(trimmed) {
        results.push(SearchResult {
            title: format!("Open {url}"),
            subtitle: "Open in default browser".to_string(),
            badge: "URL",
            action: Action::OpenUrl(url),
        });
    }

    // 5. Explicit System Commands
    let non_fallback_limit = MAX_RESULTS - usize::from(!has_explicit_search);
    for cmd_res in match_system_commands(trimmed) {
        if results.len() >= non_fallback_limit {
            break;
        }
        results.push(cmd_res);
    }

    // 6. Fuzzy App / Game Matches
    let mut emitted_paths: HashSet<String> = HashSet::new();
    if !trimmed.starts_with('>') {
        if let Some(pq) = PreparedQuery::new(trimmed) {
            let mut app_matches: Vec<(i32, &AppEntry)> = apps
                .iter()
                .filter_map(|app| pq.score(&app.name).map(|s| (s, app)))
                .collect();
            app_matches.sort_by(|a, b| {
                b.0.cmp(&a.0)
                    .then_with(|| fuzzy::cmp_ignore_case(&a.1.name, &b.1.name))
            });

            let app_cap = if files.is_empty() || is_calc_match {
                non_fallback_limit
            } else {
                5.min(non_fallback_limit)
            };
            for (_, app) in app_matches {
                if results.len() >= app_cap {
                    break;
                }
                let badge = match app.kind {
                    "Steam Game" => "GAME",
                    "Windows App" => "UWP",
                    "Executable" => "EXE",
                    _ => "APP",
                };
                emitted_paths.insert(app.path.to_lowercase());
                results.push(SearchResult {
                    title: app.name.clone(),
                    subtitle: app.kind.to_string(),
                    badge,
                    action: Action::LaunchPath(app.path.clone()),
                });
            }
        }

        // 7. File & Folder Matches (suppressed for math/unit queries; use `f ` to force files)
        if !is_calc_match {
            for f in files {
                if results.len() >= non_fallback_limit {
                    break;
                }
                if emitted_paths.contains(&f.path.to_lowercase()) {
                    continue;
                }
                push_file_result(&mut results, f);
            }
        }
    }

    // 8. Fallback Google search at the bottom
    if !has_explicit_search && results.len() < MAX_RESULTS {
        results.push(SearchResult {
            title: format!("Search Google for \"{trimmed}\""),
            subtitle: "Press Enter to search in browser".to_string(),
            badge: "WEB",
            action: Action::WebSearch(trimmed.to_string()),
        });
    }

    results
}

pub fn execute_action(action: &Action) {
    match action {
        Action::LaunchPath(path) | Action::OpenUrl(path) => {
            index::launch_path(path);
        }
        Action::CopyText(text) => {
            clipboard::copy_text(text);
        }
        Action::WebSearch(query) => {
            let url = google_search_url(query);
            index::launch_path(&url);
        }
        Action::Lock => {
            let _ = unsafe { LockWorkStation() };
        }
        Action::Sleep => {
            unsafe {
                SetSuspendState(BOOLEAN(0), BOOLEAN(0), BOOLEAN(0));
            }
        }
        Action::Settings => {
            index::launch_path("ms-settings:");
        }
        Action::Cmd => {
            index::launch_path("cmd.exe");
        }
        Action::PowerShell => {
            index::launch_path("powershell.exe");
        }
        Action::TaskMgr => {
            index::launch_path("taskmgr.exe");
        }
        Action::EmptyBin => {
            let _ = unsafe { SHEmptyRecycleBinW(HWND::default(), PCWSTR::null(), 0) };
        }
        Action::Restart => {
            index::shell_open("shutdown.exe", Some("/r /t 0"), None, SW_HIDE);
        }
        Action::Shutdown => {
            index::shell_open("shutdown.exe", Some("/s /t 0"), None, SW_HIDE);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direct_path_detection() {
        assert!(is_direct_path(r"C:\Users\HP ENVY"));
        assert!(is_direct_path(r"D:/Carrio"));
        assert!(is_direct_path(r"\\server\share"));
        assert!(!is_direct_path("notepad"));
        assert!(!is_direct_path("C:"));
    }

    #[test]
    fn url_detection_handles_schemes_domains_and_decimals() {
        assert_eq!(
            parse_url("https://rust-lang.org"),
            Some("https://rust-lang.org".to_string())
        );
        assert_eq!(
            parse_url("github.com/rust-lang"),
            Some("https://github.com/rust-lang".to_string())
        );
        assert_eq!(parse_url("3.14"), None);
        assert_eq!(parse_url("hello world"), None);
        assert_eq!(parse_url(r"C:\Windows"), None);
    }

    #[test]
    fn google_url_encodes_spaces_and_symbols() {
        assert_eq!(
            google_search_url("rust win32 & gdi"),
            "https://www.google.com/search?q=rust+win32+%26+gdi"
        );
    }

    #[test]
    fn destructive_commands_require_exact_match() {
        assert!(match_system_commands("rest").is_empty());
        assert!(match_system_commands("shut").is_empty());
        assert!(match_system_commands(">re").is_empty());
        assert!(match_system_commands(">sh").is_empty());

        let restart = match_system_commands(">restart");
        assert_eq!(restart.len(), 1);
        assert_eq!(restart[0].action, Action::Restart);

        let shutdown = match_system_commands("shutdown");
        assert_eq!(shutdown.len(), 1);
        assert_eq!(shutdown[0].action, Action::Shutdown);

        let lock = match_system_commands(">lo");
        assert_eq!(lock.len(), 1);
        assert_eq!(lock[0].action, Action::Lock);
    }

    #[test]
    fn build_results_orders_calc_apps_and_fallback() {
        let apps = vec![
            AppEntry {
                name: "Calculator".into(),
                path: r"C:\calc.lnk".into(),
                kind: "Application",
            },
            AppEntry {
                name: "Notepad".into(),
                path: r"C:\notepad.lnk".into(),
                kind: "Application",
            },
        ];

        let res = build_results("2 + 2", &apps);
        assert_eq!(res.first().unwrap().badge, "CALC");
        assert_eq!(res.first().unwrap().title, "4");
        assert_eq!(res.last().unwrap().badge, "WEB");

        let explicit_web = build_results("g rust windows", &apps);
        assert_eq!(explicit_web.len(), 1);
        assert_eq!(
            explicit_web[0].action,
            Action::WebSearch("rust windows".into())
        );
    }

    #[test]
    fn file_prefix_and_dedup_work_cleanly() {
        let apps = vec![AppEntry {
            name: "GDMO".into(),
            path: r"D:\Gaming\DMO_GSP Old -1\GDMO.exe".into(),
            kind: "Executable",
        }];
        let files = vec![
            FileMatch {
                name: "GDMO.exe".into(),
                path: r"D:\Gaming\DMO_GSP Old -1\GDMO.exe".into(),
                is_dir: false,
                score: 5000,
            },
            FileMatch {
                name: "DMO_GSP Old -1".into(),
                path: r"D:\Gaming\DMO_GSP Old -1".into(),
                is_dir: true,
                score: 3000,
            },
        ];

        let merged = build_results_with_files("gdmo", &apps, &files);
        let exe_count = merged
            .iter()
            .filter(|r| r.action == Action::LaunchPath(r"D:\Gaming\DMO_GSP Old -1\GDMO.exe".into()))
            .count();
        assert_eq!(exe_count, 1);

        let f_only = build_results_with_files("f dmo", &apps, &files);
        assert_eq!(f_only[0].badge, "FILE");
        assert_eq!(f_only[1].badge, "DIR");
        assert_eq!(f_only.last().unwrap().badge, "WEB");

        let calc_clean = build_results_with_files("2+2", &apps, &files);
        assert_eq!(calc_clean[0].badge, "CALC");
        assert!(!calc_clean.iter().any(|r| r.badge == "FILE"));
    }
}
