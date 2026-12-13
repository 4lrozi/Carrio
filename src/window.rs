use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};

use windows::core::w;
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreateFontW, CreatePen,
    CreateRoundRectRgn, CreateSolidBrush, DeleteDC, DeleteObject, DrawTextW, Ellipse, EndPaint,
    FillRect, GetMonitorInfoW, GetStockObject, GetTextExtentPoint32W, InvalidateRect, LineTo,
    MonitorFromPoint, MoveToEx, RoundRect, SelectObject, SetBkMode, SetTextColor, SetWindowRgn,
    CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DEFAULT_PITCH, DT_CENTER,
    DT_END_ELLIPSIS, DT_LEFT, DT_RIGHT, DT_SINGLELINE, DT_VCENTER, FF_SWISS, FW_BOLD, FW_NORMAL,
    FW_SEMIBOLD, HBITMAP, HDC, HFONT, HGDIOBJ, MONITORINFO, MONITOR_DEFAULTTONEAREST, NULL_BRUSH,
    OUT_DEFAULT_PRECIS, PAINTSTRUCT, PS_SOLID, SRCCOPY, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, RegisterHotKey, TrackMouseEvent, UnregisterHotKey, MOD_ALT, MOD_NOREPEAT,
    TME_LEAVE, TRACKMOUSEEVENT, VK_BACK, VK_CONTROL, VK_DOWN, VK_ESCAPE, VK_RETURN, VK_SPACE,
    VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetClientRect, GetCursorPos,
    GetMessageW, GetWindowLongPtrW, KillTimer, LoadCursorW, PostMessageW, PostQuitMessage,
    RegisterClassExW, RegisterWindowMessageW, SetForegroundWindow, SetTimer, SetWindowLongPtrW,
    SetWindowPos, ShowWindow, TranslateMessage, CS_DROPSHADOW, CS_HREDRAW, CS_VREDRAW,
    GWLP_USERDATA, HWND_TOPMOST, IDC_ARROW, MSG, SWP_NOACTIVATE, SWP_SHOWWINDOW, SW_HIDE, SW_SHOW,
    WA_INACTIVE, WM_ACTIVATE, WM_APP, WM_CHAR, WM_COMMAND, WM_CREATE, WM_DESTROY, WM_DPICHANGED,
    WM_ERASEBKGND, WM_HOTKEY, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
    WM_NCDESTROY, WM_PAINT, WM_RBUTTONUP, WM_TIMER, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
    WNDCLASSEXW,
};

use crate::calc;
use crate::clipboard;
use crate::commands::{self, SearchResult};
use crate::icons::{self, IconCache};
use crate::index::{self, AppEntry, FileMatch};
use crate::tray;
use crate::updater;

const HOTKEY_ID: i32 = 1;
const CARET_TIMER_ID: usize = 1;
const UPDATE_STARTUP_TIMER_ID: usize = 2;
const UPDATE_PERIODIC_TIMER_ID: usize = 3;
const WM_INDEX_READY: u32 = WM_APP + 2;
const WM_ICON_READY: u32 = WM_APP + 3;
const WM_FILES_READY: u32 = WM_APP + 4;
const WM_MOUSELEAVE: u32 = 0x02A3;
const MAX_QUERY_CHARS: usize = 512;

static REINDEXING: AtomicBool = AtomicBool::new(false);

const BASE_WIDTH: i32 = 640;
const BASE_SEARCH_H: i32 = 58;
const BASE_ROW_H: i32 = 48;
const BASE_PADDING_BOTTOM: i32 = 8;
const BASE_CORNER_RADIUS: i32 = 14;

const fn rgb(r: u8, g: u8, b: u8) -> COLORREF {
    COLORREF(((b as u32) << 16) | ((g as u32) << 8) | (r as u32))
}

const COL_BG: COLORREF = rgb(0x1E, 0x1E, 0x22);
const COL_BORDER: COLORREF = rgb(0x3C, 0x3C, 0x44);
const COL_DIVIDER: COLORREF = rgb(0x2E, 0x2E, 0x36);
const COL_SELECTED: COLORREF = rgb(0x25, 0x63, 0xEB);
const COL_HOVER: COLORREF = rgb(0x2A, 0x2A, 0x32);
const COL_TEXT_PRIMARY: COLORREF = rgb(0xF4, 0xF4, 0xF6);
const COL_TEXT_SUBTITLE: COLORREF = rgb(0x9C, 0x9C, 0xA8);
const COL_TEXT_SELECTED_SUB: COLORREF = rgb(0xDB, 0xEA, 0xFE);
const COL_PLACEHOLDER: COLORREF = rgb(0x7A, 0x7A, 0x86);
const COL_BADGE_BG: COLORREF = rgb(0x2E, 0x31, 0x3B);
const COL_BADGE_SEL_BG: COLORREF = rgb(0x1D, 0x4E, 0xD8);
const COL_ICON: COLORREF = rgb(0x8E, 0x8E, 0x9A);

struct CachedFonts {
    input: HFONT,
    title: HFONT,
    subtitle: HFONT,
    badge: HFONT,
}

impl CachedFonts {
    fn create(dpi: u32) -> Self {
        let scale = dpi as f32 / 96.0;
        unsafe {
            Self {
                input: create_segoe_font((-20.0 * scale).round() as i32, FW_NORMAL.0 as i32),
                title: create_segoe_font((-15.0 * scale).round() as i32, FW_SEMIBOLD.0 as i32),
                subtitle: create_segoe_font((-12.0 * scale).round() as i32, FW_NORMAL.0 as i32),
                badge: create_segoe_font((-11.0 * scale).round() as i32, FW_BOLD.0 as i32),
            }
        }
    }

    fn destroy(&mut self) {
        unsafe {
            if !self.input.0.is_null() {
                let _ = DeleteObject(self.input);
                self.input = HFONT::default();
            }
            if !self.title.0.is_null() {
                let _ = DeleteObject(self.title);
                self.title = HFONT::default();
            }
            if !self.subtitle.0.is_null() {
                let _ = DeleteObject(self.subtitle);
                self.subtitle = HFONT::default();
            }
            if !self.badge.0.is_null() {
                let _ = DeleteObject(self.badge);
                self.badge = HFONT::default();
            }
        }
    }
}

unsafe fn create_segoe_font(height: i32, weight: i32) -> HFONT {
    CreateFontW(
        height,
        0,
        0,
        0,
        weight,
        0,
        0,
        0,
        DEFAULT_CHARSET.0 as u32,
        OUT_DEFAULT_PRECIS.0 as u32,
        CLIP_DEFAULT_PRECIS.0 as u32,
        CLEARTYPE_QUALITY.0 as u32,
        (DEFAULT_PITCH.0 | FF_SWISS.0) as u32,
        w!("Segoe UI"),
    )
}

struct BackBuffer {
    dc: HDC,
    bmp: HBITMAP,
    old_bmp: HGDIOBJ,
    w: i32,
    h: i32,
}

impl BackBuffer {
    fn empty() -> Self {
        Self {
            dc: HDC::default(),
            bmp: HBITMAP::default(),
            old_bmp: HGDIOBJ::default(),
            w: 0,
            h: 0,
        }
    }

    unsafe fn ensure(&mut self, screen_dc: HDC, w: i32, h: i32) -> HDC {
        if !self.dc.0.is_null() && self.w == w && self.h == h {
            return self.dc;
        }
        self.destroy();
        let dc = CreateCompatibleDC(screen_dc);
        let bmp = CreateCompatibleBitmap(screen_dc, w, h);
        let old_bmp = SelectObject(dc, bmp);
        self.dc = dc;
        self.bmp = bmp;
        self.old_bmp = old_bmp;
        self.w = w;
        self.h = h;
        self.dc
    }

    unsafe fn destroy(&mut self) {
        if !self.dc.0.is_null() {
            if !self.old_bmp.0.is_null() {
                SelectObject(self.dc, self.old_bmp);
                self.old_bmp = HGDIOBJ::default();
            }
            if !self.bmp.0.is_null() {
                let _ = DeleteObject(self.bmp);
                self.bmp = HBITMAP::default();
            }
            let _ = DeleteDC(self.dc);
            self.dc = HDC::default();
        }
        self.w = 0;
        self.h = 0;
    }
}

impl Drop for BackBuffer {
    fn drop(&mut self) {
        unsafe {
            self.destroy();
        }
    }
}

struct FileSearchShared {
    pending: Option<(u64, String)>,
    latest: Option<(u64, Vec<FileMatch>)>,
    shutting_down: bool,
}

struct FileSearchWorker {
    shared: Arc<(Mutex<FileSearchShared>, Condvar)>,
}

impl FileSearchWorker {
    fn new(hwnd: HWND) -> Self {
        let shared = Arc::new((
            Mutex::new(FileSearchShared {
                pending: None,
                latest: None,
                shutting_down: false,
            }),
            Condvar::new(),
        ));
        let bg = Arc::clone(&shared);
        let hwnd_raw = hwnd.0 as usize;

        std::thread::spawn(move || {
            let (lock, cvar) = &*bg;
            loop {
                let job = {
                    let Ok(mut g) = lock.lock() else {
                        break;
                    };
                    while g.pending.is_none() && !g.shutting_down {
                        let Ok(next_g) = cvar.wait(g) else {
                            return;
                        };
                        g = next_g;
                    }
                    if g.shutting_down {
                        break;
                    }
                    g.pending.take()
                };
                let Some((gen, query)) = job else {
                    continue;
                };
                let matches = index::search_files_index(&query, 12);
                let should_notify = {
                    let Ok(mut g) = lock.lock() else {
                        break;
                    };
                    if g.shutting_down {
                        false
                    } else {
                        g.latest = Some((gen, matches));
                        true
                    }
                };
                if should_notify {
                    let target = HWND(hwnd_raw as *mut core::ffi::c_void);
                    unsafe {
                        let _ = PostMessageW(target, WM_FILES_READY, WPARAM(0), LPARAM(0));
                    }
                }
            }
        });

        Self { shared }
    }

    fn submit(&self, gen: u64, query: String) {
        let (lock, cvar) = &*self.shared;
        if let Ok(mut g) = lock.lock() {
            if !g.shutting_down {
                g.pending = Some((gen, query));
                cvar.notify_one();
            }
        }
    }

    fn take_latest(&self) -> Option<(u64, Vec<FileMatch>)> {
        let Ok(mut g) = self.shared.0.lock() else {
            return None;
        };
        g.latest.take()
    }

    fn shutdown(&self) {
        let (lock, cvar) = &*self.shared;
        if let Ok(mut g) = lock.lock() {
            g.shutting_down = true;
            g.pending = None;
            g.latest = None;
            cvar.notify_all();
        }
    }
}

fn file_query_for(trimmed: &str) -> Option<&str> {
    if trimmed.len() > 2 && trimmed[..2].eq_ignore_ascii_case("f ") {
        let q = trimmed[2..].trim();
        if q.len() >= 2 {
            Some(q)
        } else {
            None
        }
    } else if !trimmed.starts_with('>')
        && !trimmed.to_ascii_lowercase().starts_with("g ")
        && trimmed.len() >= 2
        && calc::evaluate(trimmed).is_none()
    {
        Some(trimmed)
    } else {
        None
    }
}

struct AppState {
    query: String,
    select_all: bool,
    results: Vec<SearchResult>,
    selected: usize,
    hovered: Option<usize>,
    visible: bool,
    caret_on: bool,
    tracking_mouse: bool,
    dpi: u32,
    fonts: CachedFonts,
    backbuffer: BackBuffer,
    apps: Arc<Mutex<Arc<Vec<AppEntry>>>>,
    icons: IconCache,
    file_search: FileSearchWorker,
    search_gen: u64,
    taskbar_created_msg: u32,
}

impl AppState {
    fn scale(&self, px: i32) -> i32 {
        ((px as f32) * (self.dpi as f32 / 96.0)).round() as i32
    }

    fn desired_size(&self) -> (i32, i32) {
        let w = self.scale(BASE_WIDTH);
        let h = if self.results.is_empty() {
            self.scale(BASE_SEARCH_H)
        } else {
            self.scale(BASE_SEARCH_H)
                + (self.results.len() as i32) * self.scale(BASE_ROW_H)
                + self.scale(BASE_PADDING_BOTTOM)
        };
        (w, h)
    }

    fn refresh_results(&mut self) {
        self.search_gen = self.search_gen.wrapping_add(1);
        let apps = self
            .apps
            .lock()
            .map(|g| Arc::clone(&g))
            .unwrap_or_else(|_| Arc::new(Vec::new()));
        self.results = commands::build_results_with_files(&self.query, &apps, &[]);
        self.selected = 0;
        self.hovered = None;
        self.icons
            .prefetch_for_results(&self.results, self.scale(32).max(32));
        if let Some(fq) = file_query_for(self.query.trim()) {
            self.file_search.submit(self.search_gen, fq.to_string());
        }
    }

    fn row_at_y(&self, y: i32) -> Option<usize> {
        if self.results.is_empty() {
            return None;
        }
        let search_h = self.scale(BASE_SEARCH_H);
        let row_h = self.scale(BASE_ROW_H);
        if y < search_h {
            return None;
        }
        let idx = ((y - search_h) / row_h) as usize;
        if idx < self.results.len() {
            Some(idx)
        } else {
            None
        }
    }
}

pub fn run() {
    unsafe {
        let hinstance: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
        let class_name = w!("CarrioWindowClass");

        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW | CS_DROPSHADOW,
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinstance,
            hIcon: tray::load_app_icon(false),
            hIconSm: tray::load_app_icon(true),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: class_name,
            ..Default::default()
        };

        if RegisterClassExW(&wc) == 0 {
            return;
        }

        let Ok(hwnd) = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            class_name,
            w!("Carrio"),
            WS_POPUP,
            0,
            0,
            BASE_WIDTH,
            BASE_SEARCH_H,
            None,
            None,
            hinstance,
            None,
        ) else {
            return;
        };

        let _ = ShowWindow(hwnd, SW_HIDE);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

fn spawn_reindex(hwnd: HWND, apps: Arc<Mutex<Arc<Vec<AppEntry>>>>) {
    if REINDEXING
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return;
    }
    let hwnd_raw = hwnd.0 as usize;
    std::thread::spawn(move || {
        let scanned = index::scan_all_apps();
        index::save_apps_cache(&scanned);
        if let Ok(mut guard) = apps.lock() {
            *guard = Arc::new(scanned);
        }
        let target = HWND(hwnd_raw as *mut core::ffi::c_void);
        unsafe {
            let _ = PostMessageW(target, WM_INDEX_READY, WPARAM(0), LPARAM(0));
        }

        let _ = index::build_files_index();
        REINDEXING.store(false, Ordering::SeqCst);
        index::trim_working_set();
        unsafe {
            let _ = PostMessageW(target, WM_INDEX_READY, WPARAM(0), LPARAM(0));
        }
    });
}

fn update_window_geometry(hwnd: HWND, state: &mut AppState, reposition: bool) {
    unsafe {
        let (w, h) = state.desired_size();
        if reposition {
            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let hmon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
            let mut mi = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            let (x, y) = if GetMonitorInfoW(hmon, &mut mi).as_bool() {
                let work = mi.rcWork;
                let work_w = work.right - work.left;
                let work_h = work.bottom - work.top;
                (
                    work.left + (work_w - w) / 2,
                    work.top + (work_h * 23 / 100),
                )
            } else {
                (300, 220)
            };
            let _ = SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                x,
                y,
                w,
                h,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
        } else {
            let _ = SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                0,
                0,
                w,
                h,
                windows::Win32::UI::WindowsAndMessaging::SWP_NOMOVE
                    | windows::Win32::UI::WindowsAndMessaging::SWP_NOZORDER
                    | SWP_NOACTIVATE,
            );
        }

        let r = state.scale(BASE_CORNER_RADIUS) * 2;
        let rgn = CreateRoundRectRgn(0, 0, w + 1, h + 1, r, r);
        if !rgn.is_invalid() && SetWindowRgn(hwnd, rgn, true) == 0 {
            let _ = DeleteObject(rgn);
        }
    }
}

fn show_launcher(hwnd: HWND, state: &mut AppState) {
    state.query.clear();
    state.select_all = false;
    state.results.clear();
    state.selected = 0;
    state.hovered = None;
    state.caret_on = true;
    state.visible = true;

    unsafe {
        let new_dpi = GetDpiForWindow(hwnd);
        if new_dpi > 0 && new_dpi != state.dpi {
            state.dpi = new_dpi;
            state.fonts.destroy();
            state.fonts = CachedFonts::create(new_dpi);
            state.backbuffer.destroy();
            state.icons.clear_cache();
        }
        update_window_geometry(hwnd, state, true);
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        let _ = SetTimer(hwnd, CARET_TIMER_ID, 530, None);
        let _ = InvalidateRect(hwnd, None, false);
    }
}

fn hide_launcher(hwnd: HWND, state: &mut AppState) {
    if !state.visible {
        return;
    }
    state.visible = false;
    state.hovered = None;
    state.select_all = false;
    state.query.clear();
    state.results.clear();
    state.search_gen = state.search_gen.wrapping_add(1);
    unsafe {
        let _ = KillTimer(hwnd, CARET_TIMER_ID);
        let _ = ShowWindow(hwnd, SW_HIDE);
        state.backbuffer.destroy();
    }
    index::trim_working_set();
}

fn toggle_launcher(hwnd: HWND, state: &mut AppState) {
    if state.visible {
        hide_launcher(hwnd, state);
    } else {
        show_launcher(hwnd, state);
    }
}

fn execute_selected(hwnd: HWND, state: &mut AppState, index: usize) {
    let Some(item) = state.results.get(index).cloned() else {
        return;
    };
    hide_launcher(hwnd, state);
    commands::execute_action(&item.action);
}

fn delete_last_word(s: &mut String) {
    while s.ends_with(' ') {
        s.pop();
    }
    while let Some(ch) = s.chars().last() {
        if ch == ' ' {
            break;
        }
        s.pop();
    }
}

fn paint_window(hwnd: HWND, state: &mut AppState) {
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let hdc = BeginPaint(hwnd, &mut ps);
        if hdc.0.is_null() {
            return;
        }

        let mut rc = RECT::default();
        let _ = GetClientRect(hwnd, &mut rc);
        let w = rc.right - rc.left;
        let h = rc.bottom - rc.top;
        if w <= 0 || h <= 0 {
            let _ = EndPaint(hwnd, &ps);
            return;
        }

        let mem_dc = state.backbuffer.ensure(hdc, w, h);

        // Background
        let bg_brush = CreateSolidBrush(COL_BG);
        FillRect(mem_dc, &rc, bg_brush);
        let _ = DeleteObject(bg_brush);

        // Outer 1px rounded border
        let border_pen = CreatePen(PS_SOLID, 1, COL_BORDER);
        let old_pen = SelectObject(mem_dc, border_pen);
        let null_brush = GetStockObject(NULL_BRUSH);
        let old_brush = SelectObject(mem_dc, null_brush);
        let r = state.scale(BASE_CORNER_RADIUS) * 2;
        let _ = RoundRect(mem_dc, 0, 0, w - 1, h - 1, r, r);
        SelectObject(mem_dc, old_brush);
        SelectObject(mem_dc, old_pen);
        let _ = DeleteObject(border_pen);

        let search_h = state.scale(BASE_SEARCH_H);
        let pad_x = state.scale(18);
        let icon_d = state.scale(16);
        let icon_x = pad_x;
        let icon_y = (search_h - icon_d) / 2 - state.scale(1);

        // Magnifying glass icon
        let icon_pen = CreatePen(PS_SOLID, state.scale(2).max(1), COL_ICON);
        let old_pen = SelectObject(mem_dc, icon_pen);
        let old_brush = SelectObject(mem_dc, null_brush);
        let _ = Ellipse(mem_dc, icon_x, icon_y, icon_x + icon_d, icon_y + icon_d);
        let handle_start_x = icon_x + icon_d - state.scale(3);
        let handle_start_y = icon_y + icon_d - state.scale(3);
        let _ = MoveToEx(mem_dc, handle_start_x, handle_start_y, None);
        let _ = LineTo(
            mem_dc,
            handle_start_x + state.scale(5),
            handle_start_y + state.scale(5),
        );
        SelectObject(mem_dc, old_brush);
        SelectObject(mem_dc, old_pen);
        let _ = DeleteObject(icon_pen);

        SetBkMode(mem_dc, TRANSPARENT);

        // Input text or placeholder
        let text_left = icon_x + icon_d + state.scale(16);
        let hint_w = state.scale(54);
        let text_right = w - pad_x - hint_w;
        let old_font = SelectObject(mem_dc, state.fonts.input);

        if state.query.is_empty() {
            SetTextColor(mem_dc, COL_PLACEHOLDER);
            let mut placeholder: Vec<u16> = "Search apps, math, units, or commands..."
                .encode_utf16()
                .collect();
            let mut tr = RECT {
                left: text_left,
                top: 0,
                right: text_right,
                bottom: search_h,
            };
            DrawTextW(
                mem_dc,
                &mut placeholder,
                &mut tr,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
            );
        } else {
            let mut q_u16: Vec<u16> = state.query.encode_utf16().collect();
            if state.select_all {
                let mut sz = SIZE::default();
                let _ = GetTextExtentPoint32W(mem_dc, &q_u16, &mut sz);
                let sel_pad_y = state.scale(13);
                let sel_rc = RECT {
                    left: text_left - state.scale(2),
                    top: sel_pad_y,
                    right: (text_left + sz.cx + state.scale(4)).min(text_right),
                    bottom: search_h - sel_pad_y,
                };
                let sel_brush = CreateSolidBrush(COL_BADGE_SEL_BG);
                FillRect(mem_dc, &sel_rc, sel_brush);
                let _ = DeleteObject(sel_brush);
            }
            SetTextColor(mem_dc, COL_TEXT_PRIMARY);
            let mut tr = RECT {
                left: text_left,
                top: 0,
                right: text_right,
                bottom: search_h,
            };
            DrawTextW(
                mem_dc,
                &mut q_u16,
                &mut tr,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
            );
        }

        // Caret
        if state.caret_on {
            let mut sz = SIZE::default();
            if !state.query.is_empty() {
                let q_u16: Vec<u16> = state.query.encode_utf16().collect();
                let _ = GetTextExtentPoint32W(mem_dc, &q_u16, &mut sz);
            }
            let caret_x = (text_left + sz.cx + 1).min(text_right);
            let caret_pad = state.scale(15);
            let caret_rect = RECT {
                left: caret_x,
                top: caret_pad,
                right: caret_x + state.scale(2).max(1),
                bottom: search_h - caret_pad,
            };
            let caret_brush = CreateSolidBrush(COL_TEXT_PRIMARY);
            FillRect(mem_dc, &caret_rect, caret_brush);
            let _ = DeleteObject(caret_brush);
        }

        // Right-side Esc hint
        SelectObject(mem_dc, state.fonts.badge);
        SetTextColor(mem_dc, COL_PLACEHOLDER);
        let mut hint: Vec<u16> = "ESC".encode_utf16().collect();
        let mut hint_rc = RECT {
            left: w - pad_x - hint_w,
            top: 0,
            right: w - pad_x,
            bottom: search_h,
        };
        DrawTextW(
            mem_dc,
            &mut hint,
            &mut hint_rc,
            DT_RIGHT | DT_VCENTER | DT_SINGLELINE,
        );

        // Divider + Result rows
        if !state.results.is_empty() {
            let div_rc = RECT {
                left: state.scale(12),
                top: search_h,
                right: w - state.scale(12),
                bottom: search_h + 1,
            };
            let div_brush = CreateSolidBrush(COL_DIVIDER);
            FillRect(mem_dc, &div_rc, div_brush);
            let _ = DeleteObject(div_brush);

            let row_h = state.scale(BASE_ROW_H);
            let row_pad_x = state.scale(10);
            let pill_r = state.scale(8) * 2;
            let badge_w = state.scale(72);
            let badge_h = state.scale(22);

            for (i, item) in state.results.iter().enumerate() {
                let top = search_h + (i as i32) * row_h + state.scale(3);
                let bottom = top + row_h - state.scale(4);
                let is_sel = i == state.selected;
                let is_hov = state.hovered == Some(i) && !is_sel;

                if is_sel || is_hov {
                    let pill_col = if is_sel { COL_SELECTED } else { COL_HOVER };
                    let pill_brush = CreateSolidBrush(pill_col);
                    let pill_pen = CreatePen(PS_SOLID, 1, pill_col);
                    let p_old = SelectObject(mem_dc, pill_pen);
                    let b_old = SelectObject(mem_dc, pill_brush);
                    let _ = RoundRect(
                        mem_dc,
                        row_pad_x,
                        top,
                        w - row_pad_x,
                        bottom,
                        pill_r,
                        pill_r,
                    );
                    SelectObject(mem_dc, b_old);
                    SelectObject(mem_dc, p_old);
                    let _ = DeleteObject(pill_brush);
                    let _ = DeleteObject(pill_pen);
                }

                let icon_sz = state.scale(26);
                let icon_x = row_pad_x + state.scale(12);
                let icon_y = top + ((bottom - top) - icon_sz) / 2;
                icons::draw_result_icon(mem_dc, &state.icons, item, icon_x, icon_y, icon_sz, is_sel);

                // Title
                SelectObject(mem_dc, state.fonts.title);
                SetTextColor(mem_dc, COL_TEXT_PRIMARY);
                let content_left = icon_x + icon_sz + state.scale(12);
                let content_right = w - row_pad_x - badge_w - state.scale(22);
                let mut title_rc = RECT {
                    left: content_left,
                    top: top + state.scale(4),
                    right: content_right,
                    bottom: top + state.scale(24),
                };
                let mut title_u16: Vec<u16> = item.title.encode_utf16().collect();
                DrawTextW(
                    mem_dc,
                    &mut title_u16,
                    &mut title_rc,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
                );

                // Subtitle
                SelectObject(mem_dc, state.fonts.subtitle);
                SetTextColor(
                    mem_dc,
                    if is_sel {
                        COL_TEXT_SELECTED_SUB
                    } else {
                        COL_TEXT_SUBTITLE
                    },
                );
                let mut sub_rc = RECT {
                    left: content_left,
                    top: top + state.scale(23),
                    right: content_right,
                    bottom: bottom - state.scale(3),
                };
                let mut sub_u16: Vec<u16> = item.subtitle.encode_utf16().collect();
                DrawTextW(
                    mem_dc,
                    &mut sub_u16,
                    &mut sub_rc,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
                );

                // Badge pill
                let b_left = w - row_pad_x - badge_w - state.scale(10);
                let b_top = top + ((bottom - top) - badge_h) / 2;
                let b_right = b_left + badge_w;
                let b_bottom = b_top + badge_h;
                let b_col = if is_sel {
                    COL_BADGE_SEL_BG
                } else {
                    COL_BADGE_BG
                };
                let b_brush = CreateSolidBrush(b_col);
                let b_pen = CreatePen(PS_SOLID, 1, b_col);
                let p_old = SelectObject(mem_dc, b_pen);
                let br_old = SelectObject(mem_dc, b_brush);
                let _ = RoundRect(
                    mem_dc,
                    b_left,
                    b_top,
                    b_right,
                    b_bottom,
                    state.scale(6) * 2,
                    state.scale(6) * 2,
                );
                SelectObject(mem_dc, br_old);
                SelectObject(mem_dc, p_old);
                let _ = DeleteObject(b_brush);
                let _ = DeleteObject(b_pen);

                SelectObject(mem_dc, state.fonts.badge);
                SetTextColor(
                    mem_dc,
                    if is_sel {
                        COL_TEXT_PRIMARY
                    } else {
                        COL_TEXT_SUBTITLE
                    },
                );
                let mut badge_rc = RECT {
                    left: b_left,
                    top: b_top,
                    right: b_right,
                    bottom: b_bottom,
                };
                let mut badge_u16: Vec<u16> = item.badge.encode_utf16().collect();
                DrawTextW(
                    mem_dc,
                    &mut badge_u16,
                    &mut badge_rc,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                );
            }
        }

        SelectObject(mem_dc, old_font);
        let _ = BitBlt(hdc, 0, 0, w, h, mem_dc, 0, 0, SRCCOPY);
        let _ = EndPaint(hwnd, &mut ps);
    }
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_CREATE {
        let dpi = {
            let d = GetDpiForWindow(hwnd);
            if d == 0 { 96 } else { d }
        };
        let apps = Arc::new(Mutex::new(Arc::new(index::load_apps_cache())));
        let taskbar_created_msg = RegisterWindowMessageW(w!("TaskbarCreated"));
        let state = Box::new(AppState {
            query: String::new(),
            select_all: false,
            results: Vec::new(),
            selected: 0,
            hovered: None,
            visible: false,
            caret_on: true,
            tracking_mouse: false,
            dpi,
            fonts: CachedFonts::create(dpi),
            backbuffer: BackBuffer::empty(),
            apps: Arc::clone(&apps),
            icons: IconCache::new(hwnd, WM_ICON_READY),
            file_search: FileSearchWorker::new(hwnd),
            search_gen: 0,
            taskbar_created_msg,
        });
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, Box::into_raw(state) as isize);

        if RegisterHotKey(hwnd, HOTKEY_ID, MOD_ALT | MOD_NOREPEAT, VK_SPACE.0 as u32).is_err() {
            let _ = RegisterHotKey(hwnd, HOTKEY_ID, MOD_ALT, VK_SPACE.0 as u32);
        }
        tray::add_tray_icon(hwnd);
        spawn_reindex(hwnd, apps);
        let _ = SetTimer(hwnd, UPDATE_STARTUP_TIMER_ID, 10_000, None);
        let _ = SetTimer(hwnd, UPDATE_PERIODIC_TIMER_ID, 21_600_000, None);
        return LRESULT(0);
    }

    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut AppState;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let state = &mut *ptr;

    if state.taskbar_created_msg != 0 && msg == state.taskbar_created_msg {
        tray::add_tray_icon(hwnd);
        return LRESULT(0);
    }

    match msg {
        WM_ERASEBKGND => LRESULT(1),

        WM_PAINT => {
            paint_window(hwnd, state);
            LRESULT(0)
        }

        WM_HOTKEY => {
            if wparam.0 as i32 == HOTKEY_ID {
                toggle_launcher(hwnd, state);
            }
            LRESULT(0)
        }

        WM_ACTIVATE => {
            if (wparam.0 & 0xFFFF) as u32 == WA_INACTIVE {
                hide_launcher(hwnd, state);
            }
            LRESULT(0)
        }

        WM_TIMER => {
            if wparam.0 == CARET_TIMER_ID && state.visible {
                state.caret_on = !state.caret_on;
                let _ = InvalidateRect(hwnd, None, false);
            } else if wparam.0 == UPDATE_STARTUP_TIMER_ID {
                let _ = KillTimer(hwnd, UPDATE_STARTUP_TIMER_ID);
                updater::spawn_update_check(false);
            } else if wparam.0 == UPDATE_PERIODIC_TIMER_ID {
                updater::spawn_update_check(false);
            }
            LRESULT(0)
        }

        WM_DPICHANGED => {
            let new_dpi = (wparam.0 & 0xFFFF) as u32;
            if new_dpi > 0 && new_dpi != state.dpi {
                state.dpi = new_dpi;
                state.fonts.destroy();
                state.fonts = CachedFonts::create(new_dpi);
                state.backbuffer.destroy();
                state.icons.clear_cache();
                if state.visible {
                    state
                        .icons
                        .prefetch_for_results(&state.results, state.scale(32).max(32));
                    update_window_geometry(hwnd, state, false);
                    let _ = InvalidateRect(hwnd, None, false);
                }
            }
            LRESULT(0)
        }

        WM_INDEX_READY => {
            if state.visible && !state.query.trim().is_empty() {
                state.refresh_results();
                update_window_geometry(hwnd, state, false);
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }

        WM_FILES_READY => {
            if let Some((gen, files)) = state.file_search.take_latest() {
                if state.visible && gen == state.search_gen {
                    let apps = state
                        .apps
                        .lock()
                        .map(|g| Arc::clone(&g))
                        .unwrap_or_else(|_| Arc::new(Vec::new()));
                    state.results = commands::build_results_with_files(&state.query, &apps, &files);
                    state.selected = 0;
                    state.hovered = None;
                    state
                        .icons
                        .prefetch_for_results(&state.results, state.scale(32).max(32));
                    update_window_geometry(hwnd, state, false);
                    let _ = InvalidateRect(hwnd, None, false);
                }
            }
            LRESULT(0)
        }

        WM_ICON_READY => {
            if state.visible {
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }

        WM_KEYDOWN => {
            let vk = wparam.0 as u16;
            let ctrl = GetKeyState(VK_CONTROL.0 as i32) < 0;
            if vk == VK_ESCAPE.0 {
                hide_launcher(hwnd, state);
                return LRESULT(0);
            } else if vk == VK_DOWN.0 {
                if !state.results.is_empty() {
                    state.selected = (state.selected + 1) % state.results.len();
                    let _ = InvalidateRect(hwnd, None, false);
                }
                return LRESULT(0);
            } else if vk == VK_UP.0 {
                if !state.results.is_empty() {
                    state.selected = if state.selected == 0 {
                        state.results.len() - 1
                    } else {
                        state.selected - 1
                    };
                    let _ = InvalidateRect(hwnd, None, false);
                }
                return LRESULT(0);
            } else if vk == VK_RETURN.0 {
                execute_selected(hwnd, state, state.selected);
                return LRESULT(0);
            } else if ctrl && vk == b'A' as u16 {
                if !state.query.is_empty() {
                    state.select_all = true;
                    state.caret_on = true;
                    let _ = InvalidateRect(hwnd, None, false);
                }
                return LRESULT(0);
            } else if ctrl && vk == b'V' as u16 {
                if let Some(pasted) = clipboard::read_text() {
                    if state.select_all {
                        state.query.clear();
                        state.select_all = false;
                    }
                    let remaining = MAX_QUERY_CHARS.saturating_sub(state.query.chars().count());
                    if remaining > 0 {
                        state.query.extend(pasted.chars().take(remaining));
                    }
                    state.caret_on = true;
                    state.refresh_results();
                    update_window_geometry(hwnd, state, false);
                    let _ = InvalidateRect(hwnd, None, false);
                }
                return LRESULT(0);
            } else if vk == VK_BACK.0 && ctrl {
                if state.select_all {
                    state.query.clear();
                    state.select_all = false;
                } else {
                    delete_last_word(&mut state.query);
                }
                state.caret_on = true;
                state.refresh_results();
                update_window_geometry(hwnd, state, false);
                let _ = InvalidateRect(hwnd, None, false);
                return LRESULT(0);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }

        WM_CHAR => {
            let ch_code = wparam.0 as u32;
            let mut changed = false;
            if ch_code == 0x08 {
                if state.select_all {
                    state.query.clear();
                    state.select_all = false;
                    changed = true;
                } else if state.query.pop().is_some() {
                    changed = true;
                }
            } else if ch_code == 0x7F {
                if state.select_all {
                    state.query.clear();
                    state.select_all = false;
                    changed = true;
                } else if !state.query.is_empty() {
                    delete_last_word(&mut state.query);
                    changed = true;
                }
            } else if ch_code >= 0x20 {
                if let Some(ch) = char::from_u32(ch_code) {
                    if state.select_all {
                        state.query.clear();
                        state.select_all = false;
                    }
                    if state.query.chars().count() < MAX_QUERY_CHARS {
                        state.query.push(ch);
                        changed = true;
                    }
                }
            }

            if changed {
                state.caret_on = true;
                state.refresh_results();
                update_window_geometry(hwnd, state, false);
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }

        WM_MOUSEMOVE => {
            if !state.tracking_mouse {
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                if TrackMouseEvent(&mut tme).is_ok() {
                    state.tracking_mouse = true;
                }
            }
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let new_hov = state.row_at_y(y);
            if new_hov != state.hovered {
                state.hovered = new_hov;
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }

        WM_MOUSELEAVE => {
            state.tracking_mouse = false;
            if state.hovered.is_some() {
                state.hovered = None;
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }

        WM_LBUTTONDOWN => {
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            if let Some(idx) = state.row_at_y(y) {
                execute_selected(hwnd, state, idx);
            }
            LRESULT(0)
        }

        tray::WM_TRAYICON => {
            let event = (lparam.0 & 0xFFFF) as u32;
            if event == WM_LBUTTONUP {
                toggle_launcher(hwnd, state);
            } else if event == WM_RBUTTONUP {
                tray::show_context_menu(hwnd);
            }
            LRESULT(0)
        }

        WM_COMMAND => {
            let cmd_id = wparam.0 & 0xFFFF;
            match cmd_id {
                tray::ID_MENU_OPEN => show_launcher(hwnd, state),
                tray::ID_MENU_REINDEX => spawn_reindex(hwnd, Arc::clone(&state.apps)),
                tray::ID_MENU_FOLDERS => index::open_custom_folders_file(),
                tray::ID_MENU_UPDATE => updater::spawn_update_check(true),
                tray::ID_MENU_AUTOSTART => {
                    tray::toggle_autostart();
                }
                tray::ID_MENU_EXIT => {
                    let _ = DestroyWindow(hwnd);
                }
                _ => {}
            }
            LRESULT(0)
        }

        WM_DESTROY => {
            let _ = KillTimer(hwnd, CARET_TIMER_ID);
            let _ = KillTimer(hwnd, UPDATE_STARTUP_TIMER_ID);
            let _ = KillTimer(hwnd, UPDATE_PERIODIC_TIMER_ID);
            let _ = UnregisterHotKey(hwnd, HOTKEY_ID);
            tray::remove_tray_icon(hwnd);
            state.file_search.shutdown();
            state.icons.shutdown();
            state.backbuffer.destroy();
            state.fonts.destroy();
            PostQuitMessage(0);
            LRESULT(0)
        }

        WM_NCDESTROY => {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            drop(Box::from_raw(ptr));
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }

        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
