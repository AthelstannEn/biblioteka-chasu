//! Лише для розробки: вивантажити дані для стенда інтерфейсу (room/harness).
//!   cargo run -p room --example dump -- <out.json> [YYYY-MM-DD]
//! Читає базу з BCH_DATA_DIR (або стандартної папки) лише на читання.

#[allow(dead_code)] // примір бере з data.rs лише читання дня й тижня
#[path = "../src/data.rs"]
mod data;
#[path = "../../collector/src/paths.rs"]
mod paths;

use chas_core::db::Db;
use chas_core::rules::Rules;
use chas_core::settings::Settings;
use chas_core::time::{local_day, parse_date};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let out = args.get(1).expect("шлях до json");
    let tz: i32 = std::env::var("BCH_TZ_MIN").ok().and_then(|v| v.parse().ok()).unwrap_or(120);
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64;
    let now = std::env::var("BCH_NOW_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(now);
    let day = args.get(2).and_then(|s| parse_date(s)).unwrap_or_else(|| local_day(now, tz));
    let p = paths::Paths::resolve();
    let db = Db::open_ro(&p.db).expect("база");
    let (rules, _) = Rules::load_or_create(&p.rules);
    let (s, _) = Settings::load_or_create(&p.settings);
    let v = serde_json::json!({
        "day": data::load_day(&db, &rules, day, tz, now).unwrap(),
        "week": data::load_week(&db, &rules, day, tz).unwrap(),
        "rules": rules,
        "status": {
            "version": env!("CARGO_PKG_VERSION"), "running": true, "paused": s.paused,
            "paused_since_ms": s.paused_since_ms, "paused_until_ms": s.paused_until_ms,
            "store_titles": s.store_titles, "count_mouse": s.count_mouse, "count_keys": s.count_keys,
            "retention_days": s.retention_days, "autostart": s.autostart, "room": s.room,
            "db_bytes": data::db_size(&p.db), "tz_min": tz, "now_ms": now
        }
    });
    std::fs::write(out, serde_json::to_string(&v).unwrap()).unwrap();
}
