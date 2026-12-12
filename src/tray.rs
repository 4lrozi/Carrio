use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{ERROR_SUCCESS, HINSTANCE, HWND, LPARAM, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY,
    HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_SZ,
};
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, GetCursorPos, GetSystemMetrics, LoadIconW,
    LoadImageW, PostMessageW, SetForegroundWindow, TrackPopupMenu, HICON, IDI_APPLICATION,
    IMAGE_ICON, LR_DEFAULTCOLOR, LR_SHARED, MF_CHECKED, MF_SEPARATOR, MF_STRING, MF_UNCHECKED,
    SM_CXICON, SM_CXSMICON, SM_CYICON, SM_CYSMICON, TPM_BOTTOMALIGN, TPM_RIGHTBUTTON, WM_APP,
    WM_NULL,
};

pub const WM_TRAYICON: u32 = WM_APP + 1;
pub const ID_MENU_OPEN: usize = 1001;
pub const ID_MENU_REINDEX: usize = 1002;
pub const ID_MENU_AUTOSTART: usize = 1003;
pub const ID_MENU_EXIT: usize = 1004;
pub const ID_MENU_FOLDERS: usize = 1005;
pub const ID_MENU_UPDATE: usize = 1006;

const TRAY_ICON_ID: u32 = 1;
const RUN_SUBKEY: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
const RUN_VALUE: PCWSTR = w!("Carrio");

fn build_nid(hwnd: HWND) -> NOTIFYICONDATAW {
    let mut nid = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: TRAY_ICON_ID,
        ..Default::default()
    };

    let tip: Vec<u16> = "Carrio (Alt+Space)".encode_utf16().collect();
    let len = tip.len().min(nid.szTip.len() - 1);
    nid.szTip[..len].copy_from_slice(&tip[..len]);
    nid
}

pub fn load_app_icon(small: bool) -> HICON {
    unsafe {
        let hinst: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
        let (cx, cy) = if small {
            (GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON))
        } else {
            (GetSystemMetrics(SM_CXICON), GetSystemMetrics(SM_CYICON))
        };
        if let Ok(handle) = LoadImageW(
            hinst,
            PCWSTR(1 as *const u16),
            IMAGE_ICON,
            cx,
            cy,
            LR_DEFAULTCOLOR | LR_SHARED,
        ) {
            if !handle.0.is_null() {
                return HICON(handle.0);
            }
        }
        LoadIconW(None, IDI_APPLICATION).unwrap_or_default()
    }
}

pub fn add_tray_icon(hwnd: HWND) {
    let mut nid = build_nid(hwnd);
    nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    nid.uCallbackMessage = WM_TRAYICON;
    nid.hIcon = load_app_icon(true);

    unsafe {
        let _ = Shell_NotifyIconW(NIM_ADD, &nid);
    }
}

pub fn remove_tray_icon(hwnd: HWND) {
    let nid = build_nid(hwnd);
    unsafe {
        let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
    }
}

pub fn show_context_menu(hwnd: HWND) {
    unsafe {
        let Ok(hmenu) = CreatePopupMenu() else {
            return;
        };

        let _ = AppendMenuW(
            hmenu,
            MF_STRING,
            ID_MENU_OPEN,
            w!("Open (Alt + Space)"),
        );
        let _ = AppendMenuW(hmenu, MF_STRING, ID_MENU_REINDEX, w!("Re-index Apps & Files"));
        let _ = AppendMenuW(
            hmenu,
            MF_STRING,
            ID_MENU_FOLDERS,
            w!("Custom Folders (folders.txt)"),
        );
        let _ = AppendMenuW(hmenu, MF_STRING, ID_MENU_UPDATE, w!("Check for Updates"));

        let autostart_flag = if is_autostart_enabled() {
            MF_STRING | MF_CHECKED
        } else {
            MF_STRING | MF_UNCHECKED
        };
        let _ = AppendMenuW(
            hmenu,
            autostart_flag,
            ID_MENU_AUTOSTART,
            w!("Start with Windows"),
        );
        let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(hmenu, MF_STRING, ID_MENU_EXIT, w!("Exit"));

        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let _ = SetForegroundWindow(hwnd);
        let _ = TrackPopupMenu(
            hmenu,
            TPM_RIGHTBUTTON | TPM_BOTTOMALIGN,
            pt.x,
            pt.y,
            0,
            hwnd,
            None,
        );
        let _ = PostMessageW(hwnd, WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(hmenu);
    }
}

pub fn is_autostart_enabled() -> bool {
    let mut hkey = HKEY::default();
    let status = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, RUN_SUBKEY, 0, KEY_READ, &mut hkey) };
    if status != ERROR_SUCCESS {
        return false;
    }

    let exists = unsafe {
        RegQueryValueExW(hkey, RUN_VALUE, None, None, None, None) == ERROR_SUCCESS
    };
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    exists
}

pub fn toggle_autostart() -> bool {
    let currently_enabled = is_autostart_enabled();
    let mut hkey = HKEY::default();
    let status = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, RUN_SUBKEY, 0, KEY_WRITE, &mut hkey) };
    if status != ERROR_SUCCESS {
        return currently_enabled;
    }

    let new_state = if currently_enabled {
        let _ = unsafe { RegDeleteValueW(hkey, RUN_VALUE) };
        false
    } else if let Ok(exe_path) = std::env::current_exe() {
        let cmd = format!("\"{}\"", exe_path.display());
        let utf16: Vec<u16> = cmd.encode_utf16().chain(std::iter::once(0)).collect();
        let bytes = unsafe {
            std::slice::from_raw_parts(utf16.as_ptr() as *const u8, utf16.len() * 2)
        };
        unsafe { RegSetValueExW(hkey, RUN_VALUE, 0, REG_SZ, Some(bytes)) == ERROR_SUCCESS }
    } else {
        false
    };

    unsafe {
        let _ = RegCloseKey(hkey);
    }
    new_state
}
