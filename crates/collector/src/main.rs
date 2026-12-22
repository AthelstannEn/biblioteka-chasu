#![windows_subsystem = "windows"]
//! collector.exe — збирач «Бібліотеки часу». Працює у треї, без вікна.

mod app;
mod autostart;
mod gfx;
mod log;
mod paths;
mod procinfo;
mod rawinput;
mod svgpath;
mod tray;
mod widget;
mod win;

use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, PostMessageW};

fn main() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let paths = paths::Paths::resolve();
    log::init(paths.log.clone());

    let Some(_instance) = win::single_instance("Local\\BibliotekaChasu.Collector") else {
        // Уже працює: попросити показати віджет.
        unsafe {
            if let Ok(h) = FindWindowW(windows::core::w!("BibliotekaChasuMain"), None) {
                let _ = PostMessageW(h, app::WM_SHOW_WIDGET, WPARAM(0), LPARAM(0));
            }
        }
        return;
    };

    std::panic::set_hook(Box::new(|info| {
        log::write(&format!("паніка: {info}"));
    }));

    if let Err(e) = app::run(paths) {
        log::write(&format!("помилка запуску: {e}"));
    }
}
