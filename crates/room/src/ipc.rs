//! Команди збирачу через WM_COPYDATA. Лише в межах цього сеансу Windows, без мережі.

use windows::core::w;
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, SendMessageTimeoutW, SMTO_ABORTIFHUNG, SMTO_BLOCK, WM_COPYDATA};

/// Має збігатися з `app::IPC_MAGIC` у збирачі («BCH1»).
const IPC_MAGIC: usize = 0x4243_4831;

pub fn collector_running() -> bool {
    unsafe { FindWindowW(w!("BibliotekaChasuMain"), None).is_ok_and(|h| !h.is_invalid()) }
}

pub fn send(cmd: &str) -> Result<(), String> {
    unsafe {
        let h = FindWindowW(w!("BibliotekaChasuMain"), None)
            .ok()
            .filter(|h| !h.is_invalid())
            .ok_or("Збирач не запущено. Запустіть «Бібліотеку часу» з меню «Пуск».")?;
        let cds = COPYDATASTRUCT { dwData: IPC_MAGIC, cbData: cmd.len() as u32, lpData: cmd.as_ptr() as *mut _ };
        let mut res = 0usize;
        let r = SendMessageTimeoutW(
            h,
            WM_COPYDATA,
            WPARAM(0),
            LPARAM(&cds as *const COPYDATASTRUCT as isize),
            SMTO_ABORTIFHUNG | SMTO_BLOCK,
            3000,
            Some(&mut res),
        );
        if r.0 == 0 {
            Err("Збирач не відповідає.".into())
        } else if res == 1 {
            Ok(())
        } else {
            Err("Збирач не виконав команду.".into())
        }
    }
}
