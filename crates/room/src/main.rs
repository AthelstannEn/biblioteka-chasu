//! room.exe — кімната «Бібліотеки часу».
//!
//! Показує дані збирача: база відкривається лише на читання. Налаштування й правила
//! пишуться в JSON, а пауза, продовження й видалення за період передаються збирачу
//! через WM_COPYDATA. Мережі немає: інтерфейс вбудовано в exe, жодних плагінів Tauri.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[path = "../../collector/src/paths.rs"]
mod paths;

mod data;
mod ipc;
mod save;

use chas_core::db::Db;
use chas_core::rules::Rules;
use chas_core::settings::{CatMotion, RoomSettings, Settings};
use chas_core::time::{format_iso, local_day, parse_date, weekday};
use paths::Paths;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use windows::core::w;
use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::System::Time::{GetTimeZoneInformation, TIME_ZONE_INFORMATION};
use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, SetForegroundWindow, ShowWindow, SW_RESTORE};

const WINDOW_TITLE: &str = "Бібліотека часу — кімната";

fn tz_offset_min() -> i32 {
    let mut tzi = TIME_ZONE_INFORMATION::default();
    let id = unsafe { GetTimeZoneInformation(&mut tzi) };
    let mut bias = tzi.Bias;
    match id {
        1 => bias += tzi.StandardBias,
        2 => bias += tzi.DaylightBias,
        _ => {}
    }
    -bias
}

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

fn open_db(paths: &Paths) -> Result<Db, String> {
    if !paths.db.exists() {
        return Err("База ще не створена: запустіть «Бібліотеку часу», і за кілька хвилин тут з’являться перші книги.".into());
    }
    Db::open_ro(&paths.db).map_err(|e| format!("Не вдалося відкрити базу: {e}"))
}

fn pick_day(date: Option<String>, tz: i32) -> Result<i64, String> {
    match date.as_deref() {
        None | Some("") | Some("today") => Ok(local_day(now_ms(), tz)),
        Some(s) => parse_date(s).ok_or_else(|| format!("Неправильна дата: {s}")),
    }
}

#[tauri::command]
async fn day(date: Option<String>) -> Result<data::DayView, String> {
    let paths = Paths::resolve();
    let tz = tz_offset_min();
    let d = pick_day(date, tz)?;
    let db = open_db(&paths)?;
    let (rules, _) = Rules::load_or_create(&paths.rules);
    data::load_day(&db, &rules, d, tz, now_ms())
}

#[tauri::command]
async fn week(date: Option<String>) -> Result<data::WeekView, String> {
    let paths = Paths::resolve();
    let tz = tz_offset_min();
    let d = pick_day(date, tz)?;
    let db = open_db(&paths)?;
    let (rules, _) = Rules::load_or_create(&paths.rules);
    data::load_week(&db, &rules, d, tz)
}

#[derive(Serialize)]
struct Status {
    version: &'static str,
    running: bool,
    paused: bool,
    paused_since_ms: Option<i64>,
    paused_until_ms: Option<i64>,
    store_titles: bool,
    count_mouse: bool,
    count_keys: bool,
    retention_days: u32,
    autostart: bool,
    room: RoomSettings,
    /// Рух кота у віджеті: lively, calm, still.
    cat_motion: CatMotion,
    db_bytes: u64,
    tz_min: i32,
    now_ms: i64,
}

#[tauri::command]
async fn status() -> Status {
    let paths = Paths::resolve();
    let (s, _) = Settings::load_or_create(&paths.settings);
    Status {
        version: env!("CARGO_PKG_VERSION"),
        running: ipc::collector_running(),
        paused: s.paused,
        paused_since_ms: s.paused_since_ms,
        paused_until_ms: s.paused_until_ms,
        store_titles: s.store_titles,
        count_mouse: s.count_mouse,
        count_keys: s.count_keys,
        retention_days: s.retention_days,
        autostart: s.autostart,
        room: s.room,
        cat_motion: s.widget.cat_motion,
        db_bytes: data::db_size(&paths.db),
        tz_min: tz_offset_min(),
        now_ms: now_ms(),
    }
}

/// Що кімната може змінити в settings.json. Пауза й положення віджета — справа збирача.
#[derive(Deserialize, Default)]
#[serde(default)]
struct SettingsPatch {
    store_titles: Option<bool>,
    count_mouse: Option<bool>,
    count_keys: Option<bool>,
    retention_days: Option<u32>,
    autostart: Option<bool>,
    room: Option<RoomSettings>,
    cat_motion: Option<CatMotion>,
}

#[tauri::command]
async fn save_settings(patch: SettingsPatch) -> Result<(), String> {
    let paths = Paths::resolve();
    let (mut s, err) = Settings::load_or_create(&paths.settings);
    if let Some(e) = err {
        return Err(format!("settings.json пошкоджено, не перезаписую: {e}"));
    }
    if let Some(v) = patch.store_titles {
        s.store_titles = v;
    }
    if let Some(v) = patch.count_mouse {
        s.count_mouse = v;
    }
    if let Some(v) = patch.count_keys {
        s.count_keys = v;
    }
    if let Some(v) = patch.retention_days {
        s.retention_days = v;
    }
    if let Some(v) = patch.autostart {
        s.autostart = v;
    }
    if let Some(mut v) = patch.room {
        if v.mood != "day" {
            v.mood = "evening".into();
        }
        s.room = v;
    }
    if let Some(v) = patch.cat_motion {
        s.widget.cat_motion = v;
    }
    s.sanitized().save(&paths.settings).map_err(|e| e.to_string())?;
    let _ = ipc::send("reload");
    Ok(())
}

#[tauri::command]
async fn rules() -> Rules {
    Rules::load_or_create(&Paths::resolve().rules).0
}

fn validate_rules(r: &Rules) -> Result<(), String> {
    let mut ids = HashSet::new();
    for c in &r.categories {
        if c.id.is_empty() || !ids.insert(c.id.as_str()) {
            return Err(format!("Категорія «{}» повторюється або без id", c.name));
        }
    }
    if !ids.contains(chas_core::rules::OTHER) {
        return Err("Потрібна категорія «Інше» (other)".into());
    }
    for rule in &r.rules {
        if rule.process.trim().is_empty() {
            return Err("У правилі не вказано програму".into());
        }
        if !ids.contains(rule.category.as_str()) {
            return Err(format!("Правило для {} веде до невідомої полиці {}", rule.process, rule.category));
        }
    }
    for e in &r.exclusions {
        if e.patterns.iter().all(|p| p.process.is_none() && p.title.is_none()) {
            return Err(format!("Виняток «{}» порожній", e.name));
        }
    }
    Ok(())
}

#[tauri::command]
async fn save_rules(rules: Rules) -> Result<(), String> {
    validate_rules(&rules)?;
    rules.save(&Paths::resolve().rules).map_err(|e| e.to_string())?;
    let _ = ipc::send("reload");
    Ok(())
}

/// `until_ms = 0` — пауза без кінця.
#[tauri::command]
async fn pause(until_ms: i64) -> Result<(), String> {
    ipc::send(&format!("pause {}", until_ms.max(0)))
}

#[tauri::command]
async fn resume() -> Result<(), String> {
    ipc::send("resume")
}

#[tauri::command]
async fn delete_records(scope: String) -> Result<(), String> {
    let (from, to) = data::delete_bounds(&scope, now_ms(), tz_offset_min()).ok_or("Невідомий період")?;
    ipc::send(&format!("delete {from} {to}"))
}

/// Експорт у CSV: `all` — усі записи, `week:YYYY-MM-DD` — тиждень з понеділка, що містить дату.
/// Шлях вибирає людина у вікні «Зберегти як». Повертає назву збереженого файлу (None — скасовано).
#[tauri::command]
async fn export_csv(window: tauri::WebviewWindow, scope: String) -> Result<Option<String>, String> {
    let paths = Paths::resolve();
    let tz = tz_offset_min();
    let today = local_day(now_ms(), tz);
    let (first, last, name) = if scope == "all" {
        (None, today, format!("biblioteka-chasu-{}.csv", format_iso(today)))
    } else if let Some(d) = scope.strip_prefix("week:") {
        let d = parse_date(d).ok_or("Неправильна дата")?;
        let monday = d - weekday(d) as i64;
        (Some(monday), monday + 6, format!("biblioteka-chasu-{}_{}.csv", format_iso(monday), format_iso(monday + 6)))
    } else {
        return Err("Невідомий період".into());
    };
    let db = open_db(&paths)?;
    let (rules, _) = Rules::load_or_create(&paths.rules);
    let (from, to) = match first {
        Some(f) => (chas_core::time::day_start_utc(f - 1, tz), chas_core::time::day_start_utc(last + 2, tz)),
        None => (0, i64::MAX),
    };
    let segs = db.segments_overlapping(from, to).map_err(|e| e.to_string())?;
    let first = first.unwrap_or_else(|| segs.iter().map(|s| local_day(s.start_ms, s.tz_min)).min().unwrap_or(today));
    let text = chas_core::export::csv(&segs, &rules, first, last);
    let owner = window.hwnd().map(|h| h.0 as isize).unwrap_or(0);
    let Some(path) = save::ask_csv_path(owner, name)? else { return Ok(None) };
    std::fs::write(&path, text).map_err(|e| format!("Не вдалося записати {}: {e}", path.display()))?;
    Ok(Some(path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned())))
}

/// З якого екрана почати: `room.exe --settings` (пункт «Налаштування» в меню трею).
#[tauri::command]
fn initial_view() -> &'static str {
    if std::env::args().any(|a| a == "--settings") {
        "settings"
    } else {
        "room"
    }
}

/// Запустити збирач, що лежить поруч із room.exe (кнопка «Запустити», коли він не працює).
#[tauri::command]
async fn start_collector() -> Result<(), String> {
    if ipc::collector_running() {
        return Ok(());
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let collector = exe.with_file_name("collector.exe");
    if !collector.exists() {
        return Err("collector.exe не знайдено поруч із кімнатою. Перевстановіть програму.".into());
    }
    std::process::Command::new(collector).spawn().map(|_| ()).map_err(|e| format!("Не вдалося запустити збирач: {e}"))
}

/// Друга копія кімнати не запускається: показуємо вже відкрите вікно.
fn single_instance() -> bool {
    unsafe {
        let _ = CreateMutexW(None, true, w!("Local\\BibliotekaChasu.Room"));
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let title: Vec<u16> = WINDOW_TITLE.encode_utf16().chain(Some(0)).collect();
            if let Ok(h) = FindWindowW(None, windows::core::PCWSTR(title.as_ptr())) {
                let _ = ShowWindow(h, SW_RESTORE);
                let _ = SetForegroundWindow(h);
            }
            return false;
        }
    }
    true
}

fn main() {
    if !single_instance() {
        return;
    }
    let paths = Paths::resolve();
    let webview_dir = paths.db.parent().map(|d| d.join("room-webview")).unwrap_or_else(|| "room-webview".into());
    tauri::Builder::default()
        .setup(move |app| {
            tauri::WebviewWindowBuilder::new(app, "main", tauri::WebviewUrl::App("index.html".into()))
                .title(WINDOW_TITLE)
                .inner_size(1280.0, 800.0)
                .min_inner_size(1120.0, 700.0)
                .center()
                .decorations(false)
                .background_color(tauri::webview::Color(0x14, 0x23, 0x2B, 0xFF))
                .data_directory(webview_dir.clone())
                // Вимкнути фонові звернення самого WebView2: оновлення компонентів, SmartScreen,
                // попереднє розв'язання DNS, телеметрію доменів.
                .additional_browser_args(
                    "--disable-features=msSmartScreenProtection,msWebOOUI,msPdfOOUI,AutofillServerCommunication \
                     --disable-background-networking --disable-component-update --disable-domain-reliability \
                     --disable-sync --no-pings --dns-prefetch-disable --disable-client-side-phishing-detection",
                )
                .build()?;
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            day,
            week,
            status,
            save_settings,
            rules,
            save_rules,
            pause,
            resume,
            delete_records,
            start_collector,
            initial_view,
            export_csv
        ])
        .run(tauri::generate_context!())
        .expect("room");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_rules_pass_validation() {
        assert!(validate_rules(&Rules::builtin()).is_ok());
    }

    #[test]
    fn rules_with_unknown_shelf_are_refused() {
        let mut r = Rules::builtin();
        r.rules[0].category = "nope".into();
        assert!(validate_rules(&r).is_err());
        let mut r = Rules::builtin();
        r.categories.retain(|c| c.id != "other");
        r.rules.retain(|x| x.category != "other");
        assert!(validate_rules(&r).is_err());
    }
}
