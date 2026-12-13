use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, POINT, SIZE, TRUE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateBitmap, CreatePen, CreateSolidBrush, DeleteObject, Ellipse, GetObjectW, GetStockObject,
    LineTo, MoveToEx, Polygon, RoundRect, SelectObject, BITMAP, HBITMAP, HDC, NULL_BRUSH,
    PS_SOLID,
};
use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows::Win32::UI::Shell::{
    IShellItemImageFactory, SHCreateItemFromParsingName, SHGetFileInfoW, SHFILEINFOW, SHGFI_ICON,
    SHGFI_LARGEICON, SHGFI_USEFILEATTRIBUTES, SIIGBF_BIGGERSIZEOK, SIIGBF_ICONONLY,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateIconIndirect, DestroyIcon, DrawIconEx, PostMessageW, DI_NORMAL, HICON, ICONINFO,
};

use crate::commands::{Action, SearchResult};

const MAX_CACHED_ICONS: usize = 96;

const fn rgb(r: u8, g: u8, b: u8) -> COLORREF {
    COLORREF(((b as u32) << 16) | ((g as u32) << 8) | (r as u32))
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum IconKey {
    Path(String),
    Ext(String),
    Folder,
    Uwp(String),
    Glyph(GlyphKind),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GlyphKind {
    Calc,
    Unit,
    Web,
    Url,
    Command,
    Power,
    Terminal,
    Game,
    AppFallback,
    FileFallback,
}

pub fn icon_key_for_result(res: &SearchResult) -> IconKey {
    match &res.action {
        Action::CopyText(_) => {
            if res.badge == "UNIT" {
                IconKey::Glyph(GlyphKind::Unit)
            } else {
                IconKey::Glyph(GlyphKind::Calc)
            }
        }
        Action::WebSearch(_) => IconKey::Glyph(GlyphKind::Web),
        Action::OpenUrl(_) => IconKey::Glyph(GlyphKind::Url),
        Action::Cmd | Action::PowerShell => IconKey::Glyph(GlyphKind::Terminal),
        Action::Lock | Action::Sleep | Action::Restart | Action::Shutdown => {
            IconKey::Glyph(GlyphKind::Power)
        }
        Action::Settings | Action::TaskMgr | Action::EmptyBin => IconKey::Glyph(GlyphKind::Command),
        Action::LaunchPath(path) => {
            let lower = path.to_ascii_lowercase();
            if lower.starts_with(r"shell:appsfolder\") {
                IconKey::Uwp(path.clone())
            } else if lower.starts_with("steam://") {
                IconKey::Glyph(GlyphKind::Game)
            } else if res.badge == "DIR" {
                IconKey::Folder
            } else if res.badge == "FILE" {
                let ext = Path::new(path)
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(|e| e.to_ascii_lowercase())
                    .unwrap_or_default();
                if matches!(ext.as_str(), "exe" | "lnk" | "ico" | "url" | "cur") {
                    IconKey::Path(path.clone())
                } else if ext.is_empty() {
                    IconKey::Ext(String::new())
                } else {
                    IconKey::Ext(format!(".{ext}"))
                }
            } else if res.badge == "PATH" {
                if Path::new(path).is_dir() {
                    IconKey::Folder
                } else {
                    IconKey::Path(path.clone())
                }
            } else {
                IconKey::Path(path.clone())
            }
        }
    }
}

pub fn fallback_glyph_for_result(res: &SearchResult) -> GlyphKind {
    match &res.action {
        Action::CopyText(_) => {
            if res.badge == "UNIT" {
                GlyphKind::Unit
            } else {
                GlyphKind::Calc
            }
        }
        Action::WebSearch(_) => GlyphKind::Web,
        Action::OpenUrl(_) => GlyphKind::Url,
        Action::Cmd | Action::PowerShell => GlyphKind::Terminal,
        Action::Lock | Action::Sleep | Action::Restart | Action::Shutdown => GlyphKind::Power,
        Action::Settings | Action::TaskMgr | Action::EmptyBin => GlyphKind::Command,
        Action::LaunchPath(_) => match res.badge {
            "GAME" => GlyphKind::Game,
            "FILE" | "DIR" | "PATH" => GlyphKind::FileFallback,
            _ => GlyphKind::AppFallback,
        },
    }
}

struct CacheInner {
    entries: HashMap<IconKey, (Option<isize>, u64)>,
    in_flight: HashSet<IconKey>,
    pending: Vec<(IconKey, i32)>,
    shutting_down: bool,
    tick: u64,
}

impl CacheInner {
    fn new() -> Self {
        Self {
            entries: HashMap::new(),
            in_flight: HashSet::new(),
            pending: Vec::new(),
            shutting_down: false,
            tick: 0,
        }
    }

    fn next_tick(&mut self) -> u64 {
        self.tick = self.tick.wrapping_add(1);
        self.tick
    }

    fn insert(&mut self, key: IconKey, icon: Option<isize>) {
        if let Some((Some(old_raw), _)) = self.entries.remove(&key) {
            unsafe {
                let _ = DestroyIcon(HICON(old_raw as *mut core::ffi::c_void));
            }
        }
        if self.entries.len() >= MAX_CACHED_ICONS {
            if let Some(oldest_key) = self
                .entries
                .iter()
                .min_by_key(|(_, (_, t))| *t)
                .map(|(k, _)| k.clone())
            {
                if let Some((Some(evicted_raw), _)) = self.entries.remove(&oldest_key) {
                    unsafe {
                        let _ = DestroyIcon(HICON(evicted_raw as *mut core::ffi::c_void));
                    }
                }
            }
        }
        let t = self.next_tick();
        self.entries.insert(key, (icon, t));
    }

    fn clear_all(&mut self) {
        for (_, (icon_opt, _)) in self.entries.drain() {
            if let Some(raw) = icon_opt {
                unsafe {
                    let _ = DestroyIcon(HICON(raw as *mut core::ffi::c_void));
                }
            }
        }
        self.in_flight.clear();
        self.pending.clear();
    }
}

impl Drop for CacheInner {
    fn drop(&mut self) {
        self.clear_all();
    }
}

pub struct IconCache {
    shared: Arc<(Mutex<CacheInner>, Condvar)>,
}

impl IconCache {
    pub fn new(hwnd: HWND, notify_msg: u32) -> Self {
        let shared = Arc::new((Mutex::new(CacheInner::new()), Condvar::new()));
        let hwnd_raw = hwnd.0 as usize;

        for _ in 0..2 {
            let shared_bg = Arc::clone(&shared);
            std::thread::spawn(move || unsafe {
                let co_init = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
                let (lock, cvar) = &*shared_bg;
                loop {
                    let next_job = {
                        let Ok(mut guard) = lock.lock() else {
                            break;
                        };
                        while guard.pending.is_empty() && !guard.shutting_down {
                            let Ok(g) = cvar.wait(guard) else {
                                return;
                            };
                            guard = g;
                        }
                        if guard.shutting_down {
                            break;
                        }
                        guard.pending.pop()
                    };

                    let Some((key, target_px)) = next_job else {
                        continue;
                    };

                    let extracted = extract_icon_for_key(&key, target_px);
                    let notify = {
                        let Ok(mut guard) = lock.lock() else {
                            if let Some(raw) = extracted {
                                let _ = DestroyIcon(HICON(raw as *mut core::ffi::c_void));
                            }
                            break;
                        };
                        guard.in_flight.remove(&key);
                        if guard.shutting_down {
                            if let Some(raw) = extracted {
                                let _ = DestroyIcon(HICON(raw as *mut core::ffi::c_void));
                            }
                            false
                        } else {
                            guard.insert(key, extracted);
                            true
                        }
                    };
                    if notify {
                        let target = HWND(hwnd_raw as *mut core::ffi::c_void);
                        let _ = PostMessageW(target, notify_msg, WPARAM(0), LPARAM(0));
                    }
                }
                if co_init {
                    CoUninitialize();
                }
            });
        }

        Self { shared }
    }

    pub fn prefetch_for_results(&self, results: &[SearchResult], target_px: i32) {
        let (lock, cvar) = &*self.shared;
        let Ok(mut guard) = lock.lock() else {
            return;
        };
        if guard.shutting_down {
            return;
        }
        let old_pending = std::mem::take(&mut guard.pending);
        for (old_k, _) in old_pending {
            guard.in_flight.remove(&old_k);
        }
        let mut jobs = Vec::with_capacity(results.len());
        let mut queued = HashSet::new();
        for item in results {
            let key = icon_key_for_result(item);
            if matches!(key, IconKey::Glyph(_)) {
                continue;
            }
            if guard.entries.contains_key(&key)
                || guard.in_flight.contains(&key)
                || !queued.insert(key.clone())
            {
                continue;
            }
            guard.in_flight.insert(key.clone());
            jobs.push((key, target_px));
        }
        if !jobs.is_empty() {
            jobs.reverse();
            guard.pending = jobs;
            cvar.notify_all();
        }
    }

    pub fn get_icon(&self, key: &IconKey) -> Option<HICON> {
        let Ok(mut guard) = self.shared.0.lock() else {
            return None;
        };
        let t = guard.next_tick();
        let entry = guard.entries.get_mut(key)?;
        entry.1 = t;
        entry.0.map(|raw| HICON(raw as *mut core::ffi::c_void))
    }

    pub fn clear_cache(&self) {
        let (lock, _) = &*self.shared;
        if let Ok(mut guard) = lock.lock() {
            guard.clear_all();
        }
    }

    pub fn shutdown(&mut self) {
        let (lock, cvar) = &*self.shared;
        if let Ok(mut guard) = lock.lock() {
            guard.shutting_down = true;
            guard.clear_all();
            cvar.notify_all();
        }
    }
}

fn to_u16_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

unsafe fn extract_shgetfileinfo(path: &str, attrs: u32, flags: u32) -> Option<isize> {
    let w = to_u16_null(path);
    let mut shfi = SHFILEINFOW::default();
    let res = SHGetFileInfoW(
        PCWSTR(w.as_ptr()),
        windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES(attrs),
        Some(&mut shfi),
        std::mem::size_of::<SHFILEINFOW>() as u32,
        windows::Win32::UI::Shell::SHGFI_FLAGS(flags),
    );
    if res != 0 && !shfi.hIcon.0.is_null() {
        Some(shfi.hIcon.0 as isize)
    } else {
        None
    }
}

unsafe fn hbitmap_to_hicon(hbmp: HBITMAP) -> Option<isize> {
    if hbmp.0.is_null() {
        return None;
    }
    let mut bm = BITMAP::default();
    let got = GetObjectW(
        hbmp,
        std::mem::size_of::<BITMAP>() as i32,
        Some((&mut bm as *mut BITMAP).cast()),
    );
    let icon_raw = if got > 0 && bm.bmWidth > 0 && bm.bmHeight > 0 {
        let mask = CreateBitmap(bm.bmWidth, bm.bmHeight, 1, 1, None);
        if !mask.0.is_null() {
            let ii = ICONINFO {
                fIcon: TRUE,
                xHotspot: 0,
                yHotspot: 0,
                hbmMask: mask,
                hbmColor: hbmp,
            };
            let hicon = CreateIconIndirect(&ii).ok().map(|h| h.0 as isize);
            let _ = DeleteObject(mask);
            hicon
        } else {
            None
        }
    } else {
        None
    };
    let _ = DeleteObject(hbmp);
    icon_raw
}

unsafe fn extract_uwp_icon(uwp_path: &str, target_px: i32) -> Option<isize> {
    let w = to_u16_null(uwp_path);
    let factory: IShellItemImageFactory =
        SHCreateItemFromParsingName(PCWSTR(w.as_ptr()), None).ok()?;
    let sz = SIZE {
        cx: target_px,
        cy: target_px,
    };
    let hbmp = factory
        .GetImage(sz, SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK)
        .or_else(|_| factory.GetImage(sz, SIIGBF_BIGGERSIZEOK))
        .ok()?;
    hbitmap_to_hicon(hbmp)
}

unsafe fn extract_icon_for_key(key: &IconKey, target_px: i32) -> Option<isize> {
    match key {
        IconKey::Path(p) => {
            extract_shgetfileinfo(p, FILE_ATTRIBUTE_NORMAL.0, SHGFI_ICON.0 | SHGFI_LARGEICON.0)
        }
        IconKey::Ext(ext) => {
            let dummy = if ext.is_empty() {
                "file".to_string()
            } else {
                format!("file{ext}")
            };
            extract_shgetfileinfo(
                &dummy,
                FILE_ATTRIBUTE_NORMAL.0,
                SHGFI_ICON.0 | SHGFI_LARGEICON.0 | SHGFI_USEFILEATTRIBUTES.0,
            )
        }
        IconKey::Folder => extract_shgetfileinfo(
            "folder",
            FILE_ATTRIBUTE_DIRECTORY.0,
            SHGFI_ICON.0 | SHGFI_LARGEICON.0 | SHGFI_USEFILEATTRIBUTES.0,
        ),
        IconKey::Uwp(uwp) => extract_uwp_icon(uwp, target_px),
        IconKey::Glyph(_) => None,
    }
}

pub unsafe fn draw_result_icon(
    hdc: HDC,
    icons: &IconCache,
    item: &SearchResult,
    x: i32,
    y: i32,
    size: i32,
    is_sel: bool,
) {
    let key = icon_key_for_result(item);
    match key {
        IconKey::Glyph(g) => draw_glyph(hdc, x, y, size, g, is_sel),
        _ => {
            if let Some(hicon) = icons.get_icon(&key) {
                let _ = DrawIconEx(hdc, x, y, hicon, size, size, 0, None, DI_NORMAL);
            } else {
                draw_glyph(hdc, x, y, size, fallback_glyph_for_result(item), is_sel);
            }
        }
    }
}

unsafe fn draw_glyph(
    hdc: HDC,
    x: i32,
    y: i32,
    size: i32,
    kind: GlyphKind,
    is_sel: bool,
) {
    let tile_bg = if is_sel {
        rgb(0x1D, 0x4E, 0xD8)
    } else {
        rgb(0x2A, 0x2D, 0x37)
    };
    let tile_border = if is_sel {
        rgb(0x3B, 0x82, 0xF6)
    } else {
        rgb(0x3A, 0x3E, 0x4B)
    };
    let stroke_col = if is_sel {
        rgb(0xF4, 0xF4, 0xF6)
    } else {
        match kind {
            GlyphKind::Calc => rgb(0x60, 0xA5, 0xFA),
            GlyphKind::Unit => rgb(0x2D, 0xD4, 0xBF),
            GlyphKind::Web => rgb(0x60, 0xA5, 0xFA),
            GlyphKind::Url => rgb(0x81, 0x8C, 0xF8),
            GlyphKind::Terminal => rgb(0x4A, 0xDE, 0x80),
            GlyphKind::Power => rgb(0xFB, 0x92, 0x3C),
            GlyphKind::Command => rgb(0xC0, 0x84, 0xFC),
            GlyphKind::Game => rgb(0x38, 0xBD, 0xF8),
            GlyphKind::AppFallback | GlyphKind::FileFallback => rgb(0x9C, 0xA3, 0xAF),
        }
    };

    let br = CreateSolidBrush(tile_bg);
    let pen = CreatePen(PS_SOLID, 1, tile_border);
    let old_b = SelectObject(hdc, br);
    let old_p = SelectObject(hdc, pen);
    let r = (size * 6 / 26).max(3) * 2;
    let _ = RoundRect(hdc, x, y, x + size, y + size, r, r);
    SelectObject(hdc, old_b);
    SelectObject(hdc, old_p);
    let _ = DeleteObject(br);
    let _ = DeleteObject(pen);

    let px = |num: i32| -> i32 { x + (size * num) / 26 };
    let py = |num: i32| -> i32 { y + (size * num) / 26 };
    let stroke_w = (size / 14).max(1);
    let gpen = CreatePen(PS_SOLID, stroke_w, stroke_col);
    let old_gp = SelectObject(hdc, gpen);
    let null_br = GetStockObject(NULL_BRUSH);
    let old_gb = SelectObject(hdc, null_br);

    match kind {
        GlyphKind::Calc => {
            let _ = MoveToEx(hdc, px(7), py(10), None);
            let _ = LineTo(hdc, px(19), py(10));
            let _ = MoveToEx(hdc, px(7), py(16), None);
            let _ = LineTo(hdc, px(19), py(16));
        }
        GlyphKind::Unit => {
            let _ = MoveToEx(hdc, px(7), py(10), None);
            let _ = LineTo(hdc, px(19), py(10));
            let _ = MoveToEx(hdc, px(16), py(7), None);
            let _ = LineTo(hdc, px(19), py(10));
            let _ = LineTo(hdc, px(16), py(13));

            let _ = MoveToEx(hdc, px(19), py(17), None);
            let _ = LineTo(hdc, px(7), py(17));
            let _ = MoveToEx(hdc, px(10), py(14), None);
            let _ = LineTo(hdc, px(7), py(17));
            let _ = LineTo(hdc, px(10), py(20));
        }
        GlyphKind::Web => {
            let _ = Ellipse(hdc, px(6), py(6), px(16), py(16));
            let _ = MoveToEx(hdc, px(15), py(15), None);
            let _ = LineTo(hdc, px(20), py(20));
        }
        GlyphKind::Url => {
            let _ = Ellipse(hdc, px(6), py(6), px(20), py(20));
            let _ = Ellipse(hdc, px(10), py(6), px(16), py(20));
            let _ = MoveToEx(hdc, px(6), py(13), None);
            let _ = LineTo(hdc, px(20), py(13));
        }
        GlyphKind::Terminal => {
            let _ = MoveToEx(hdc, px(7), py(9), None);
            let _ = LineTo(hdc, px(12), py(13));
            let _ = LineTo(hdc, px(7), py(17));
            let _ = MoveToEx(hdc, px(13), py(17), None);
            let _ = LineTo(hdc, px(19), py(17));
        }
        GlyphKind::Power => {
            let _ = Ellipse(hdc, px(7), py(8), px(19), py(20));
            let _ = MoveToEx(hdc, px(13), py(5), None);
            let _ = LineTo(hdc, px(13), py(13));
        }
        GlyphKind::Command => {
            let _ = MoveToEx(hdc, px(9), py(8), None);
            let _ = LineTo(hdc, px(16), py(13));
            let _ = LineTo(hdc, px(9), py(18));
        }
        GlyphKind::Game => {
            let fill_br = CreateSolidBrush(stroke_col);
            let prev = SelectObject(hdc, fill_br);
            let pts = [
                POINT { x: px(9), y: py(7) },
                POINT { x: px(19), y: py(13) },
                POINT { x: px(9), y: py(19) },
            ];
            let _ = Polygon(hdc, &pts);
            SelectObject(hdc, prev);
            let _ = DeleteObject(fill_br);
        }
        GlyphKind::AppFallback => {
            let sbr = CreateSolidBrush(stroke_col);
            let prev = SelectObject(hdc, sbr);
            let _ = RoundRect(hdc, px(7), py(7), px(12), py(12), 2, 2);
            let _ = RoundRect(hdc, px(14), py(7), px(19), py(12), 2, 2);
            let _ = RoundRect(hdc, px(7), py(14), px(12), py(19), 2, 2);
            let _ = RoundRect(hdc, px(14), py(14), px(19), py(19), 2, 2);
            SelectObject(hdc, prev);
            let _ = DeleteObject(sbr);
        }
        GlyphKind::FileFallback => {
            let _ = MoveToEx(hdc, px(8), py(6), None);
            let _ = LineTo(hdc, px(15), py(6));
            let _ = LineTo(hdc, px(18), py(9));
            let _ = LineTo(hdc, px(18), py(20));
            let _ = LineTo(hdc, px(8), py(20));
            let _ = LineTo(hdc, px(8), py(6));
        }
    }

    SelectObject(hdc, old_gb);
    SelectObject(hdc, old_gp);
    let _ = DeleteObject(gpen);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_res(badge: &'static str, action: Action) -> SearchResult {
        SearchResult {
            title: "t".into(),
            subtitle: "s".into(),
            badge,
            action,
        }
    }

    #[test]
    fn maps_result_types_to_expected_icon_keys() {
        assert_eq!(
            icon_key_for_result(&mk_res("CALC", Action::CopyText("4".into()))),
            IconKey::Glyph(GlyphKind::Calc)
        );
        assert_eq!(
            icon_key_for_result(&mk_res("UNIT", Action::CopyText("10 km".into()))),
            IconKey::Glyph(GlyphKind::Unit)
        );
        assert_eq!(
            icon_key_for_result(&mk_res("WEB", Action::WebSearch("rust".into()))),
            IconKey::Glyph(GlyphKind::Web)
        );
        assert_eq!(
            icon_key_for_result(&mk_res("URL", Action::OpenUrl("https://example.com".into()))),
            IconKey::Glyph(GlyphKind::Url)
        );
        assert_eq!(
            icon_key_for_result(&mk_res("COMMAND", Action::Cmd)),
            IconKey::Glyph(GlyphKind::Terminal)
        );
        assert_eq!(
            icon_key_for_result(&mk_res("COMMAND", Action::Lock)),
            IconKey::Glyph(GlyphKind::Power)
        );
        assert_eq!(
            icon_key_for_result(&mk_res("COMMAND", Action::Settings)),
            IconKey::Glyph(GlyphKind::Command)
        );
        assert_eq!(
            icon_key_for_result(&mk_res("GAME", Action::LaunchPath("steam://rungameid/730".into()))),
            IconKey::Glyph(GlyphKind::Game)
        );
        assert_eq!(
            icon_key_for_result(&mk_res(
                "UWP",
                Action::LaunchPath(r"shell:AppsFolder\Microsoft.WindowsCalculator_8wekyb3d8bbwe!App".into())
            )),
            IconKey::Uwp(r"shell:AppsFolder\Microsoft.WindowsCalculator_8wekyb3d8bbwe!App".into())
        );
        assert_eq!(
            icon_key_for_result(&mk_res("DIR", Action::LaunchPath(r"D:\Projects".into()))),
            IconKey::Folder
        );
        assert_eq!(
            icon_key_for_result(&mk_res("FILE", Action::LaunchPath(r"D:\Docs\Report.PDF".into()))),
            IconKey::Ext(".pdf".into())
        );
        assert_eq!(
            icon_key_for_result(&mk_res("FILE", Action::LaunchPath(r"D:\Docs\README".into()))),
            IconKey::Ext(String::new())
        );
        assert_eq!(
            icon_key_for_result(&mk_res("FILE", Action::LaunchPath(r"D:\Tools\app.exe".into()))),
            IconKey::Path(r"D:\Tools\app.exe".into())
        );
        assert_eq!(
            icon_key_for_result(&mk_res("APP", Action::LaunchPath(r"C:\ProgramData\Notepad.lnk".into()))),
            IconKey::Path(r"C:\ProgramData\Notepad.lnk".into())
        );
    }

    #[test]
    fn cache_evicts_oldest_entries_at_capacity() {
        let mut cache = CacheInner::new();
        for i in 0..(MAX_CACHED_ICONS + 12) {
            cache.insert(IconKey::Ext(format!(".e{i}")), None);
        }
        assert_eq!(cache.entries.len(), MAX_CACHED_ICONS);
        assert!(!cache.entries.contains_key(&IconKey::Ext(".e0".into())));
        assert!(!cache.entries.contains_key(&IconKey::Ext(".e11".into())));
        assert!(cache.entries.contains_key(&IconKey::Ext(".e12".into())));
        assert!(cache.entries.contains_key(&IconKey::Ext(format!(".e{}", MAX_CACHED_ICONS + 11))));
    }
}
