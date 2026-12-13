use std::collections::HashSet;
use std::ffi::c_void;
use std::fs::File;
use std::io::{BufRead, BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};

use windows::core::{w, PCWSTR, PWSTR};
use windows::Win32::Foundation::{ERROR_NO_MORE_ITEMS, ERROR_SUCCESS, HANDLE, HWND};
use windows::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives};
use windows::Win32::System::Com::{
    CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT_APARTMENTTHREADED,
};
use windows::Win32::System::Registry::{
    RegCloseKey, RegEnumKeyExW, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER,
    HKEY_LOCAL_MACHINE, KEY_READ, REG_SZ,
};
use windows::Win32::System::Threading::{GetCurrentProcess, SetProcessWorkingSetSize};
use windows::Win32::UI::Shell::{
    BHID_EnumItems, FOLDERID_AppsFolder, IEnumShellItems, IShellItem, SHGetKnownFolderItem,
    ShellExecuteW, KF_FLAG_DEFAULT, SIGDN_NORMALDISPLAY, SIGDN_PARENTRELATIVEPARSING,
};
use windows::Win32::UI::WindowsAndMessaging::{SHOW_WINDOW_CMD, SW_SHOWNORMAL};

use crate::fuzzy::{self, PreparedQuery};

const DRIVE_FIXED_TYPE: u32 = 3;
const MAX_FILES_INDEX: usize = 100_000;

#[derive(Clone, Debug, PartialEq)]
pub struct AppEntry {
    pub name: String,
    pub path: String,
    pub kind: &'static str,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FileMatch {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub score: i32,
}

pub fn trim_working_set() {
    unsafe {
        let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
    }
}

pub fn fixed_drives() -> Vec<PathBuf> {
    let mask = unsafe { GetLogicalDrives() };
    let mut drives = Vec::new();
    for i in 0..26u8 {
        if (mask & (1u32 << i)) != 0 {
            let letter = (b'A' + i) as char;
            let root = format!("{letter}:\\");
            let root_u16: Vec<u16> = root.encode_utf16().chain(std::iter::once(0)).collect();
            let dtype = unsafe { GetDriveTypeW(PCWSTR(root_u16.as_ptr())) };
            if dtype == DRIVE_FIXED_TYPE {
                drives.push(PathBuf::from(root));
            }
        }
    }
    drives
}

fn system_drive_prefix() -> String {
    std::env::var("SystemDrive")
        .unwrap_or_else(|_| "C:".to_string())
        .trim_end_matches(['\\', '/'])
        .to_ascii_uppercase()
}

pub fn is_skipped_dir(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "node_modules"
            | ".git"
            | ".hg"
            | ".svn"
            | "target"
            | "dist"
            | "build"
            | "__pycache__"
            | ".venv"
            | "venv"
            | ".next"
            | ".nuxt"
            | ".cache"
            | ".cargo"
            | ".rustup"
            | ".gradle"
            | ".nuget"
            | "obj"
            | "packages"
            | "$recycle.bin"
            | "system volume information"
            | "windows"
            | "winsxs"
            | "recovery"
            | "perflogs"
            | "windowsapps"
            | "appdata"
            | "temp"
            | "tmp"
            | "code cache"
            | "gpucache"
            | "shadercache"
            | "crashpad"
            | "msocache"
            | "programdata"
    )
}

pub fn scan_all_apps() -> Vec<AppEntry> {
    let mut entries = Vec::new();
    let mut seen = HashSet::new();

    // 1. Start Menu shortcuts
    let mut sm_roots = Vec::new();
    if let Ok(appdata) = std::env::var("APPDATA") {
        sm_roots.push(
            PathBuf::from(appdata)
                .join("Microsoft")
                .join("Windows")
                .join("Start Menu")
                .join("Programs"),
        );
    }
    sm_roots.push(PathBuf::from(
        r"C:\ProgramData\Microsoft\Windows\Start Menu\Programs",
    ));
    for root in sm_roots {
        if root.is_dir() {
            walk_dir(
                &root,
                0,
                usize::MAX,
                false,
                false,
                "Application",
                &mut seen,
                &mut entries,
            );
        }
    }

    // 2. Desktop shortcuts & executables (User, OneDrive, Public)
    let mut desk_roots = Vec::new();
    if let Ok(profile) = std::env::var("USERPROFILE") {
        let p = PathBuf::from(profile);
        desk_roots.push(p.join("Desktop"));
        desk_roots.push(p.join("OneDrive").join("Desktop"));
    }
    desk_roots.push(PathBuf::from(r"C:\Users\Public\Desktop"));
    for root in desk_roots {
        if root.is_dir() {
            walk_dir(
                &root,
                0,
                1,
                true,
                true,
                "Desktop Shortcut",
                &mut seen,
                &mut entries,
            );
        }
    }

    // 3. Steam games
    scan_steam_games(&mut seen, &mut entries);

    // 4. Microsoft Store / UWP / System Apps (FOLDERID_AppsFolder)
    scan_apps_folder(&mut seen, &mut entries);

    // 5. Windows App Paths registry (HKCU & HKLM)
    scan_app_paths(HKEY_CURRENT_USER, &mut seen, &mut entries);
    scan_app_paths(HKEY_LOCAL_MACHINE, &mut seen, &mut entries);

    // 6. Custom folders from folders.txt next to carrio.exe
    if let Some(cfg_path) = custom_folders_path() {
        if let Ok(content) = std::fs::read_to_string(cfg_path) {
            for dir in parse_custom_folders(&content) {
                if dir.is_dir() {
                    walk_dir(&dir, 0, 3, true, true, "Shortcut", &mut seen, &mut entries);
                }
            }
        }
    }

    // 7. Automatic all-drives executables (installed Program Files & non-system drives before Downloads/Documents)
    let sys_drive = system_drive_prefix();
    let mut sys_app_roots = Vec::new();
    let sys_root = PathBuf::from(format!("{sys_drive}\\"));
    sys_app_roots.push(sys_root.join("Program Files"));
    sys_app_roots.push(sys_root.join("Program Files (x86)"));
    if let Ok(local_app) = std::env::var("LOCALAPPDATA") {
        sys_app_roots.push(PathBuf::from(local_app).join("Programs"));
    }
    for dir in sys_app_roots {
        if dir.is_dir() {
            walk_dir(&dir, 0, 3, true, true, "Shortcut", &mut seen, &mut entries);
        }
    }

    for drive in fixed_drives() {
        let drive_prefix = drive
            .to_string_lossy()
            .trim_end_matches(['\\', '/'])
            .to_ascii_uppercase();
        if drive_prefix != sys_drive && drive.is_dir() {
            walk_dir(&drive, 0, 4, true, true, "Shortcut", &mut seen, &mut entries);
        }
    }

    if let Ok(profile) = std::env::var("USERPROFILE") {
        let p = PathBuf::from(profile);
        for dir in [p.join("Downloads"), p.join("Documents")] {
            if dir.is_dir() {
                walk_dir(&dir, 0, 3, true, true, "Shortcut", &mut seen, &mut entries);
            }
        }
    }

    entries.sort_by(|a, b| fuzzy::cmp_ignore_case(&a.name, &b.name));
    entries
}

fn push_entry(
    name: &str,
    path: String,
    kind: &'static str,
    seen: &mut HashSet<String>,
    out: &mut Vec<AppEntry>,
) {
    let trimmed = name.trim();
    if trimmed.is_empty()
        || trimmed.contains(['\t', '\r', '\n'])
        || path.contains(['\t', '\r', '\n'])
    {
        return;
    }
    let key = trimmed.to_lowercase();
    if seen.insert(key) {
        out.push(AppEntry {
            name: trimmed.to_string(),
            path,
            kind,
        });
    }
}

#[allow(clippy::too_many_arguments)]
fn walk_dir(
    dir: &Path,
    depth: usize,
    max_depth: usize,
    include_exe: bool,
    skip_dirs: bool,
    lnk_kind: &'static str,
    seen: &mut HashSet<String>,
    out: &mut Vec<AppEntry>,
) {
    let Ok(read_dir) = std::fs::read_dir(dir) else {
        return;
    };

    for entry in read_dir.flatten() {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_symlink() {
            continue;
        }
        let path = entry.path();
        if ft.is_dir() {
            if depth < max_depth {
                if skip_dirs {
                    if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                        if is_skipped_dir(name) {
                            continue;
                        }
                    }
                }
                walk_dir(
                    &path,
                    depth + 1,
                    max_depth,
                    include_exe,
                    skip_dirs,
                    lnk_kind,
                    seen,
                    out,
                );
            }
            continue;
        }

        let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
            continue;
        };
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };

        let kind = if ext.eq_ignore_ascii_case("lnk") {
            lnk_kind
        } else if ext.eq_ignore_ascii_case("url") {
            "Web Shortcut"
        } else if include_exe && ext.eq_ignore_ascii_case("exe") {
            if is_noisy_exe(stem) {
                continue;
            }
            "Executable"
        } else {
            continue;
        };

        push_entry(stem, path.to_string_lossy().into_owned(), kind, seen, out);
    }
}

fn data_dir_file(filename: &str) -> Option<PathBuf> {
    std::env::current_exe()
        .ok()?
        .parent()
        .map(|p| p.join(filename))
}

fn kind_from_str(s: &str) -> &'static str {
    match s {
        "Application" => "Application",
        "Desktop Shortcut" => "Desktop Shortcut",
        "Web Shortcut" => "Web Shortcut",
        "Executable" => "Executable",
        "Steam Game" => "Steam Game",
        "Windows App" => "Windows App",
        "Registered App" => "Registered App",
        "Shortcut" => "Shortcut",
        _ => "Application",
    }
}

pub fn serialize_apps_cache(apps: &[AppEntry]) -> String {
    let mut out = String::with_capacity(apps.len() * 64);
    for app in apps {
        if app.name.contains(['\t', '\r', '\n']) || app.path.contains(['\t', '\r', '\n']) {
            continue;
        }
        out.push_str(app.kind);
        out.push('\t');
        out.push_str(&app.name);
        out.push('\t');
        out.push_str(&app.path);
        out.push('\n');
    }
    out
}

pub fn parse_apps_cache(content: &str) -> Vec<AppEntry> {
    let mut entries = Vec::new();
    for line in content.lines() {
        let mut parts = line.splitn(3, '\t');
        let (Some(kind), Some(name), Some(path)) = (parts.next(), parts.next(), parts.next()) else {
            continue;
        };
        if !name.is_empty() && !path.is_empty() {
            entries.push(AppEntry {
                name: name.to_string(),
                path: path.to_string(),
                kind: kind_from_str(kind),
            });
        }
    }
    entries
}

pub fn load_apps_cache() -> Vec<AppEntry> {
    let Some(path) = data_dir_file("apps.tsv") else {
        return Vec::new();
    };
    let Ok(content) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    parse_apps_cache(&content)
}

pub fn save_apps_cache(apps: &[AppEntry]) {
    let Some(dest) = data_dir_file("apps.tsv") else {
        return;
    };
    let Some(tmp) = data_dir_file("apps.tsv.tmp") else {
        return;
    };
    let data = serialize_apps_cache(apps);
    if std::fs::write(&tmp, data).is_ok() {
        if dest.exists() {
            let _ = std::fs::remove_file(&dest);
        }
        let _ = std::fs::rename(&tmp, &dest);
    }
}

pub fn build_files_index() -> usize {
    let Some(dest) = data_dir_file("files.tsv") else {
        return 0;
    };
    let Some(tmp) = data_dir_file("files.tsv.tmp") else {
        return 0;
    };
    let Ok(file) = File::create(&tmp) else {
        return 0;
    };
    let mut writer = BufWriter::new(file);

    let mut roots: Vec<(PathBuf, usize)> = Vec::new();
    if let Ok(profile) = std::env::var("USERPROFILE") {
        let p = PathBuf::from(profile);
        for sub in ["Desktop", "Documents", "Downloads", "Pictures", "Videos", "Music"] {
            let dir = p.join(sub);
            if dir.is_dir() {
                roots.push((dir, 5));
            }
        }
        let od = p.join("OneDrive");
        for sub in ["Desktop", "Documents", "Pictures"] {
            let dir = od.join(sub);
            if dir.is_dir() {
                roots.push((dir, 4));
            }
        }
    }

    let sys_drive = system_drive_prefix();
    for drive in fixed_drives() {
        let drive_prefix = drive
            .to_string_lossy()
            .trim_end_matches(['\\', '/'])
            .to_ascii_uppercase();
        if drive_prefix != sys_drive && drive.is_dir() {
            roots.push((drive, 5));
        }
    }

    if let Some(cfg_path) = custom_folders_path() {
        if let Ok(content) = std::fs::read_to_string(cfg_path) {
            for dir in parse_custom_folders(&content) {
                if dir.is_dir() && !roots.iter().any(|(r, _)| dir.starts_with(r)) {
                    roots.push((dir, 5));
                }
            }
        }
    }

    let mut count = 0usize;
    for (root, max_depth) in roots {
        if count >= MAX_FILES_INDEX {
            break;
        }
        walk_files_to_tsv(&root, 0, max_depth, &mut count, &mut writer);
    }

    if writer.flush().is_err() {
        let _ = std::fs::remove_file(&tmp);
        return 0;
    }
    drop(writer);

    if dest.exists() {
        let _ = std::fs::remove_file(&dest);
    }
    if std::fs::rename(&tmp, &dest).is_err() {
        let _ = std::fs::remove_file(&tmp);
        return 0;
    }
    count
}

fn walk_files_to_tsv<W: Write>(
    dir: &Path,
    depth: usize,
    max_depth: usize,
    count: &mut usize,
    writer: &mut W,
) {
    if *count >= MAX_FILES_INDEX {
        return;
    }
    let Ok(read_dir) = std::fs::read_dir(dir) else {
        return;
    };

    for entry in read_dir.flatten() {
        if *count >= MAX_FILES_INDEX {
            break;
        }
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_symlink() {
            continue;
        }

        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if name.contains(['\t', '\r', '\n']) {
            continue;
        }
        let full = path.to_string_lossy();
        if full.contains(['\t', '\r', '\n']) {
            continue;
        }

        if ft.is_dir() {
            if is_skipped_dir(name) {
                continue;
            }
            let _ = writeln!(writer, "D\t{name}\t{full}");
            *count += 1;
            if depth < max_depth {
                walk_files_to_tsv(&path, depth + 1, max_depth, count, writer);
            }
        } else if !is_noisy_file_ext(name) {
            let _ = writeln!(writer, "F\t{name}\t{full}");
            *count += 1;
        }
    }
}

pub fn is_noisy_file_ext(name: &str) -> bool {
    let Some((_, ext)) = name.rsplit_once('.') else {
        return false;
    };
    let lower = ext.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "tmp"
            | "bak"
            | "chk"
            | "etl"
            | "log"
            | "pyc"
            | "pyo"
            | "o"
            | "obj"
            | "d"
            | "rmeta"
            | "rlib"
            | "pdb"
            | "ilk"
            | "tlog"
            | "idb"
            | "swp"
            | "swo"
            | "part"
            | "crdownload"
    )
}

fn ascii_subseq_ci(q_lower: &[u8], cand: &[u8]) -> bool {
    if q_lower.is_empty() {
        return false;
    }
    let mut qi = 0usize;
    for &b in cand {
        if b.to_ascii_lowercase() == q_lower[qi] {
            qi += 1;
            if qi == q_lower.len() {
                return true;
            }
        }
    }
    false
}

pub fn search_files_index(query: &str, max_results: usize) -> Vec<FileMatch> {
    let trimmed = query.trim();
    if trimmed.len() < 2 || max_results == 0 {
        return Vec::new();
    }
    let Some(path) = data_dir_file("files.tsv") else {
        return Vec::new();
    };
    let Ok(file) = File::open(path) else {
        return Vec::new();
    };
    search_files_from_reader(BufReader::with_capacity(64 * 1024, file), trimmed, max_results)
}

fn file_match_cmp(
    a_score: i32,
    a_dir: bool,
    a_name: &str,
    b_score: i32,
    b_dir: bool,
    b_name: &str,
) -> std::cmp::Ordering {
    b_score
        .cmp(&a_score)
        .then_with(|| b_dir.cmp(&a_dir))
        .then_with(|| fuzzy::cmp_ignore_case(a_name, b_name))
}

pub fn search_files_from_reader<R: BufRead>(
    mut reader: R,
    query: &str,
    max_results: usize,
) -> Vec<FileMatch> {
    let trimmed = query.trim();
    if trimmed.len() < 2 || max_results == 0 {
        return Vec::new();
    }

    let Some(pq) = PreparedQuery::new(trimmed) else {
        return Vec::new();
    };
    let q_is_ascii = trimmed.is_ascii();
    let q_lower_bytes = trimmed.to_ascii_lowercase().into_bytes();

    let mut matches: Vec<FileMatch> = Vec::with_capacity(max_results);
    let mut line = String::with_capacity(256);

    loop {
        line.clear();
        let Ok(n) = reader.read_line(&mut line) else {
            break;
        };
        if n == 0 {
            break;
        }
        let row = line.trim_end_matches(['\r', '\n']);
        let mut parts = row.splitn(3, '\t');
        let (Some(tag), Some(name), Some(path)) = (parts.next(), parts.next(), parts.next()) else {
            continue;
        };

        if q_is_ascii && !ascii_subseq_ci(&q_lower_bytes, name.as_bytes()) {
            continue;
        }

        let Some(score) = pq.score(name) else {
            continue;
        };
        let is_dir = tag == "D";

        if matches.len() == max_results {
            let last = &matches[max_results - 1];
            if file_match_cmp(score, is_dir, name, last.score, last.is_dir, &last.name)
                != std::cmp::Ordering::Less
            {
                continue;
            }
            matches.pop();
        }

        let pos = matches
            .binary_search_by(|m| file_match_cmp(m.score, m.is_dir, &m.name, score, is_dir, name))
            .unwrap_or_else(|e| e);
        matches.insert(
            pos,
            FileMatch {
                name: name.to_string(),
                path: path.to_string(),
                is_dir,
                score,
            },
        );
    }

    matches
}

pub fn is_noisy_exe(stem: &str) -> bool {
    let lower = stem.to_ascii_lowercase();
    const NOISE: &[&str] = &[
        "unins",
        "uninstall",
        "setup",
        "crash",
        "unitycrashhandler",
        "ue4prereq",
        "vc_redist",
        "vcredist",
        "dxsetup",
        "createdump",
        "updater",
        "update",
    ];
    NOISE.iter().any(|n| lower.contains(n))
}

pub fn custom_folders_path() -> Option<PathBuf> {
    data_dir_file("folders.txt")
}

pub fn parse_custom_folders(content: &str) -> Vec<PathBuf> {
    content
        .lines()
        .map(|l| l.trim())
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(|l| l.trim_matches('"').trim())
        .filter(|l| !l.is_empty())
        .map(PathBuf::from)
        .collect()
}

pub fn open_custom_folders_file() {
    let Some(path) = custom_folders_path() else {
        return;
    };
    if !path.exists() {
        let template = "\
# Carrio Custom Folders (one folder path per line)
# Carrio already auto-scans C:\\Program Files, Downloads, Documents, and all D:\\/extra drives.
# Add any extra custom folders here and click 'Re-index Apps & Files' in the tray menu.
#
# Example:
# C:\\PortableApps
";
        let _ = std::fs::write(&path, template);
    }
    launch_path(&path.to_string_lossy());
}

fn scan_steam_games(seen: &mut HashSet<String>, out: &mut Vec<AppEntry>) {
    let steam_root = read_reg_sz(
        HKEY_CURRENT_USER,
        w!(r"Software\Valve\Steam"),
        Some(w!("SteamPath")),
    )
    .map(PathBuf::from)
    .filter(|p| p.is_dir())
    .unwrap_or_else(|| PathBuf::from(r"C:\Program Files (x86)\Steam"));

    if !steam_root.is_dir() {
        return;
    }

    let mut libs = Vec::new();
    let vdf_path = steam_root.join("steamapps").join("libraryfolders.vdf");
    if let Ok(vdf) = std::fs::read_to_string(&vdf_path) {
        libs = parse_steam_library_folders(&vdf);
    }
    if !libs.iter().any(|p| p == &steam_root) {
        libs.insert(0, steam_root);
    }

    for lib in libs {
        let steamapps = lib.join("steamapps");
        let Ok(entries) = std::fs::read_dir(&steamapps) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if name.starts_with("appmanifest_") && name.ends_with(".acf") {
                if let Ok(acf) = std::fs::read_to_string(&path) {
                    if let Some((appid, game_name)) = parse_steam_manifest(&acf) {
                        push_entry(
                            &game_name,
                            format!("steam://rungameid/{appid}"),
                            "Steam Game",
                            seen,
                            out,
                        );
                    }
                }
            }
        }
    }
}

pub fn parse_steam_library_folders(vdf: &str) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    for line in vdf.lines() {
        if let Some((k, v)) = parse_vdf_kv(line) {
            if k.eq_ignore_ascii_case("path") && !v.is_empty() {
                let unescaped = v.replace("\\\\", "\\");
                dirs.push(PathBuf::from(unescaped));
            }
        }
    }
    dirs
}

pub fn parse_steam_manifest(acf: &str) -> Option<(String, String)> {
    let mut appid: Option<String> = None;
    let mut name: Option<String> = None;

    for line in acf.lines() {
        if let Some((k, v)) = parse_vdf_kv(line) {
            if k.eq_ignore_ascii_case("appid") && !v.is_empty() {
                appid = Some(v);
            } else if k.eq_ignore_ascii_case("name") && !v.is_empty() {
                name = Some(v);
            }
        }
    }

    let id = appid?;
    let title = name?;
    let lower = title.to_ascii_lowercase();
    if lower.contains("steamworks common redistributables")
        || lower.starts_with("proton ")
        || lower == "proton"
        || lower.contains("steam linux runtime")
    {
        return None;
    }

    Some((id, title))
}

fn parse_vdf_kv(line: &str) -> Option<(String, String)> {
    let mut parts = Vec::with_capacity(2);
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        if c == '"' {
            let mut buf = String::new();
            let mut escaped = false;
            for ch in chars.by_ref() {
                if escaped {
                    if ch == '\\' {
                        buf.push('\\');
                        buf.push('\\');
                    } else {
                        buf.push(ch);
                    }
                    escaped = false;
                } else if ch == '\\' {
                    escaped = true;
                } else if ch == '"' {
                    break;
                } else {
                    buf.push(ch);
                }
            }
            parts.push(buf);
            if parts.len() == 2 {
                return Some((parts.remove(0), parts.remove(0)));
            }
        }
    }
    None
}

fn scan_apps_folder(seen: &mut HashSet<String>, out: &mut Vec<AppEntry>) {
    unsafe {
        let co_hr = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let co_init = co_hr.is_ok();

        if let Ok(folder) = SHGetKnownFolderItem::<_, IShellItem>(
            &FOLDERID_AppsFolder,
            KF_FLAG_DEFAULT,
            HANDLE::default(),
        ) {
            if let Ok(enumerator) = folder.BindToHandler::<_, IEnumShellItems>(None, &BHID_EnumItems)
            {
                let mut slot: [Option<IShellItem>; 1] = [None];
                let mut fetched = 0u32;
                while enumerator.Next(&mut slot, Some(&mut fetched)).is_ok() && fetched == 1 {
                    if let Some(item) = slot[0].take() {
                        if let (Some(name), Some(aumid)) = (
                            shell_item_display_name(&item, SIGDN_NORMALDISPLAY),
                            shell_item_display_name(&item, SIGDN_PARENTRELATIVEPARSING),
                        ) {
                            push_entry(
                                &name,
                                format!("shell:AppsFolder\\{aumid}"),
                                "Windows App",
                                seen,
                                out,
                            );
                        }
                    }
                    fetched = 0;
                }
            }
        }

        if co_init {
            CoUninitialize();
        }
    }
}

unsafe fn shell_item_display_name(
    item: &IShellItem,
    sigdn: windows::Win32::UI::Shell::SIGDN,
) -> Option<String> {
    let pwstr = item.GetDisplayName(sigdn).ok()?;
    let res = pwstr.to_string().ok();
    CoTaskMemFree(Some(pwstr.0 as *const c_void));
    res.filter(|s| !s.trim().is_empty())
}

fn scan_app_paths(root: HKEY, seen: &mut HashSet<String>, out: &mut Vec<AppEntry>) {
    let subkey = w!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths");
    let mut hkey = HKEY::default();
    if unsafe { RegOpenKeyExW(root, subkey, 0, KEY_READ, &mut hkey) } != ERROR_SUCCESS {
        return;
    }

    let mut idx = 0u32;
    let mut name_buf = [0u16; 260];

    loop {
        let mut name_len = name_buf.len() as u32;
        let status = unsafe {
            RegEnumKeyExW(
                hkey,
                idx,
                PWSTR(name_buf.as_mut_ptr()),
                &mut name_len,
                None,
                PWSTR::null(),
                None,
                None,
            )
        };
        if status == ERROR_NO_MORE_ITEMS || status != ERROR_SUCCESS {
            break;
        }
        idx += 1;

        let sub_name = String::from_utf16_lossy(&name_buf[..name_len as usize]);
        let sub_u16: Vec<u16> = sub_name.encode_utf16().chain(std::iter::once(0)).collect();
        if let Some(raw_val) = read_reg_sz(hkey, PCWSTR(sub_u16.as_ptr()), None) {
            let exe_path = raw_val.trim().trim_matches('"').trim().to_string();
            if !exe_path.is_empty() && Path::new(&exe_path).is_file() {
                let display = Path::new(&sub_name)
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or(&sub_name);
                push_entry(display, exe_path, "Registered App", seen, out);
            }
        }
    }

    unsafe {
        let _ = RegCloseKey(hkey);
    }
}

fn read_reg_sz(root: HKEY, subkey: PCWSTR, value_name: Option<PCWSTR>) -> Option<String> {
    let mut hkey = HKEY::default();
    if unsafe { RegOpenKeyExW(root, subkey, 0, KEY_READ, &mut hkey) } != ERROR_SUCCESS {
        return None;
    }

    let val_ptr = value_name.unwrap_or(PCWSTR::null());
    let mut reg_type = REG_SZ;
    let mut byte_len = 0u32;
    let res = unsafe {
        RegQueryValueExW(
            hkey,
            val_ptr,
            None,
            Some(&mut reg_type),
            None,
            Some(&mut byte_len),
        )
    };

    if res != ERROR_SUCCESS || byte_len == 0 {
        unsafe {
            let _ = RegCloseKey(hkey);
        }
        return None;
    }

    let u16_len = (byte_len as usize / 2) + 1;
    let mut buf = vec![0u16; u16_len];
    let mut actual_bytes = (buf.len() * 2) as u32;
    let res2 = unsafe {
        RegQueryValueExW(
            hkey,
            val_ptr,
            None,
            Some(&mut reg_type),
            Some(buf.as_mut_ptr() as *mut u8),
            Some(&mut actual_bytes),
        )
    };
    unsafe {
        let _ = RegCloseKey(hkey);
    }

    if res2 != ERROR_SUCCESS {
        return None;
    }

    let chars = (actual_bytes as usize / 2).min(buf.len());
    let s = String::from_utf16_lossy(&buf[..chars]);
    let trimmed = s.trim_end_matches('\0').trim().to_string();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed)
    }
}

pub fn launch_path(path: &str) -> bool {
    if path.starts_with(r"shell:AppsFolder\") {
        return shell_open("explorer.exe", Some(path), None, SW_SHOWNORMAL);
    }

    let workdir = if path.to_ascii_lowercase().ends_with(".exe") {
        Path::new(path)
            .parent()
            .and_then(|p| p.to_str())
            .filter(|s| !s.is_empty())
    } else {
        None
    };

    shell_open(path, None, workdir, SW_SHOWNORMAL)
}

pub fn shell_open(
    file: &str,
    params: Option<&str>,
    workdir: Option<&str>,
    show: SHOW_WINDOW_CMD,
) -> bool {
    let file_w: Vec<u16> = file.encode_utf16().chain(std::iter::once(0)).collect();
    let params_w: Option<Vec<u16>> =
        params.map(|p| p.encode_utf16().chain(std::iter::once(0)).collect());
    let workdir_w: Option<Vec<u16>> =
        workdir.map(|d| d.encode_utf16().chain(std::iter::once(0)).collect());

    let params_ptr = params_w
        .as_ref()
        .map_or(PCWSTR::null(), |v| PCWSTR(v.as_ptr()));
    let workdir_ptr = workdir_w
        .as_ref()
        .map_or(PCWSTR::null(), |v| PCWSTR(v.as_ptr()));

    let res = unsafe {
        ShellExecuteW(
            HWND::default(),
            w!("open"),
            PCWSTR(file_w.as_ptr()),
            params_ptr,
            workdir_ptr,
            show,
        )
    };
    (res.0 as isize) > 32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_steam_library_folders_with_escaped_backslashes() {
        let vdf = r#"
"libraryfolders"
{
    "0"
    {
        "path"        "C:\\Program Files (x86)\\Steam"
    }
    "1"
    {
        "path"        "D:\\Gaming\\SteamLibrary"
    }
}
"#;
        let libs = parse_steam_library_folders(vdf);
        assert_eq!(
            libs,
            vec![
                PathBuf::from(r"C:\Program Files (x86)\Steam"),
                PathBuf::from(r"D:\Gaming\SteamLibrary"),
            ]
        );
    }

    #[test]
    fn parses_steam_manifest_and_filters_runtimes() {
        let game = r#"
"AppState"
{
    "appid"     "730"
    "name"      "Counter-Strike 2"
}
"#;
        assert_eq!(
            parse_steam_manifest(game),
            Some(("730".to_string(), "Counter-Strike 2".to_string()))
        );

        let redist = r#"
"AppState"
{
    "appid"     "228980"
    "name"      "Steamworks Common Redistributables"
}
"#;
        assert_eq!(parse_steam_manifest(redist), None);

        let proton = r#"
"AppState"
{
    "appid"     "1493710"
    "name"      "Proton Experimental"
}
"#;
        assert_eq!(parse_steam_manifest(proton), None);
    }

    #[test]
    fn parses_custom_folders_ignoring_comments_and_quotes() {
        let cfg = "
# Custom game folders
   
\"D:\\Gaming\"
C:\\Tools
# C:\\Ignored
";
        assert_eq!(
            parse_custom_folders(cfg),
            vec![PathBuf::from(r"D:\Gaming"), PathBuf::from(r"C:\Tools")]
        );
    }

    #[test]
    fn noisy_exe_filter_skips_installers_and_crash_handlers() {
        assert!(is_noisy_exe("unins000"));
        assert!(is_noisy_exe("UnityCrashHandler64"));
        assert!(is_noisy_exe("vc_redist.x64"));
        assert!(is_noisy_exe("GameUpdater"));
        assert!(!is_noisy_exe("LunaOnline"));
        assert!(!is_noisy_exe("RobloxStudioBeta"));
    }

    #[test]
    fn skipped_dir_filter_blocks_os_and_dev_noise() {
        assert!(is_skipped_dir("node_modules"));
        assert!(is_skipped_dir("Windows"));
        assert!(is_skipped_dir("$RECYCLE.BIN"));
        assert!(is_skipped_dir("target"));
        assert!(!is_skipped_dir("Gaming"));
        assert!(!is_skipped_dir("DMO_GSP Old -1"));
    }

    #[test]
    fn apps_cache_roundtrip_preserves_entries() {
        let apps = vec![
            AppEntry {
                name: "GDMO".into(),
                path: r"D:\Gaming\DMO_GSP Old -1\GDMO.exe".into(),
                kind: "Executable",
            },
            AppEntry {
                name: "Counter-Strike 2".into(),
                path: "steam://rungameid/730".into(),
                kind: "Steam Game",
            },
        ];
        let tsv = serialize_apps_cache(&apps);
        let parsed = parse_apps_cache(&tsv);
        assert_eq!(parsed, apps);
    }

    #[test]
    fn search_files_from_reader_ranks_files_and_folders() {
        let tsv = "\
D\tDMO_GSP Old -1\tD:\\Gaming\\DMO_GSP Old -1
F\tGDMO.exe\tD:\\Gaming\\DMO_GSP Old -1\\GDMO.exe
F\tnotes.txt\tC:\\Users\\HP ENVY\\Documents\\notes.txt
";
        let res = search_files_from_reader(tsv.as_bytes(), "gdmo", 5);
        assert_eq!(res.len(), 1);
        assert_eq!(res[0].name, "GDMO.exe");
        assert!(!res[0].is_dir);

        let dir_res = search_files_from_reader(tsv.as_bytes(), "dmo", 5);
        assert_eq!(dir_res.len(), 2);
        assert!(dir_res.iter().any(|m| m.is_dir && m.name == "DMO_GSP Old -1"));

        let top_one = search_files_from_reader(tsv.as_bytes(), "dmo", 1);
        assert_eq!(top_one.len(), 1);
        assert_eq!(top_one[0].name, "DMO_GSP Old -1");
    }

    #[test]
    fn noisy_file_ext_filters_temp_and_build_artifacts() {
        assert!(is_noisy_file_ext("scratch.tmp"));
        assert!(is_noisy_file_ext("cache.CHK"));
        assert!(is_noisy_file_ext("debug.pdb"));
        assert!(!is_noisy_file_ext("notes.txt"));
        assert!(!is_noisy_file_ext("README"));
    }
}
