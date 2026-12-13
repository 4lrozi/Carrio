#![cfg_attr(not(test), windows_subsystem = "windows")]
#![allow(non_snake_case)]

use std::path::{Path, PathBuf};

use windows::core::{w, Interface, PCWSTR};
use windows::Win32::Foundation::{
    CloseHandle, COLORREF, ERROR_SUCCESS, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT,
    WAIT_OBJECT_0, WPARAM,
};
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWINDOWATTRIBUTE};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreateFontW, CreatePen,
    CreateSolidBrush, DeleteDC, DeleteObject, DrawTextW, EndPaint, ExtCreatePen, FillRect,
    GetMonitorInfoW, InvalidateRect, MonitorFromPoint, MonitorFromWindow, Polyline, RoundRect,
    SelectObject, SetBkMode, SetTextColor, BS_SOLID, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS,
    DEFAULT_CHARSET, DEFAULT_PITCH, DT_CENTER, DT_END_ELLIPSIS, DT_LEFT, DT_SINGLELINE,
    DT_VCENTER, DT_WORDBREAK, FF_SWISS, FW_BOLD, FW_NORMAL, FW_SEMIBOLD, HFONT, LOGBRUSH,
    MONITORINFO, MONITOR_DEFAULTTONEAREST, OUT_DEFAULT_PRECIS, PAINTSTRUCT, PS_ENDCAP_ROUND,
    PS_GEOMETRIC, PS_JOIN_ROUND, PS_SOLID, SRCCOPY, TRANSPARENT,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, IPersistFile, CLSCTX_INPROC_SERVER,
    COINIT_APARTMENTTHREADED,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteTreeW, RegDeleteValueW, RegOpenKeyExW,
    RegQueryValueExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_DWORD,
    REG_OPTION_NON_VOLATILE, REG_SZ,
};
use windows::Win32::System::Threading::{
    OpenProcess, TerminateProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
};
use windows::Win32::UI::HiDpi::{
    AdjustWindowRectExForDpi, GetDpiForMonitor, GetDpiForSystem, GetDpiForWindow,
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, MDT_EFFECTIVE_DPI,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_ESCAPE, VK_RETURN,
};
use windows::Win32::UI::Shell::{
    IShellLinkW, SHChangeNotify, ShellExecuteW, ShellLink, SHCNE_ASSOCCHANGED, SHCNF_IDLIST,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AdjustWindowRectEx, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
    DrawIconEx, FindWindowW, GetClientRect, GetCursorPos, GetMessageW, GetSystemMetrics,
    GetWindowLongPtrW, GetWindowThreadProcessId, LoadCursorW, LoadIconW, LoadImageW, PostMessageW,
    PostQuitMessage, RegisterClassExW, SetCursor, SetWindowLongPtrW, SetWindowPos, ShowWindow,
    TranslateMessage, CS_HREDRAW, CS_VREDRAW, DI_NORMAL, GWLP_USERDATA, HICON, HTCLIENT,
    IDC_ARROW, IDC_HAND, IDI_APPLICATION, IMAGE_ICON, LR_DEFAULTCOLOR, LR_SHARED, MSG,
    SM_CXICON, SM_CXSCREEN, SM_CXSMICON, SM_CYICON, SM_CYSCREEN, SM_CYSMICON, SWP_NOACTIVATE,
    SWP_NOZORDER, SW_SHOW, SW_SHOWNORMAL, WM_APP, WM_CLOSE, WM_CREATE, WM_DESTROY, WM_DPICHANGED,
    WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONDOWN, WM_MOUSEMOVE, WM_NCDESTROY, WM_PAINT,
    WM_SETCURSOR, WNDCLASSEXW, WS_CAPTION, WS_EX_APPWINDOW, WS_MINIMIZEBOX, WS_OVERLAPPED,
    WS_SYSMENU,
};

const PAYLOAD: &[u8] = include_bytes!("../../target/release/carrio.exe");
const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

const WM_SETUP_DONE: u32 = WM_APP + 1;
const WM_MOUSELEAVE: u32 = 0x02A3;

const BASE_W: i32 = 480;
const BASE_H: i32 = 336;

const RUN_SUBKEY: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
const RUN_VALUE: PCWSTR = w!("Carrio");
const UNINSTALL_SUBKEY: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Carrio");

const WINDOW_STYLE: windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE =
    windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE(
        WS_OVERLAPPED.0 | WS_CAPTION.0 | WS_SYSMENU.0 | WS_MINIMIZEBOX.0,
    );
const WINDOW_EX_STYLE: windows::Win32::UI::WindowsAndMessaging::WINDOW_EX_STYLE = WS_EX_APPWINDOW;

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

#[derive(Copy, Clone, Debug, PartialEq)]
enum HitZone {
    CheckAutostart,
    CheckLaunch,
    BtnPrimary,
    BtnUninstall,
}

#[derive(Copy, Clone, Debug)]
struct LayoutRects {
    icon: RECT,
    title: RECT,
    subtitle: RECT,
    divider: RECT,
    card: RECT,
    chk_auto: RECT,
    chk_launch: RECT,
    status: RECT,
    btn_uninst: RECT,
    btn_primary: RECT,
}

fn scale_px(px: i32, dpi: u32) -> i32 {
    ((px as f32) * (dpi as f32 / 96.0)).round() as i32
}

fn compute_layout(dpi: u32, w: i32, h: i32) -> LayoutRects {
    let pad = scale_px(24, dpi);
    let icon_sz = scale_px(48, dpi);
    let text_x = pad + icon_sz + scale_px(16, dpi);
    let chk_pad_x = pad + scale_px(14, dpi);
    let btn_h = scale_px(38, dpi);
    let btn_y1 = h - scale_px(24, dpi);
    let btn_y0 = btn_y1 - btn_h;

    LayoutRects {
        icon: RECT {
            left: pad,
            top: scale_px(22, dpi),
            right: pad + icon_sz,
            bottom: scale_px(22, dpi) + icon_sz,
        },
        title: RECT {
            left: text_x,
            top: scale_px(20, dpi),
            right: w - pad,
            bottom: scale_px(48, dpi),
        },
        subtitle: RECT {
            left: text_x,
            top: scale_px(48, dpi),
            right: w - pad,
            bottom: scale_px(70, dpi),
        },
        divider: RECT {
            left: pad,
            top: scale_px(88, dpi),
            right: w - pad,
            bottom: scale_px(88, dpi) + 1,
        },
        card: RECT {
            left: pad,
            top: scale_px(104, dpi),
            right: w - pad,
            bottom: scale_px(192, dpi),
        },
        chk_auto: RECT {
            left: chk_pad_x,
            top: scale_px(112, dpi),
            right: w - chk_pad_x,
            bottom: scale_px(144, dpi),
        },
        chk_launch: RECT {
            left: chk_pad_x,
            top: scale_px(150, dpi),
            right: w - chk_pad_x,
            bottom: scale_px(182, dpi),
        },
        status: RECT {
            left: pad,
            top: scale_px(204, dpi),
            right: w - pad,
            bottom: scale_px(254, dpi),
        },
        btn_uninst: RECT {
            left: pad,
            top: btn_y0,
            right: pad + scale_px(116, dpi),
            bottom: btn_y1,
        },
        btn_primary: RECT {
            left: w - pad - scale_px(172, dpi),
            top: btn_y0,
            right: w - pad,
            bottom: btn_y1,
        },
    }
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
                title: make_font((-20.0 * s).round() as i32, FW_BOLD.0 as i32),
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

fn to_u16_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn install_dir() -> Result<PathBuf, String> {
    let local = std::env::var("LOCALAPPDATA")
        .map_err(|_| "LOCALAPPDATA environment variable is not set".to_string())?;
    Ok(PathBuf::from(local).join("Programs").join("Carrio"))
}

fn start_menu_shortcut_path() -> Result<PathBuf, String> {
    let appdata = std::env::var("APPDATA")
        .map_err(|_| "APPDATA environment variable is not set".to_string())?;
    Ok(PathBuf::from(appdata)
        .join("Microsoft")
        .join("Windows")
        .join("Start Menu")
        .join("Programs")
        .join("Carrio.lnk"))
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

fn read_reg_sz(subkey: PCWSTR, value_name: PCWSTR) -> Option<String> {
    let mut hkey = HKEY::default();
    if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, subkey, 0, KEY_READ, &mut hkey) } != ERROR_SUCCESS
    {
        return None;
    }

    let mut reg_type = REG_SZ;
    let mut byte_len = 0u32;
    let res = unsafe {
        RegQueryValueExW(
            hkey,
            value_name,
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
            value_name,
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

fn read_installed_version() -> Option<String> {
    read_reg_sz(UNINSTALL_SUBKEY, w!("DisplayVersion"))
}

fn is_autostart_enabled() -> bool {
    read_reg_sz(RUN_SUBKEY, RUN_VALUE).is_some()
}

fn set_reg_sz(hkey: HKEY, name: PCWSTR, value: &str) -> Result<(), String> {
    let utf16 = to_u16_null(value);
    let bytes =
        unsafe { std::slice::from_raw_parts(utf16.as_ptr() as *const u8, utf16.len() * 2) };
    let status = unsafe { RegSetValueExW(hkey, name, 0, REG_SZ, Some(bytes)) };
    if status == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(format!("Registry write failed (code {})", status.0))
    }
}

fn set_reg_dword(hkey: HKEY, name: PCWSTR, value: u32) -> Result<(), String> {
    let bytes = value.to_le_bytes();
    let status = unsafe { RegSetValueExW(hkey, name, 0, REG_DWORD, Some(&bytes)) };
    if status == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(format!("Registry DWORD write failed (code {})", status.0))
    }
}

fn set_startup_entry(exe_path: &Path) -> Result<(), String> {
    let mut hkey = HKEY::default();
    let status = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, RUN_SUBKEY, 0, KEY_WRITE, &mut hkey) };
    if status != ERROR_SUCCESS {
        return Err(format!("Failed to open HKCU Run key (code {})", status.0));
    }
    let cmd = format!("\"{}\"", exe_path.display());
    let res = set_reg_sz(hkey, RUN_VALUE, &cmd);
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    res
}

fn remove_startup_entry() {
    let mut hkey = HKEY::default();
    if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, RUN_SUBKEY, 0, KEY_WRITE, &mut hkey) }
        == ERROR_SUCCESS
    {
        let _ = unsafe { RegDeleteValueW(hkey, RUN_VALUE) };
        unsafe {
            let _ = RegCloseKey(hkey);
        }
    }
}

fn set_uninstall_entry(dir: &Path, exe_path: &Path) -> Result<(), String> {
    let mut hkey = HKEY::default();
    let status = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            UNINSTALL_SUBKEY,
            0,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            None,
            &mut hkey,
            None,
        )
    };
    if status != ERROR_SUCCESS {
        return Err(format!("Failed to create Uninstall key (code {})", status.0));
    }

    let exe_str = exe_path.to_string_lossy();
    let dir_str = dir.to_string_lossy();
    let res = (|| {
        set_reg_sz(hkey, w!("DisplayName"), "Carrio")?;
        set_reg_sz(hkey, w!("DisplayVersion"), APP_VERSION)?;
        set_reg_sz(hkey, w!("Publisher"), "Carrio")?;
        set_reg_sz(hkey, w!("InstallLocation"), &dir_str)?;
        set_reg_sz(hkey, w!("DisplayIcon"), &format!("{exe_str},0"))?;
        set_reg_sz(hkey, w!("UninstallString"), &format!("\"{exe_str}\" --uninstall"))?;
        set_reg_dword(hkey, w!("NoModify"), 1)?;
        set_reg_dword(hkey, w!("NoRepair"), 1)?;
        Ok(())
    })();

    unsafe {
        let _ = RegCloseKey(hkey);
    }
    res
}

fn remove_uninstall_entry() {
    unsafe {
        let _ = RegDeleteTreeW(HKEY_CURRENT_USER, UNINSTALL_SUBKEY);
    }
}

fn create_shortcut(lnk_path: &Path, target_exe: &Path, workdir: &Path) -> Result<(), String> {
    if let Some(parent) = lnk_path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create Start Menu directory: {e}"))?;
    }

    let target_w = to_u16_null(&target_exe.to_string_lossy());
    let dir_w = to_u16_null(&workdir.to_string_lossy());
    let desc_w = to_u16_null("Carrio — Ultra-lightweight Windows launcher (Alt + Space)");
    let lnk_w = to_u16_null(&lnk_path.to_string_lossy());

    unsafe {
        let co_hr = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let co_init = co_hr.is_ok();

        let result = (|| -> Result<(), String> {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)
                .map_err(|e| format!("CoCreateInstance(ShellLink) failed: {e}"))?;
            link.SetPath(PCWSTR(target_w.as_ptr()))
                .map_err(|e| format!("IShellLinkW::SetPath failed: {e}"))?;
            link.SetWorkingDirectory(PCWSTR(dir_w.as_ptr()))
                .map_err(|e| format!("IShellLinkW::SetWorkingDirectory failed: {e}"))?;
            link.SetDescription(PCWSTR(desc_w.as_ptr()))
                .map_err(|e| format!("IShellLinkW::SetDescription failed: {e}"))?;

            let persist: IPersistFile = link
                .cast()
                .map_err(|e| format!("Query IPersistFile failed: {e}"))?;
            persist
                .Save(PCWSTR(lnk_w.as_ptr()), true)
                .map_err(|e| format!("IPersistFile::Save failed: {e}"))?;
            Ok(())
        })();

        if co_init {
            CoUninitialize();
        }
        result
    }
}

fn stop_running_carrio() {
    unsafe {
        for _ in 0..5 {
            let Ok(hwnd) = FindWindowW(w!("CarrioWindowClass"), PCWSTR::null()) else {
                break;
            };
            if hwnd.0.is_null() {
                break;
            }
            let mut pid = 0u32;
            let _ = GetWindowThreadProcessId(hwnd, Some(&mut pid));
            let hproc = if pid != 0 {
                OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_TERMINATE, false, pid)
                    .or_else(|_| OpenProcess(PROCESS_SYNCHRONIZE, false, pid))
                    .ok()
            } else {
                None
            };

            let _ = PostMessageW(hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));

            if let Some(proc_handle) = hproc {
                if WaitForSingleObject(proc_handle, 3000) != WAIT_OBJECT_0 {
                    let _ = TerminateProcess(proc_handle, 0);
                    let _ = WaitForSingleObject(proc_handle, 1000);
                }
                let _ = CloseHandle(proc_handle);
            } else {
                for _ in 0..20 {
                    std::thread::sleep(std::time::Duration::from_millis(100));
                    if FindWindowW(w!("CarrioWindowClass"), PCWSTR::null()).is_err() {
                        break;
                    }
                }
            }
        }
    }
}

fn perform_install(autostart: bool, launch_after: bool) -> Result<String, String> {
    let dir = install_dir()?;
    let target_exe = dir.join("carrio.exe");
    let temp_exe = dir.join("carrio.exe.tmp");
    let lnk_path = start_menu_shortcut_path()?;

    stop_running_carrio();

    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("Failed to create {}: {e}", dir.display()))?;

    std::fs::write(&temp_exe, PAYLOAD)
        .map_err(|e| format!("Failed to write {}: {e}", temp_exe.display()))?;

    let mut last_err = None;
    for _ in 0..15 {
        if target_exe.exists() {
            if let Err(e) = std::fs::remove_file(&target_exe) {
                last_err = Some(format!("Failed to remove existing {}: {e}", target_exe.display()));
                std::thread::sleep(std::time::Duration::from_millis(150));
                continue;
            }
        }
        match std::fs::rename(&temp_exe, &target_exe) {
            Ok(()) => {
                last_err = None;
                break;
            }
            Err(e) => {
                last_err = Some(format!("Failed to install {}: {e}", target_exe.display()));
                std::thread::sleep(std::time::Duration::from_millis(150));
            }
        }
    }
    if let Some(err) = last_err {
        let _ = std::fs::remove_file(&temp_exe);
        return Err(err);
    }

    create_shortcut(&lnk_path, &target_exe, &dir)?;
    if autostart {
        set_startup_entry(&target_exe)?;
    } else {
        remove_startup_entry();
    }
    set_uninstall_entry(&dir, &target_exe)?;

    unsafe {
        SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None);
    }

    if launch_after {
        let exe_w = to_u16_null(&target_exe.to_string_lossy());
        let dir_w = to_u16_null(&dir.to_string_lossy());
        let res = unsafe {
            ShellExecuteW(
                HWND::default(),
                w!("open"),
                PCWSTR(exe_w.as_ptr()),
                PCWSTR::null(),
                PCWSTR(dir_w.as_ptr()),
                SW_SHOWNORMAL,
            )
        };
        if (res.0 as isize) <= 32 {
            return Err(format!("Installed, but failed to launch {}", target_exe.display()));
        }
        Ok("Installed! Carrio is running — press Alt + Space anytime.".to_string())
    } else {
        Ok("Installed to LocalAppData\\Programs\\Carrio.".to_string())
    }
}

fn perform_uninstall() -> Result<String, String> {
    let dir = install_dir()?;
    let lnk_path = start_menu_shortcut_path()?;

    stop_running_carrio();
    remove_startup_entry();
    remove_uninstall_entry();

    if lnk_path.exists() {
        let _ = std::fs::remove_file(&lnk_path);
        if lnk_path.exists() {
            return Err(format!("Failed to remove Start Menu shortcut {}", lnk_path.display()));
        }
    }

    if dir.exists() {
        let mut last_err = None;
        for _ in 0..15 {
            if !dir.exists() {
                last_err = None;
                break;
            }
            match std::fs::remove_dir_all(&dir) {
                Ok(()) => {
                    last_err = None;
                    break;
                }
                Err(e) => {
                    last_err = Some(e);
                    std::thread::sleep(std::time::Duration::from_millis(150));
                }
            }
        }
        if dir.exists() {
            return Err(match last_err {
                Some(e) => format!("Failed to remove {}: {e}", dir.display()),
                None => format!("Failed to remove {}", dir.display()),
            });
        }
    }

    unsafe {
        SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None);
    }

    Ok("Carrio has been cleanly uninstalled.".to_string())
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
    fn refresh_install_status(&mut self) {
        self.installed = installed_exe_path().is_some();
        self.installed_ver = if self.installed {
            read_installed_version()
        } else {
            None
        };
    }

    fn hit_test(&self, w: i32, h: i32, x: i32, y: i32) -> Option<HitZone> {
        if self.busy {
            return None;
        }
        let layout = compute_layout(self.dpi, w, h);
        let mut zones = [
            (HitZone::CheckAutostart, layout.chk_auto, true),
            (HitZone::CheckLaunch, layout.chk_launch, true),
            (HitZone::BtnPrimary, layout.btn_primary, true),
            (
                HitZone::BtnUninstall,
                layout.btn_uninst,
                self.installed && !self.done_close,
            ),
        ];
        for (zone, rc, enabled) in zones.iter_mut() {
            if *enabled && x >= rc.left && x <= rc.right && y >= rc.top && y <= rc.bottom {
                return Some(*zone);
            }
        }
        None
    }
}

fn spawn_action(hwnd: HWND, uninstall: bool, autostart: bool, launch_after: bool) {
    let hwnd_raw = hwnd.0 as usize;
    std::thread::spawn(move || {
        let res = if uninstall {
            perform_uninstall()
        } else {
            perform_install(autostart, launch_after)
        };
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

fn draw_checkbox(
    hdc: windows::Win32::Graphics::Gdi::HDC,
    state: &SetupState,
    rc: RECT,
    checked: bool,
    hovered: bool,
    label: &str,
) {
    unsafe {
        let box_sz = scale_px(18, state.dpi);
        let bx = rc.left;
        let by = rc.top + (rc.bottom - rc.top - box_sz) / 2;

        let fill_col = if checked {
            COL_PRIMARY
        } else if hovered {
            COL_SECONDARY_HOVER
        } else {
            COL_BG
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
        let r = scale_px(5, state.dpi) * 2;
        let _ = RoundRect(hdc, bx, by, bx + box_sz, by + box_sz, r, r);
        SelectObject(hdc, old_b);
        SelectObject(hdc, old_p);
        let _ = DeleteObject(br);
        let _ = DeleteObject(pen);

        if checked {
            let tick_w = scale_px(2, state.dpi).max(2) as u32;
            let lb = LOGBRUSH {
                lbStyle: BS_SOLID,
                lbColor: COL_TEXT,
                lbHatch: 0,
            };
            let tick_pen = ExtCreatePen(
                PS_GEOMETRIC | PS_SOLID | PS_ENDCAP_ROUND | PS_JOIN_ROUND,
                tick_w,
                &lb,
                None,
            );
            let old_tp = SelectObject(hdc, tick_pen);
            let pts = [
                POINT {
                    x: bx + scale_px(4, state.dpi),
                    y: by + scale_px(9, state.dpi),
                },
                POINT {
                    x: bx + scale_px(8, state.dpi),
                    y: by + scale_px(13, state.dpi),
                },
                POINT {
                    x: bx + scale_px(14, state.dpi),
                    y: by + scale_px(5, state.dpi),
                },
            ];
            let _ = Polyline(hdc, &pts);
            SelectObject(hdc, old_tp);
            let _ = DeleteObject(tick_pen);
        }

        SelectObject(hdc, state.fonts.body);
        SetTextColor(hdc, COL_TEXT);
        let mut lbl_rc = RECT {
            left: bx + box_sz + scale_px(12, state.dpi),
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
        let r = scale_px(8, state.dpi) * 2;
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

        let layout = compute_layout(state.dpi, w, h);
        let icon_sz = layout.icon.right - layout.icon.left;
        let _ = DrawIconEx(
            mem_dc,
            layout.icon.left,
            layout.icon.top,
            state.icon_48,
            icon_sz,
            icon_sz,
            0,
            None,
            DI_NORMAL,
        );

        SetBkMode(mem_dc, TRANSPARENT);
        let old_font = SelectObject(mem_dc, state.fonts.title);
        SetTextColor(mem_dc, COL_TEXT);
        let mut t_rc = layout.title;
        let mut title_u16: Vec<u16> = "Carrio Setup".encode_utf16().collect();
        DrawTextW(mem_dc, &mut title_u16, &mut t_rc, DT_LEFT | DT_VCENTER | DT_SINGLELINE);

        SelectObject(mem_dc, state.fonts.subtitle);
        SetTextColor(mem_dc, COL_SUBTEXT);
        let sub_text = match (&state.installed, &state.installed_ver) {
            (true, Some(v)) => format!("v{APP_VERSION}  •  Installed: v{v} (LocalAppData)"),
            (true, None) => format!("v{APP_VERSION}  •  Currently installed on this PC"),
            (false, _) => format!("v{APP_VERSION}  •  Ultra-lightweight Windows launcher"),
        };
        let mut sub_rc = layout.subtitle;
        let mut sub_u16: Vec<u16> = sub_text.encode_utf16().collect();
        DrawTextW(
            mem_dc,
            &mut sub_u16,
            &mut sub_rc,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
        );

        let div_br = CreateSolidBrush(COL_BORDER);
        FillRect(mem_dc, &layout.divider, div_br);
        let _ = DeleteObject(div_br);

        // Options card
        let card_br = CreateSolidBrush(COL_CARD);
        let card_pen = CreatePen(PS_SOLID, 1, COL_BORDER);
        let old_cb = SelectObject(mem_dc, card_br);
        let old_cp = SelectObject(mem_dc, card_pen);
        let card_r = scale_px(8, state.dpi) * 2;
        let _ = RoundRect(
            mem_dc,
            layout.card.left,
            layout.card.top,
            layout.card.right,
            layout.card.bottom,
            card_r,
            card_r,
        );
        SelectObject(mem_dc, old_cb);
        SelectObject(mem_dc, old_cp);
        let _ = DeleteObject(card_br);
        let _ = DeleteObject(card_pen);

        draw_checkbox(
            mem_dc,
            state,
            layout.chk_auto,
            state.autostart,
            state.hovered == Some(HitZone::CheckAutostart),
            "Start Carrio automatically with Windows",
        );
        draw_checkbox(
            mem_dc,
            state,
            layout.chk_launch,
            state.launch_after,
            state.hovered == Some(HitZone::CheckLaunch),
            "Launch Carrio immediately after setup",
        );

        // Status text (supports wrapping cleanly within 2 lines)
        SelectObject(mem_dc, state.fonts.subtitle);
        SetTextColor(mem_dc, state.status_color);
        let mut st_rc = layout.status;
        let mut st_u16: Vec<u16> = state.status_text.encode_utf16().collect();
        DrawTextW(
            mem_dc,
            &mut st_u16,
            &mut st_rc,
            DT_LEFT | DT_WORDBREAK | DT_END_ELLIPSIS,
        );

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
        draw_button(mem_dc, state, layout.btn_primary, primary_fill, primary_fill, primary_label);

        if state.installed && !state.done_close {
            let sec_fill = if state.hovered == Some(HitZone::BtnUninstall) && !state.busy {
                COL_SECONDARY_HOVER
            } else {
                COL_SECONDARY
            };
            draw_button(mem_dc, state, layout.btn_uninst, sec_fill, COL_BORDER, "Uninstall");
        }

        SelectObject(mem_dc, old_font);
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
    state.hovered = None;
    state.status_text = "Installing Carrio and configuring startup...".to_string();
    state.status_color = COL_SUBTEXT;
    unsafe {
        let _ = InvalidateRect(hwnd, None, false);
    }
    spawn_action(hwnd, false, state.autostart, state.launch_after);
}

fn adjust_window_size_for_dpi(dpi: u32) -> (i32, i32) {
    let mut wr = RECT {
        left: 0,
        top: 0,
        right: scale_px(BASE_W, dpi),
        bottom: scale_px(BASE_H, dpi),
    };
    unsafe {
        if AdjustWindowRectExForDpi(&mut wr, WINDOW_STYLE, false, WINDOW_EX_STYLE, dpi).is_err() {
            let _ = AdjustWindowRectEx(&mut wr, WINDOW_STYLE, false, WINDOW_EX_STYLE);
        }
    }
    (wr.right - wr.left, wr.bottom - wr.top)
}

unsafe fn enable_dark_title_bar(hwnd: HWND) {
    let dark: i32 = 1;
    let size = std::mem::size_of::<i32>() as u32;
    if DwmSetWindowAttribute(
        hwnd,
        DWMWINDOWATTRIBUTE(20),
        (&dark as *const i32).cast(),
        size,
    )
    .is_err()
    {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWINDOWATTRIBUTE(19),
            (&dark as *const i32).cast(),
            size,
        );
    }
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if msg == WM_CREATE {
        let dpi = {
            let d = GetDpiForWindow(hwnd);
            if d == 0 { 96 } else { d }
        };
        let installed = installed_exe_path().is_some();
        let autostart = if installed {
            is_autostart_enabled()
        } else {
            true
        };
        let mut state = Box::new(SetupState {
            dpi,
            fonts: CachedFonts::create(dpi),
            icon_48: load_large_icon(scale_px(48, dpi)),
            autostart,
            launch_after: true,
            installed,
            installed_ver: None,
            busy: false,
            done_close: false,
            status_text: "Installs per-user (no Administrator needed) with auto-updates."
                .to_string(),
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
                state.icon_48 = load_large_icon(scale_px(48, new_dpi));
                let suggested = *(lparam.0 as *const RECT);
                let (new_w, new_h) = adjust_window_size_for_dpi(new_dpi);
                let _ = SetWindowPos(
                    hwnd,
                    HWND::default(),
                    suggested.left,
                    suggested.top,
                    new_w,
                    new_h,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }

        WM_SETCURSOR => {
            if (lparam.0 & 0xFFFF) as u32 == HTCLIENT {
                let cursor_id = if state.hovered.is_some() {
                    IDC_HAND
                } else {
                    IDC_ARROW
                };
                if let Ok(cur) = LoadCursorW(None, cursor_id) {
                    let _ = SetCursor(cur);
                }
                return LRESULT(1);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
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
                    state.hovered = None;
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

        WM_CLOSE => {
            if state.busy {
                return LRESULT(0);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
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

        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let hmon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);

        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let work_rc = if GetMonitorInfoW(hmon, &mut mi).as_bool() {
            mi.rcWork
        } else {
            RECT {
                left: 0,
                top: 0,
                right: GetSystemMetrics(SM_CXSCREEN),
                bottom: GetSystemMetrics(SM_CYSCREEN),
            }
        };

        let mut dpi_x = 0u32;
        let mut dpi_y = 0u32;
        let initial_dpi = if GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y).is_ok()
            && dpi_x > 0
        {
            dpi_x
        } else {
            let sys = GetDpiForSystem();
            if sys > 0 { sys } else { 96 }
        };

        let (win_w, win_h) = adjust_window_size_for_dpi(initial_dpi);
        let x = work_rc.left + ((work_rc.right - work_rc.left) - win_w) / 2;
        let y = work_rc.top + ((work_rc.bottom - work_rc.top) - win_h) / 2;

        let Ok(hwnd) = CreateWindowExW(
            WINDOW_EX_STYLE,
            class_name,
            w!("Carrio Setup"),
            WINDOW_STYLE,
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

        enable_dark_title_bar(hwnd);

        let actual_dpi = GetDpiForWindow(hwnd);
        if actual_dpi > 0 && actual_dpi != initial_dpi {
            let (adj_w, adj_h) = adjust_window_size_for_dpi(actual_dpi);
            let actual_mon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
            let mut ami = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            let aw = if GetMonitorInfoW(actual_mon, &mut ami).as_bool() {
                ami.rcWork
            } else {
                work_rc
            };
            let ax = aw.left + ((aw.right - aw.left) - adj_w) / 2;
            let ay = aw.top + ((aw.bottom - aw.top) - adj_h) / 2;
            let _ = SetWindowPos(
                hwnd,
                HWND::default(),
                ax,
                ay,
                adj_w,
                adj_h,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }

        let _ = ShowWindow(hwnd, SW_SHOW);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rects_overlap(a: RECT, b: RECT) -> bool {
        a.left < b.right && a.right > b.left && a.top < b.bottom && a.bottom > b.top
    }

    fn rect_inside(r: RECT, w: i32, h: i32) -> bool {
        r.left >= 0 && r.top >= 0 && r.right <= w && r.bottom <= h && r.left < r.right && r.top < r.bottom
    }

    #[test]
    fn layout_has_no_overlaps_or_clipping_across_dpis() {
        for dpi in [96u32, 120, 144, 168, 192] {
            let cw = scale_px(BASE_W, dpi);
            let ch = scale_px(BASE_H, dpi);
            let l = compute_layout(dpi, cw, ch);

            for (name, r) in [
                ("icon", l.icon),
                ("title", l.title),
                ("subtitle", l.subtitle),
                ("divider", l.divider),
                ("card", l.card),
                ("chk_auto", l.chk_auto),
                ("chk_launch", l.chk_launch),
                ("status", l.status),
                ("btn_uninst", l.btn_uninst),
                ("btn_primary", l.btn_primary),
            ] {
                assert!(rect_inside(r, cw, ch), "{name} out of bounds at {dpi} DPI: {r:?} in {cw}x{ch}");
            }

            let disjoint = [
                ("chk_auto", l.chk_auto),
                ("chk_launch", l.chk_launch),
                ("status", l.status),
                ("btn_uninst", l.btn_uninst),
                ("btn_primary", l.btn_primary),
            ];
            for i in 0..disjoint.len() {
                for j in (i + 1)..disjoint.len() {
                    assert!(
                        !rects_overlap(disjoint[i].1, disjoint[j].1),
                        "{} overlaps {} at {dpi} DPI",
                        disjoint[i].0,
                        disjoint[j].0
                    );
                }
            }
        }
    }
}
