//! Короткий журнал подій збирача (запуск, помилки). Без заголовків вікон.

use std::io::Write;
use std::path::PathBuf;
use std::sync::OnceLock;

static PATH: OnceLock<PathBuf> = OnceLock::new();

pub fn init(path: PathBuf) {
    // Не даємо журналу рости: понад 1 МБ — переносимо в .old.
    if std::fs::metadata(&path).map(|m| m.len() > 1_000_000).unwrap_or(false) {
        let _ = std::fs::rename(&path, path.with_extension("log.old"));
    }
    let _ = PATH.set(path);
}

pub fn write(msg: &str) {
    let Some(path) = PATH.get() else { return };
    let now = crate::win::now_ms();
    let tz = crate::win::tz_offset_min();
    let day = chas_core::time::local_day(now, tz);
    let line = format!(
        "{} {} {}\n",
        chas_core::time::format_iso(day),
        chas_core::time::fmt_clock(now, tz),
        msg
    );
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = f.write_all(line.as_bytes());
    }
}

#[macro_export]
macro_rules! logf {
    ($($arg:tt)*) => { $crate::log::write(&format!($($arg)*)) };
}
