use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::Path;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct WidgetSettings {
    pub visible: bool,
    /// Згорнутий вигляд 148×40 замість повного 240×120.
    pub collapsed: bool,
    /// Позиція лівого верхнього кута у фізичних пікселях віртуального екрана.
    pub x: Option<i32>,
    pub y: Option<i32>,
    /// Рух кота у віджеті.
    pub cat_motion: CatMotion,
}

impl Default for WidgetSettings {
    fn default() -> Self {
        WidgetSettings { visible: true, collapsed: false, x: None, y: None, cat_motion: CatMotion::Calm }
    }
}

/// Рух кота у віджеті (макет «Анімації кота»).
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum CatMotion {
    /// Як спокійний, і ще перебирає лапами, поки ви друкуєте чи клацаєте.
    Lively,
    /// Дихання, кліпання, хвіст, засинання й пробудження, нагорода за фокус.
    #[default]
    Calm,
    /// Без руху: лише поза за станом запису.
    Still,
}

/// Вигляд кімнати (room.exe). Збирач ці поля лише зберігає.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct RoomSettings {
    /// Полум'я, кіт і бібліотекар рухаються.
    pub motion: bool,
    /// Вечір і день за часом доби (вечір після 18:00 і до 7:00).
    pub auto_mood: bool,
    /// Якщо auto_mood вимкнено: "evening" або "day".
    pub mood: String,
}

impl Default for RoomSettings {
    fn default() -> Self {
        RoomSettings { motion: true, auto_mood: true, mood: "evening".into() }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Settings {
    /// Поріг неактивності, секунди.
    pub idle_threshold_sec: u32,
    /// Як часто писати пакет у БД, секунди (10–30).
    pub flush_interval_sec: u32,
    /// Режим «без заголовків»: false → зберігається лише назва програми.
    pub store_titles: bool,
    pub count_mouse: bool,
    pub count_keys: bool,
    /// Автоочищення: записи старші за стільки днів видаляються.
    pub retention_days: u32,
    pub paused: bool,
    pub paused_since_ms: Option<i64>,
    /// Пауза на час (15 хв, 1 година, до завтра): коли запис продовжиться сам. None — доки не продовжать.
    pub paused_until_ms: Option<i64>,
    /// Запуск разом з Windows (HKCU\…\Run). Вмикається під час першого запуску.
    pub autostart: bool,
    pub widget: WidgetSettings,
    pub room: RoomSettings,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            idle_threshold_sec: 180,
            flush_interval_sec: 15,
            store_titles: true,
            count_mouse: true,
            count_keys: false,
            retention_days: 90,
            paused: false,
            paused_since_ms: None,
            paused_until_ms: None,
            autostart: true,
            widget: WidgetSettings::default(),
            room: RoomSettings::default(),
        }
    }
}

impl Settings {
    pub fn load_or_create(path: &Path) -> (Settings, Option<String>) {
        match std::fs::read_to_string(path) {
            Ok(text) => match serde_json::from_str::<Settings>(&text) {
                Ok(s) => (s.sanitized(), None),
                Err(e) => (Settings::default(), Some(format!("settings.json: {e}"))),
            },
            Err(_) => {
                let s = Settings::default();
                let _ = s.save(path);
                (s, None)
            }
        }
    }

    pub fn sanitized(mut self) -> Settings {
        self.idle_threshold_sec = self.idle_threshold_sec.clamp(30, 3600);
        self.flush_interval_sec = self.flush_interval_sec.clamp(10, 30);
        self.retention_days = self.retention_days.clamp(1, 3650);
        self
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let text = serde_json::to_string_pretty(self).expect("settings serialize");
        write_atomic(path, text.as_bytes())
    }
}

/// Запис через тимчасовий файл і перейменування, щоб аварія не лишила півфайлу.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp");
    {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }
    std::fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_and_partial_json() {
        let s: Settings = serde_json::from_str(r#"{"idle_threshold_sec": 5, "flush_interval_sec": 99}"#).unwrap();
        let s = s.sanitized();
        assert_eq!(s.idle_threshold_sec, 30);
        assert_eq!(s.flush_interval_sec, 30);
        assert!(s.store_titles);
        assert!(!s.count_keys);
        assert_eq!(s.retention_days, 90);
        assert!(s.autostart);
        assert_eq!(s.paused_until_ms, None);
    }
}
