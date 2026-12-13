#![allow(dead_code)]

use std::path::{Path, PathBuf};

use windows::core::{w, Interface, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, ERROR_SUCCESS, LPARAM, WAIT_OBJECT_0, WPARAM};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, IPersistFile, CLSCTX_INPROC_SERVER,
    COINIT_APARTMENTTHREADED,
};
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteTreeW, RegDeleteValueW, RegOpenKeyExW,
    RegQueryValueExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_DWORD,
    REG_OPTION_NON_VOLATILE, REG_SZ,
};
use windows::Win32::System::Threading::{
    OpenProcess, TerminateProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
};
use windows::Win32::UI::Shell::{
    IShellLinkW, SHChangeNotify, ShellLink, SHCNE_ASSOCCHANGED, SHCNF_IDLIST,
};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, GetWindowThreadProcessId, PostMessageW, WM_CLOSE,
};

pub const RUN_SUBKEY: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
pub const RUN_VALUE: PCWSTR = w!("Carrio");
pub const UNINSTALL_SUBKEY: PCWSTR =
    w!(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Carrio");

pub fn to_u16_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn install_dir() -> Result<PathBuf, String> {
    let local = std::env::var("LOCALAPPDATA")
        .map_err(|_| "LOCALAPPDATA environment variable is not set".to_string())?;
    Ok(PathBuf::from(local).join("Programs").join("Carrio"))
}

pub fn start_menu_shortcut_path() -> Result<PathBuf, String> {
    let appdata = std::env::var("APPDATA")
        .map_err(|_| "APPDATA environment variable is not set".to_string())?;
    Ok(PathBuf::from(appdata)
        .join("Microsoft")
        .join("Windows")
        .join("Start Menu")
        .join("Programs")
        .join("Carrio.lnk"))
}

pub fn installed_exe_path() -> Option<PathBuf> {
    let local = std::env::var("LOCALAPPDATA").ok()?;
    let p = PathBuf::from(local).join("Programs").join("Carrio").join("carrio.exe");
    if p.is_file() {
        Some(p)
    } else {
        None
    }
}

pub fn read_reg_sz(subkey: PCWSTR, value_name: PCWSTR) -> Option<String> {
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

pub fn read_installed_version() -> Option<String> {
    read_reg_sz(UNINSTALL_SUBKEY, w!("DisplayVersion"))
}

pub fn is_autostart_enabled() -> bool {
    read_reg_sz(RUN_SUBKEY, RUN_VALUE).is_some()
}

pub fn set_reg_sz(hkey: HKEY, name: PCWSTR, value: &str) -> Result<(), String> {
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

pub fn set_reg_dword(hkey: HKEY, name: PCWSTR, value: u32) -> Result<(), String> {
    let bytes = value.to_le_bytes();
    let status = unsafe { RegSetValueExW(hkey, name, 0, REG_DWORD, Some(&bytes)) };
    if status == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(format!("Registry DWORD write failed (code {})", status.0))
    }
}

pub fn set_startup_entry(exe_path: &Path) -> Result<(), String> {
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

pub fn remove_startup_entry() {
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

pub fn set_uninstall_entry(dir: &Path, exe_path: &Path, version: &str) -> Result<(), String> {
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
        set_reg_sz(hkey, w!("DisplayVersion"), version)?;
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

pub fn remove_uninstall_entry() {
    unsafe {
        let _ = RegDeleteTreeW(HKEY_CURRENT_USER, UNINSTALL_SUBKEY);
    }
}

pub fn create_shortcut(lnk_path: &Path, target_exe: &Path, workdir: &Path) -> Result<(), String> {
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

pub fn stop_running_instance() {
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

pub fn notify_shell_assoc_changed() {
    unsafe {
        SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None);
    }
}

pub fn remove_dir_with_retries(dir: &Path, attempts: usize) -> Result<(), String> {
    if !dir.exists() {
        return Ok(());
    }
    let mut last_err = None;
    for _ in 0..attempts {
        if !dir.exists() {
            return Ok(());
        }
        match std::fs::remove_dir_all(dir) {
            Ok(()) => return Ok(()),
            Err(e) => {
                last_err = Some(e);
                std::thread::sleep(std::time::Duration::from_millis(150));
            }
        }
    }
    if dir.exists() {
        Err(match last_err {
            Some(e) => format!("Failed to remove {}: {e}", dir.display()),
            None => format!("Failed to remove {}", dir.display()),
        })
    } else {
        Ok(())
    }
}
