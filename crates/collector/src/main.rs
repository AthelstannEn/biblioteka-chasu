#![windows_subsystem = "windows"]
//! collector.exe — збирач «Бібліотеки часу». Працює у треї, без вікна.

mod app;
mod autostart;
mod catmotion;
mod limits;
mod log;
mod menu;
mod paint;
mod paths;
mod procinfo;
mod rawinput;
mod svgpath;
mod tray;
mod widget;
mod win;

use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, FindWindowW, GetWindowThreadProcessId, PostMessageW};

fn main() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("--export-icons") {
        let dir = args.get(2).map(std::path::PathBuf::from).unwrap_or_else(|| "assets/icons".into());
        let code = if tray::export_icons(&dir).is_ok() { 0 } else { 1 };
        std::process::exit(code);
    }
    if args.get(1).map(String::as_str) == Some("--preview") {
        let dir = args.get(2).map(std::path::PathBuf::from).unwrap_or_else(|| "preview".into());
        let code = match widget::preview(&dir) {
            Ok(()) => 0,
            Err(e) => {
                let _ = std::fs::write(dir.join("preview-error.txt"), format!("{e:?}"));
                1
            }
        };
        std::process::exit(code);
    }
    let paths = paths::Paths::resolve();
    log::init(paths.log.clone());

    let Some(_instance) = win::single_instance("Local\\BibliotekaChasu.Collector") else {
        // Уже працює (наприклад, запуск з ярлика): попросити відкрити меню й дозволити
        // йому взяти фокус — без цього Windows не дасть фоновому процесу показати вікно поверх.
        unsafe {
            if let Ok(h) = FindWindowW(windows::core::w!("BibliotekaChasuMain"), None) {
                let mut pid = 0u32;
                GetWindowThreadProcessId(h, Some(&mut pid));
                let _ = AllowSetForegroundWindow(pid);
                let _ = PostMessageW(h, app::WM_SHOW_WIDGET, WPARAM(0), LPARAM(0));
            }
        }
        return;
    };

    let lim = limits::apply();
    log::write(&format!(
        "межі Windows: CPU ≤ {} %, пам'ять ≤ {} МБ — {}; режим ефективності — {}",
        limits::CPU_CAP_PERCENT,
        limits::MEMORY_CAP_MB,
        if lim.job { "увімкнено" } else { "не вдалося" },
        if lim.eco { "увімкнено" } else { "не вдалося" },
    ));

    std::panic::set_hook(Box::new(|info| {
        log::write(&format!("паніка: {info}"));
    }));

    if let Err(e) = app::run(paths) {
        log::write(&format!("помилка запуску: {e}"));
    }
}
