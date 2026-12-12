#![windows_subsystem = "windows"]
#![allow(non_snake_case)]

use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{COLORREF, ERROR_SUCCESS, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreateFontW, CreatePen,
    CreateSolidBrush, DeleteDC, DeleteObject, DrawTextW, EndPaint, FillRect, InvalidateRect,
    LineTo, MoveToEx, RoundRect, SelectObject, SetBkMode, SetTextColor, CLEARTYPE_QUALITY,
    CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DEFAULT_PITCH, DT_CENTER, DT_END_ELLIPSIS, DT_LEFT,
    DT_SINGLELINE, DT_VCENTER, FF_SWISS, FW_BOLD, FW_NORMAL, FW_SEMIBOLD, HFONT,
    OUT_DEFAULT_PRECIS, PAINTSTRUCT, PS_SOLID, SRCCOPY, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{
    RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ, REG_SZ,
};
use windows::Win32::UI::HiDpi::{
    GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_ESCAPE, VK_RETURN,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AdjustWindowRectEx, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
    DrawIconEx, GetClientRect, GetMessageW, GetSystemMetrics, GetWindowLongPtrW, LoadCursorW,
    LoadIconW, LoadImageW, PostMessageW, PostQuitMessage, RegisterClassExW, SetWindowLongPtrW,
    ShowWindow, TranslateMessage, CS_HREDRAW, CS_VREDRAW, DI_NORMAL, GWLP_USERDATA, HICON,
    IDC_ARROW, IDI_APPLICATION, IMAGE_ICON, LR_DEFAULTCOLOR, LR_SHARED, MSG, SM_CXICON,
    SM_CXSCREEN, SM_CXSMICON, SM_CYICON, SM_CYSCREEN, SM_CYSMICON, SW_SHOW, WM_APP, WM_CREATE,
    WM_DESTROY, WM_DPICHANGED, WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONDOWN, WM_MOUSEMOVE,
    WM_NCDESTROY, WM_PAINT, WNDCLASSEXW, WS_CAPTION, WS_EX_APPWINDOW, WS_MINIMIZEBOX,
    WS_OVERLAPPED, WS_SYSMENU,
};

const PAYLOAD: &[u8] = include_bytes!("../../target/release/carrio.exe");
const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

const WM_SETUP_DONE: u32 = WM_APP + 1;
const WM_MOUSELEAVE: u32 = 0x02A3;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const BASE_W: i32 = 460;
const BASE_H: i32 = 310;

const fn rgb(r: u8, g: u8, b: u8) -> COLORREF {
    COLORREF(((b as u32) << 16) | ((g as u32) << 8) | (r as u32))
}

const COL_BG: COLORREF = rgb(0x18, 0x18, 0x1B);
const COL_CARD: COLORREF = rgb(0x20, 0x20, 0x26);
const COL_BORDER: COLORREF = rgb(0x36, 0x36, 0x42);
const COL_PRIMARY: COLORREF = rgb(0x25, 0x63, 0xEB);
const COL_PRIMARY_HOVER: COLORREF = rgb(0x3B, 0x82, 0xF6);
const COL_SECONDARY: COLORREF = rgb(0x2A, 0x2A, 0x33);
const COL_SECONDARY_HOVER: COLORREF = rgb(0x36, 0x36, 0x42);
const COL_DISABLED: COLORREF = rgb(0x2E, 0x3A, 0x52);
const COL_TEXT: COLORREF = rgb(0xF4, 0xF4, 0xF6);
const COL_SUBTEXT: COLORREF = rgb(0x9C, 0x9C, 0xA8);
const COL_SUCCESS: COLORREF = rgb(0x4A, 0xDE, 0x80);
const COL_ERROR: COLORREF = rgb(0xF8, 0x71, 0x71);

#[derive(Copy, Clone, PartialEq)]
enum HitZone {
    CheckAutostart,
    CheckLaunch,
    BtnPrimary,
    BtnUninstall,
}

struct CachedFonts {
    title: HFONT,
    subtitle: HFONT,
    body: HFONT,
    button: HFONT,
}

impl CachedFonts {
    fn create(dpi: u32) -> Self {
        let s = dpi as f32 / 96.0;
        unsafe {
            Self {
                title: make_font((-21.0 * s).round() as i32, FW_BOLD.0 as i32),
                subtitle: make_font((-13.0 * s).round() as i32, FW_NORMAL.0 as i32),
                body: make_font((-14.0 * s).round() as i32, FW_NORMAL.0 as i32),
                button: make_font((-14.0 * s).round() as i32, FW_SEMIBOLD.0 as i32),
            }
        }
    }

    fn destroy(&mut self) {
        unsafe {
            for f in [&mut self.title, &mut self.subtitle, &mut self.body, &mut self.button] {
                if !f.0.is_null() {
                    let _ = DeleteObject(*f);
                    *f = HFONT::default();
                }
            }
        }
    }
}

unsafe fn make_font(height: i32, weight: i32) -> HFONT {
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

fn load_icon(small: bool) -> HICON {
    unsafe {
        let hinst: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
        let (cx, cy) = if small {
            (GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON))
        } else {
            (GetSystemMetrics(SM_CXICON), GetSystemMetrics(SM_CYICON))
        };
        if let Ok(h) = LoadImageW(
            hinst,
            PCWSTR(1 as *const u16),
            IMAGE_ICON,
            cx,
            cy,
            LR_DEFAULTCOLOR | LR_SHARED,
        ) {
            if !h.0.is_null() {
                return HICON(h.0);
            }
        }
        LoadIconW(None, IDI_APPLICATION).unwrap_or_default()
    }
}

fn load_large_icon(px: i32) -> HICON {
    unsafe {
        let hinst: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
        if let Ok(h) = LoadImageW(
            hinst,
            PCWSTR(1 as *const u16),
            IMAGE_ICON,
            px,
            px,
            LR_DEFAULTCOLOR | LR_SHARED,
        ) {
            if !h.0.is_null() {
                return HICON(h.0);
            }
        }
        LoadIconW(None, IDI_APPLICATION).unwrap_or_default()
    }
}

fn installed_exe_path() -> Option<PathBuf> {
    let local = std::env::var("LOCALAPPDATA").ok()?;
    let p = PathBuf::from(local).join("Programs").join("Carrio").join("carrio.exe");
    if p.is_file() {
        Some(p)
    } else {
        None
    }
}

fn read_installed_version() -> Option<String> {
    let mut hkey = HKEY::default();
    let subkey = w!(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Carrio");
    if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, subkey, 0, KEY_READ, &mut hkey) } != ERROR_SUCCESS {
        return None;
    }

    let mut reg_type = REG_SZ;
    let mut byte_len = 0u32;
    let res = unsafe {
        RegQueryValueExW(
            hkey,
            w!("DisplayVersion"),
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

    let mut buf = vec![0u16; (byte_len as usize / 2) + 1];
    let mut actual = (buf.len() * 2) as u32;
    let res2 = unsafe {
        RegQueryValueExW(
            hkey,
            w!("DisplayVersion"),
            None,
            Some(&mut reg_type),
            Some(buf.as_mut_ptr() as *mut u8),
            Some(&mut actual),
        )
    };
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    if res2 != ERROR_SUCCESS {
        return None;
    }
    let chars = (actual as usize / 2).min(buf.len());
    let s = String::from_utf16_lossy(&buf[..chars]);
    let trimmed = s.trim_end_matches('\0').trim().to_string();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed)
    }
}

struct SetupState {
    dpi: u32,
    fonts: CachedFonts,
    icon_48: HICON,
    autostart: bool,
    launch_after: bool,
    installed: bool,
    installed_ver: Option<String>,
    busy: bool,
    done_close: bool,
    status_text: String,
    status_color: COLORREF,
    hovered: Option<HitZone>,
    tracking_mouse: bool,
}

impl SetupState {
    fn scale(&self, px: i32) -> i32 {
        ((px as f32) * (self.dpi as f32 / 96.0)).round() as i32
    }

    fn refresh_install_status(&mut self) {
        self.installed = installed_exe_path().is_some();
        self.installed_ver = if self.installed {
            read_installed_version()
        } else {
            None
        };
    }

    fn rects(&self, w: i32, h: i32) -> [(HitZone, RECT); 4] {
        let pad = self.scale(26);
        let chk_auto = RECT {
            left: pad,
            top: self.scale(118),
            right: w - pad,
            bottom: self.scale(150),
        };
        let chk_launch = RECT {
            left: pad,
            top: self.scale(156),
            right: w - pad,
            bottom: self.scale(188),
        };
        let btn_h = self.scale(38);
        let btn_y1 = h - self.scale(24);
        let btn_y0 = btn_y1 - btn_h;
        let btn_primary = RECT {
            left: w - pad - self.scale(148),
            top: btn_y0,
            right: w - pad,
            bottom: btn_y1,
        };
        let btn_uninst = RECT {
            left: pad,
            top: btn_y0,
            right: pad + self.scale(110),
            bottom: btn_y1,
        };
        [
            (HitZone::CheckAutostart, chk_auto),
            (HitZone::CheckLaunch, chk_launch),
            (HitZone::BtnPrimary, btn_primary),
            (HitZone::BtnUninstall, btn_uninst),
        ]
    }

    fn hit_test(&self, w: i32, h: i32, x: i32, y: i32) -> Option<HitZone> {
        for (zone, rc) in self.rects(w, h) {
            if zone == HitZone::BtnUninstall && (!self.installed || self.done_close) {
                continue;
            }
            if x >= rc.left && x <= rc.right && y >= rc.top && y <= rc.bottom {
                return Some(zone);
            }
        }
        None
    }
}

fn spawn_action(hwnd: HWND, uninstall: bool, autostart: bool, launch_after: bool) {
    let hwnd_raw = hwnd.0 as usize;
    std::thread::spawn(move || {
        let res = run_payload_action(uninstall, autostart, launch_after);
        let payload = Box::new(match res {
            Ok(msg) => (true, msg),
            Err(err) => (false, err),
        });
        let target = HWND(hwnd_raw as *mut core::ffi::c_void);
        unsafe {
            let _ = PostMessageW(
                target,
                WM_SETUP_DONE,
                WPARAM(usize::from(uninstall)),
                LPARAM(Box::into_raw(payload) as isize),
            );
        }
    });
}

fn run_payload_action(uninstall: bool, autostart: bool, launch_after: bool) -> Result<String, String> {
    if uninstall {
        if let Some(exe) = installed_exe_path() {
            let status = Command::new(&exe)
                .args(["--uninstall", "--quiet"])
                .creation_flags(CREATE_NO_WINDOW)
                .status()
                .map_err(|e| format!("Failed to run uninstaller: {e}"))?;
            if !status.success() {
                return Err(format!("Uninstall exited with status {status}"));
            }
            return Ok("Carrio has been cleanly uninstalled.".to_string());
        }
    }

    let temp_exe = std::env::temp_dir().join("carrio-setup-payload.exe");
    std::fs::write(&temp_exe, PAYLOAD)
        .map_err(|e| format!("Failed to extract installer payload: {e}"))?;

    let mut args = vec![
        if uninstall { "--uninstall" } else { "--install" },
        "--quiet",
    ];
    if !uninstall {
        if !autostart {
            args.push("--no-autostart");
        }
        if !launch_after {
            args.push("--no-launch");
        }
    }

    let status = Command::new(&temp_exe)
        .args(&args)
        .creation_flags(CREATE_NO_WINDOW)
        .status();
    let _ = std::fs::remove_file(&temp_exe);

    let status = status.map_err(|e| format!("Failed to run setup payload: {e}"))?;
    if !status.success() {
        return Err(format!("Setup exited with status {status}"));
    }

    if uninstall {
        Ok("Carrio has been cleanly uninstalled.".to_string())
    } else if launch_after {
        Ok("Installed! Carrio is running — press Alt + Space anytime.".to_string())
    } else {
        Ok("Installed to LocalAppData\\Programs\\Carrio.".to_string())
    }
}

fn draw_checkbox(
    hdc: windows::Win32::Graphics::Gdi::HDC,
    state: &SetupState,
    rc: RECT,
    checked: bool,
    hovered: bool,
    label: &str,
) {
    unsafe {
        let box_sz = state.scale(18);
        let bx = rc.left;
        let by = rc.top + (rc.bottom - rc.top - box_sz) / 2;

        let fill_col = if checked {
            COL_PRIMARY
        } else if hovered {
            COL_SECONDARY_HOVER
        } else {
            COL_CARD
        };
        let border_col = if checked {
            COL_PRIMARY
        } else if hovered {
            COL_PRIMARY_HOVER
        } else {
            COL_BORDER
        };

        let br = CreateSolidBrush(fill_col);
        let pen = CreatePen(PS_SOLID, 1, border_col);
        let old_b = SelectObject(hdc, br);
        let old_p = SelectObject(hdc, pen);
        let _ = RoundRect(
            hdc,
            bx,
            by,
            bx + box_sz,
            by + box_sz,
            state.scale(5) * 2,
            state.scale(5) * 2,
        );
        SelectObject(hdc, old_b);
        SelectObject(hdc, old_p);
        let _ = DeleteObject(br);
        let _ = DeleteObject(pen);

        if checked {
            let tick_pen = CreatePen(PS_SOLID, state.scale(2).max(2), COL_TEXT);
            let old_tp = SelectObject(hdc, tick_pen);
            let _ = MoveToEx(hdc, bx + state.scale(4), by + state.scale(9), None);
            let _ = LineTo(hdc, bx + state.scale(8), by + state.scale(13));
            let _ = LineTo(hdc, bx + state.scale(14), by + state.scale(5));
            SelectObject(hdc, old_tp);
            let _ = DeleteObject(tick_pen);
        }

        SelectObject(hdc, state.fonts.body);
        SetTextColor(hdc, COL_TEXT);
        let mut lbl_rc = RECT {
            left: bx + box_sz + state.scale(12),
            top: rc.top,
            right: rc.right,
            bottom: rc.bottom,
        };
        let mut lbl_u16: Vec<u16> = label.encode_utf16().collect();
        DrawTextW(
            hdc,
            &mut lbl_u16,
            &mut lbl_rc,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
        );
    }
}

fn draw_button(
    hdc: windows::Win32::Graphics::Gdi::HDC,
    state: &SetupState,
    rc: RECT,
    fill: COLORREF,
    border: COLORREF,
    label: &str,
) {
    unsafe {
        let br = CreateSolidBrush(fill);
        let pen = CreatePen(PS_SOLID, 1, border);
        let old_b = SelectObject(hdc, br);
        let old_p = SelectObject(hdc, pen);
        let r = state.scale(8) * 2;
        let _ = RoundRect(hdc, rc.left, rc.top, rc.right, rc.bottom, r, r);
        SelectObject(hdc, old_b);
        SelectObject(hdc, old_p);
        let _ = DeleteObject(br);
        let _ = DeleteObject(pen);

        SelectObject(hdc, state.fonts.button);
        SetTextColor(hdc, COL_TEXT);
        let mut tr = rc;
        let mut u16: Vec<u16> = label.encode_utf16().collect();
        DrawTextW(hdc, &mut u16, &mut tr, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
    }
}

fn paint_window(hwnd: HWND, state: &SetupState) {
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
            let _ = EndPaint(hwnd, &mut ps);
            return;
        }

        let mem_dc = CreateCompatibleDC(hdc);
        let mem_bmp = CreateCompatibleBitmap(hdc, w, h);
        let old_bmp = SelectObject(mem_dc, mem_bmp);

        let bg_br = CreateSolidBrush(COL_BG);
        FillRect(mem_dc, &rc, bg_br);
        let _ = DeleteObject(bg_br);

        let pad = state.scale(26);
        let icon_sz = state.scale(48);
        let _ = DrawIconEx(
            mem_dc,
            pad,
            state.scale(24),
            state.icon_48,
            icon_sz,
            icon_sz,
            0,
            None,
            DI_NORMAL,
        );

        SetBkMode(mem_dc, TRANSPARENT);
        let text_x = pad + icon_sz + state.scale(16);

        SelectObject(mem_dc, state.fonts.title);
        SetTextColor(mem_dc, COL_TEXT);
        let mut t_rc = RECT {
            left: text_x,
            top: state.scale(22),
            right: w - pad,
            bottom: state.scale(50),
        };
        let mut title_u16: Vec<u16> = "Carrio Setup".encode_utf16().collect();
        DrawTextW(mem_dc, &mut title_u16, &mut t_rc, DT_LEFT | DT_VCENTER | DT_SINGLELINE);

        SelectObject(mem_dc, state.fonts.subtitle);
        SetTextColor(mem_dc, COL_SUBTEXT);
        let sub_text = match (&state.installed, &state.installed_ver) {
            (true, Some(v)) => format!("v{APP_VERSION}  •  Installed: v{v} (LocalAppData)"),
            (true, None) => format!("v{APP_VERSION}  •  Currently installed on this PC"),
            (false, _) => format!("v{APP_VERSION}  •  Ultra-lightweight Windows launcher"),
        };
        let mut sub_rc = RECT {
            left: text_x,
            top: state.scale(50),
            right: w - pad,
            bottom: state.scale(72),
        };
        let mut sub_u16: Vec<u16> = sub_text.encode_utf16().collect();
        DrawTextW(
            mem_dc,
            &mut sub_u16,
            &mut sub_rc,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
        );

        // Divider
        let div_rc = RECT {
            left: pad,
            top: state.scale(94),
            right: w - pad,
            bottom: state.scale(95),
        };
        let div_br = CreateSolidBrush(COL_BORDER);
        FillRect(mem_dc, &div_rc, div_br);
        let _ = DeleteObject(div_br);

        let rects = state.rects(w, h);
        draw_checkbox(
            mem_dc,
            state,
            rects[0].1,
            state.autostart,
            state.hovered == Some(HitZone::CheckAutostart),
            "Start Carrio automatically with Windows",
        );
        draw_checkbox(
            mem_dc,
            state,
            rects[1].1,
            state.launch_after,
            state.hovered == Some(HitZone::CheckLaunch),
            "Launch Carrio immediately after setup",
        );

        // Status line
        SelectObject(mem_dc, state.fonts.subtitle);
        SetTextColor(mem_dc, state.status_color);
        let mut st_rc = RECT {
            left: pad,
            top: state.scale(202),
            right: w - pad,
            bottom: state.scale(232),
        };
        let mut st_u16: Vec<u16> = state.status_text.encode_utf16().collect();
        DrawTextW(
            mem_dc,
            &mut st_u16,
            &mut st_rc,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
        );

        // Primary button
        let primary_label = if state.busy {
            "Working..."
        } else if state.done_close {
            "Close"
        } else if state.installed {
            "Update / Reinstall"
        } else {
            "Install Carrio"
        };
        let primary_fill = if state.busy {
            COL_DISABLED
        } else if state.hovered == Some(HitZone::BtnPrimary) {
            COL_PRIMARY_HOVER
        } else {
            COL_PRIMARY
        };
        draw_button(mem_dc, state, rects[2].1, primary_fill, primary_fill, primary_label);

        if state.installed && !state.done_close {
            let sec_fill = if state.hovered == Some(HitZone::BtnUninstall) && !state.busy {
                COL_SECONDARY_HOVER
            } else {
                COL_SECONDARY
            };
            draw_button(mem_dc, state, rects[3].1, sec_fill, COL_BORDER, "Uninstall");
        }

        let _ = BitBlt(hdc, 0, 0, w, h, mem_dc, 0, 0, SRCCOPY);
        SelectObject(mem_dc, old_bmp);
        let _ = DeleteObject(mem_bmp);
        let _ = DeleteDC(mem_dc);
        let _ = EndPaint(hwnd, &mut ps);
    }
}

fn trigger_primary(hwnd: HWND, state: &mut SetupState) {
    if state.busy {
        return;
    }
    if state.done_close {
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
        return;
    }
    state.busy = true;
    state.status_text = "Installing Carrio and configuring startup...".to_string();
    state.status_color = COL_SUBTEXT;
    unsafe {
        let _ = InvalidateRect(hwnd, None, false);
    }
    spawn_action(hwnd, false, state.autostart, state.launch_after);
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if msg == WM_CREATE {
        let dpi = {
            let d = GetDpiForWindow(hwnd);
            if d == 0 { 96 } else { d }
        };
        let mut state = Box::new(SetupState {
            dpi,
            fonts: CachedFonts::create(dpi),
            icon_48: load_large_icon(((48.0 * dpi as f32) / 96.0).round() as i32),
            autostart: true,
            launch_after: true,
            installed: false,
            installed_ver: None,
            busy: false,
            done_close: false,
            status_text: "Installs per-user (no Administrator needed) with auto-updates.".to_string(),
            status_color: COL_SUBTEXT,
            hovered: None,
            tracking_mouse: false,
        });
        state.refresh_install_status();
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, Box::into_raw(state) as isize);
        return LRESULT(0);
    }

    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut SetupState;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let state = &mut *ptr;

    match msg {
        WM_ERASEBKGND => LRESULT(1),

        WM_PAINT => {
            paint_window(hwnd, state);
            LRESULT(0)
        }

        WM_DPICHANGED => {
            let new_dpi = (wparam.0 & 0xFFFF) as u32;
            if new_dpi > 0 && new_dpi != state.dpi {
                state.dpi = new_dpi;
                state.fonts.destroy();
                state.fonts = CachedFonts::create(new_dpi);
                state.icon_48 = load_large_icon(((48.0 * new_dpi as f32) / 96.0).round() as i32);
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
            let mut rc = RECT::default();
            let _ = GetClientRect(hwnd, &mut rc);
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let new_hov = state.hit_test(rc.right - rc.left, rc.bottom - rc.top, x, y);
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
            if state.busy {
                return LRESULT(0);
            }
            let mut rc = RECT::default();
            let _ = GetClientRect(hwnd, &mut rc);
            let pt = POINT {
                x: (lparam.0 & 0xFFFF) as i16 as i32,
                y: ((lparam.0 >> 16) & 0xFFFF) as i16 as i32,
            };
            match state.hit_test(rc.right - rc.left, rc.bottom - rc.top, pt.x, pt.y) {
                Some(HitZone::CheckAutostart) => {
                    state.autostart = !state.autostart;
                    state.done_close = false;
                    let _ = InvalidateRect(hwnd, None, false);
                }
                Some(HitZone::CheckLaunch) => {
                    state.launch_after = !state.launch_after;
                    state.done_close = false;
                    let _ = InvalidateRect(hwnd, None, false);
                }
                Some(HitZone::BtnPrimary) => trigger_primary(hwnd, state),
                Some(HitZone::BtnUninstall) => {
                    state.busy = true;
                    state.status_text = "Uninstalling Carrio...".to_string();
                    state.status_color = COL_SUBTEXT;
                    let _ = InvalidateRect(hwnd, None, false);
                    spawn_action(hwnd, true, false, false);
                }
                None => {}
            }
            LRESULT(0)
        }

        WM_KEYDOWN => {
            let vk = wparam.0 as u16;
            if vk == VK_ESCAPE.0 && !state.busy {
                let _ = DestroyWindow(hwnd);
                return LRESULT(0);
            } else if vk == VK_RETURN.0 {
                trigger_primary(hwnd, state);
                return LRESULT(0);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }

        WM_SETUP_DONE => {
            let boxed = Box::from_raw(lparam.0 as *mut (bool, String));
            let (ok, message) = *boxed;
            state.busy = false;
            state.refresh_install_status();
            state.done_close = ok;
            state.status_text = message;
            state.status_color = if ok { COL_SUCCESS } else { COL_ERROR };
            let _ = InvalidateRect(hwnd, None, false);
            LRESULT(0)
        }

        WM_DESTROY => {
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

fn main() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);

        let hinstance: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
        let class_name = w!("CarrioSetupWindowClass");

        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinstance,
            hIcon: load_icon(false),
            hIconSm: load_icon(true),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: class_name,
            ..Default::default()
        };

        if RegisterClassExW(&wc) == 0 {
            return;
        }

        let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
        let ex_style = WS_EX_APPWINDOW;
        let mut wr = RECT {
            left: 0,
            top: 0,
            right: BASE_W,
            bottom: BASE_H,
        };
        let _ = AdjustWindowRectEx(&mut wr, style, false, ex_style);
        let win_w = wr.right - wr.left;
        let win_h = wr.bottom - wr.top;
        let x = (GetSystemMetrics(SM_CXSCREEN) - win_w) / 2;
        let y = (GetSystemMetrics(SM_CYSCREEN) - win_h) / 2;

        let Ok(hwnd) = CreateWindowExW(
            ex_style,
            class_name,
            w!("Carrio Setup"),
            style,
            x,
            y,
            win_w,
            win_h,
            None,
            None,
            hinstance,
            None,
        ) else {
            return;
        };

        let _ = ShowWindow(hwnd, SW_SHOW);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}
