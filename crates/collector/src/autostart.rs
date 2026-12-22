//! Автозапуск через HKCU\Software\Microsoft\Windows\CurrentVersion\Run, без прав адміністратора.
//!
//! Джерело правди — `autostart` у settings.json (за замовчуванням увімкнено, тож
//! автозапуск з'являється під час першого запуску). Збирач звіряє реєстр з ним під
//! час старту й після зміни налаштувань.

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::{
    RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ,
};

const KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const NAME: PCWSTR = w!("BibliotekaChasu");

fn command() -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    Some(format!("\"{}\"", exe.display()))
}

/// Записаний у реєстрі рядок запуску, якщо він є.
fn current() -> Option<String> {
    let mut size = 0u32;
    unsafe {
        if RegGetValueW(HKEY_CURRENT_USER, KEY, NAME, RRF_RT_REG_SZ, None, None, Some(&mut size)) != ERROR_SUCCESS {
            return None;
        }
        let mut buf = vec![0u16; (size as usize).div_ceil(2) + 1];
        let mut size = (buf.len() * 2) as u32;
        if RegGetValueW(HKEY_CURRENT_USER, KEY, NAME, RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr() as *mut _), Some(&mut size))
            != ERROR_SUCCESS
        {
            return None;
        }
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        Some(String::from_utf16_lossy(&buf[..len]))
    }
}

/// Шлях до exe з рядка запуску (у лапках або без).
fn exe_of(cmd: &str) -> &str {
    let cmd = cmd.trim();
    match cmd.strip_prefix('"') {
        Some(rest) => rest.split('"').next().unwrap_or(rest),
        None => cmd.split(' ').next().unwrap_or(cmd),
    }
}

fn set(enabled: bool) -> bool {
    unsafe {
        if enabled {
            let Some(cmd) = command() else { return false };
            let w = crate::win::wide(&cmd);
            RegSetKeyValueW(HKEY_CURRENT_USER, KEY, NAME, REG_SZ.0, Some(w.as_ptr() as *const _), (w.len() * 2) as u32)
                == ERROR_SUCCESS
        } else {
            RegDeleteKeyValueW(HKEY_CURRENT_USER, KEY, NAME) == ERROR_SUCCESS
        }
    }
}

/// Привести реєстр у відповідність до налаштування. Наявний запис на інший
/// існуючий exe не чіпаємо (наприклад, встановлена копія, а запущено робочу).
/// Повертає опис зміни для журналу.
pub fn sync(want: bool) -> Option<&'static str> {
    match (want, current()) {
        (true, None) => Some(if set(true) {
            "автозапуск увімкнено"
        } else {
            "не вдалося увімкнути автозапуск"
        }),
        (true, Some(cmd)) if !std::path::Path::new(exe_of(&cmd)).exists() => Some(if set(true) {
            "автозапуск вів на неіснуючий файл — виправлено"
        } else {
            "не вдалося виправити автозапуск"
        }),
        (false, Some(_)) => Some(if set(false) {
            "автозапуск вимкнено"
        } else {
            "не вдалося вимкнути автозапуск"
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::exe_of;

    #[test]
    fn parses_run_command() {
        assert_eq!(exe_of("\"C:\\Program Files\\X\\collector.exe\""), "C:\\Program Files\\X\\collector.exe");
        assert_eq!(exe_of("\"C:\\A B\\c.exe\" --flag"), "C:\\A B\\c.exe");
        assert_eq!(exe_of("C:\\x\\c.exe --flag"), "C:\\x\\c.exe");
    }
}
