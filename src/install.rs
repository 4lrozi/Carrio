use std::path::{Path, PathBuf};

use windows::core::{w, Interface, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, ERROR_SUCCESS, HWND, LPARAM, WAIT_OBJECT_0, WPARAM};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, IPersistFile, CLSCTX_INPROC_SERVER,
    COINIT_APARTMENTTHREADED,
};
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteTreeW, RegDeleteValueW, RegOpenKeyExW, RegSetValueExW,
    HKEY, HKEY_CURRENT_USER, KEY_WRITE, REG_DWORD, REG_OPTION_NON_VOLATILE, REG_SZ,
};
use windows::Win32::System::Threading::{
    OpenProcess, TerminateProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
};
use windows::Win32::UI::Shell::{
    IShellLinkW, SHChangeNotify, ShellLink, SHCNE_ASSOCCHANGED, SHCNF_IDLIST,
};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, GetWindowThreadProcessId, MessageBoxW, PostMessageW, MB_ICONERROR,
    MB_ICONINFORMATION, MB_OK, SW_HIDE, WM_CLOSE,
};

use crate::index;

const RUN_SUBKEY: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
const RUN_VALUE: PCWSTR = w!("Carrio");
const UNINSTALL_SUBKEY: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Carrio");

#[derive(Debug, Clone, PartialEq)]
pub enum CliAction {
    Run,
    Install {
        quiet: bool,
        launch: bool,
        autostart: bool,
    },
    Uninstall {
        quiet: bool,
    },
}

pub fn parse_args<I, S>(args: I) -> CliAction
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut mode: Option<bool> = None; // Some(true) = install, Some(false) = uninstall
    let mut quiet = false;
    let mut launch = true;
    let mut autostart = true;

    for raw in args {
        let arg = raw.as_ref().trim().to_ascii_lowercase();
        match arg.as_str() {
            "--install" | "/install" | "--update" | "/update" => mode = Some(true),
            "--uninstall" | "/uninstall" => mode = Some(false),
            "--quiet" | "-q" | "/q" => quiet = true,
            "--no-launch" => launch = false,
            "--no-autostart" => autostart = false,
            _ => {}
        }
    }

    match mode {
        Some(true) => CliAction::Install {
            quiet,
            launch,
            autostart,
        },
        Some(false) => CliAction::Uninstall { quiet },
        None => CliAction::Run,
    }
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

fn to_u16_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn show_message(title: &str, body: &str, is_error: bool) {
    let title_w = to_u16_null(title);
    let body_w = to_u16_null(body);
    let style = MB_OK
        | if is_error {
            MB_ICONERROR
        } else {
            MB_ICONINFORMATION
        };
    unsafe {
        let _ = MessageBoxW(
            HWND::default(),
            PCWSTR(body_w.as_ptr()),
            PCWSTR(title_w.as_ptr()),
            style,
        );
    }
}

fn stop_running_instance() {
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

fn same_path(a: &Path, b: &Path) -> bool {
    a.to_string_lossy()
        .eq_ignore_ascii_case(&b.to_string_lossy())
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

fn set_uninstall_entry(install_dir: &Path, exe_path: &Path) -> Result<(), String> {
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
    let dir_str = install_dir.to_string_lossy();
    let res = (|| {
        set_reg_sz(hkey, w!("DisplayName"), "Carrio")?;
        set_reg_sz(hkey, w!("DisplayVersion"), env!("CARGO_PKG_VERSION"))?;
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

pub fn install(quiet: bool, launch: bool, autostart: bool) -> Result<(), String> {
    let dir = install_dir()?;
    let target_exe = dir.join("carrio.exe");
    let lnk_path = start_menu_shortcut_path()?;
    let current_exe =
        std::env::current_exe().map_err(|e| format!("Failed to locate current exe: {e}"))?;

    stop_running_instance();

    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("Failed to create {}: {e}", dir.display()))?;

    if !same_path(&current_exe, &target_exe) {
        let mut last_err = None;
        for _ in 0..5 {
            match std::fs::copy(&current_exe, &target_exe) {
                Ok(_) => {
                    last_err = None;
                    break;
                }
                Err(e) => {
                    last_err = Some(e);
                    std::thread::sleep(std::time::Duration::from_millis(150));
                }
            }
        }
        if let Some(e) = last_err {
            return Err(format!("Failed to copy exe to {}: {e}", target_exe.display()));
        }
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

    if launch && !index::launch_path(&target_exe.to_string_lossy()) {
        return Err(format!("Installed, but failed to launch {}", target_exe.display()));
    }

    if !quiet {
        show_message(
            "Carrio Installed",
            &format!(
                "Carrio was installed to:\n{}\n\n\
                - Start Menu shortcut added\n\
                - Auto-start with Windows enabled\n\
                - Press Alt + Space anytime to open Carrio.",
                target_exe.display()
            ),
            false,
        );
    }

    Ok(())
}

pub fn uninstall(quiet: bool) -> Result<(), String> {
    let dir = install_dir()?;
    let lnk_path = start_menu_shortcut_path()?;
    let current_exe =
        std::env::current_exe().map_err(|e| format!("Failed to locate current exe: {e}"))?;

    stop_running_instance();
    remove_startup_entry();
    remove_uninstall_entry();

    if lnk_path.exists() {
        let _ = std::fs::remove_file(&lnk_path);
    }

    if dir.exists() {
        if current_exe.starts_with(&dir) {
            let args = format!(
                "/C ping 127.0.0.1 -n 2 >nul & rmdir /s /q \"{}\"",
                dir.display()
            );
            let _ = index::shell_open("cmd.exe", Some(&args), None, SW_HIDE);
        } else {
            let mut last_err = None;
            for _ in 0..10 {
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
                if let Some(e) = last_err {
                    return Err(format!("Failed to remove {}: {e}", dir.display()));
                }
                return Err(format!("Failed to remove {}", dir.display()));
            }
        }
    }

    if !quiet {
        show_message(
            "Carrio Uninstalled",
            "Carrio has been removed from your PC and Windows startup.",
            false,
        );
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_cli_flags_case_insensitively() {
        assert_eq!(parse_args::<[&str; 0], &str>([]), CliAction::Run);
        assert_eq!(
            parse_args(["--install"]),
            CliAction::Install {
                quiet: false,
                launch: true,
                autostart: true,
            }
        );
        assert_eq!(
            parse_args(["/INSTALL", "--quiet", "--no-launch", "--no-autostart"]),
            CliAction::Install {
                quiet: true,
                launch: false,
                autostart: false,
            }
        );
        assert_eq!(
            parse_args(["/UnInStAlL", "-q"]),
            CliAction::Uninstall { quiet: true }
        );
        assert_eq!(
            parse_args(["--update", "-q"]),
            CliAction::Install {
                quiet: true,
                launch: true,
                autostart: true,
            }
        );
        assert_eq!(parse_args(["--unknown"]), CliAction::Run);
    }
}
