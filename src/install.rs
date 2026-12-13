use std::path::Path;

use windows::core::PCWSTR;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{
    MessageBoxW, MB_ICONERROR, MB_ICONINFORMATION, MB_OK, SW_HIDE,
};

use crate::index;
use crate::setup_core;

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

pub fn show_message(title: &str, body: &str, is_error: bool) {
    let title_w = setup_core::to_u16_null(title);
    let body_w = setup_core::to_u16_null(body);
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

fn same_path(a: &Path, b: &Path) -> bool {
    a.to_string_lossy()
        .eq_ignore_ascii_case(&b.to_string_lossy())
}

pub fn install(quiet: bool, launch: bool, autostart: bool) -> Result<(), String> {
    let dir = setup_core::install_dir()?;
    let target_exe = dir.join("carrio.exe");
    let lnk_path = setup_core::start_menu_shortcut_path()?;
    let current_exe =
        std::env::current_exe().map_err(|e| format!("Failed to locate current exe: {e}"))?;

    setup_core::stop_running_instance();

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

    setup_core::create_shortcut(&lnk_path, &target_exe, &dir)?;
    if autostart {
        setup_core::set_startup_entry(&target_exe)?;
    } else {
        setup_core::remove_startup_entry();
    }
    setup_core::set_uninstall_entry(&dir, &target_exe, env!("CARGO_PKG_VERSION"))?;
    setup_core::notify_shell_assoc_changed();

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
    let dir = setup_core::install_dir()?;
    let lnk_path = setup_core::start_menu_shortcut_path()?;
    let current_exe =
        std::env::current_exe().map_err(|e| format!("Failed to locate current exe: {e}"))?;

    setup_core::stop_running_instance();
    setup_core::remove_startup_entry();
    setup_core::remove_uninstall_entry();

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
            setup_core::remove_dir_with_retries(&dir, 10)?;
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
