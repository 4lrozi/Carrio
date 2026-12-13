#![cfg_attr(not(test), windows_subsystem = "windows")]

mod calc;
mod clipboard;
mod commands;
mod fuzzy;
mod icons;
mod index;
mod install;
mod setup_core;
mod tray;
mod updater;
mod window;

use install::CliAction;
use windows::core::w;
use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};

fn main() {
    match install::parse_args(std::env::args().skip(1)) {
        CliAction::Install {
            quiet,
            launch,
            autostart,
        } => {
            if let Err(err) = install::install(quiet, launch, autostart) {
                if !quiet {
                    install::show_message("Carrio Install Error", &err, true);
                }
                std::process::exit(1);
            }
            return;
        }
        CliAction::Uninstall { quiet } => {
            if let Err(err) = install::uninstall(quiet) {
                if !quiet {
                    install::show_message("Carrio Uninstall Error", &err, true);
                }
                std::process::exit(1);
            }
            return;
        }
        CliAction::Run => {}
    }

    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);

        let Ok(mutex) = CreateMutexW(None, false, w!("Local\\CarrioSingleInstanceMutex"))
        else {
            return;
        };

        if GetLastError() == ERROR_ALREADY_EXISTS {
            let _ = CloseHandle(mutex);
            return;
        }

        window::run();
        let _ = CloseHandle(mutex);
    }
}
