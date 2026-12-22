//! chas.exe — консольні команди «Бібліотеки часу». Базу відкриває лише для читання.
//!
//!   chas summary [YYYY-MM-DD | today | yesterday]   підсумок дня
//!   chas segments [дата]                              сирі відрізки (для перевірки)

#[path = "../paths.rs"]
mod paths;

use chas_core::db::Db;
use chas_core::metrics::{query_window, summarize_day, DaySummary};
use chas_core::model::Kind;
use chas_core::rules::Rules;
use chas_core::time::{fmt_clock, fmt_duration, fmt_hmm, format_iso, format_uk_day, local_day, parse_date};
use windows::Win32::System::Time::{GetTimeZoneInformation, TIME_ZONE_INFORMATION};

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

/// «09:25:07» — для перевірки точності відрізків.
fn clock_s(utc_ms: i64, tz_min: i32) -> String {
    let t = chas_core::time::local_ms_of_day(utc_ms, tz_min) / 1000;
    format!("{:02}:{:02}:{:02}", t / 3600, t / 60 % 60, t % 60)
}

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

fn parse_day(arg: Option<&str>, tz: i32) -> Result<i64, String> {
    let today = local_day(now_ms(), tz);
    match arg {
        None | Some("today") | Some("сьогодні") => Ok(today),
        Some("yesterday") | Some("вчора") => Ok(today - 1),
        Some(s) => parse_date(s).ok_or_else(|| format!("не розумію дату «{s}», потрібно РРРР-ММ-ДД")),
    }
}

fn bar(ms: i64, max: i64, width: usize) -> String {
    if max <= 0 {
        return String::new();
    }
    let n = ((ms as f64 / max as f64) * width as f64).round() as usize;
    "█".repeat(n.max(if ms > 0 { 1 } else { 0 }))
}

fn pad(s: &str, w: usize) -> String {
    let n = s.chars().count();
    if n >= w {
        let mut t: String = s.chars().take(w.saturating_sub(1)).collect();
        t.push('…');
        t
    } else {
        format!("{s}{}", " ".repeat(w - n))
    }
}

fn print_summary(s: &DaySummary, rules: &Rules, tz: i32, store_titles: bool) {
    println!();
    println!("  Бібліотека часу · {} ({})", format_uk_day(s.day), format_iso(s.day));
    println!("  ─────────────────────────────────────────────────────────");
    if s.active_ms == 0 {
        println!("  За цей день записів немає.");
        println!();
        return;
    }
    let span = match (s.first_ms, s.last_ms) {
        (Some(a), Some(b)) => format!("з {} до {}", fmt_clock(a, tz), fmt_clock(b, tz)),
        _ => String::new(),
    };
    println!("  Активний час: {}   {}", fmt_duration(s.active_ms), span);
    println!();
    println!("  Категорії");
    let max = s.categories.first().map_or(0, |c| c.ms);
    for c in &s.categories {
        println!("    {} {:>6}  {}", pad(&c.name, 26), fmt_hmm(c.ms), bar(c.ms, max, 24));
    }
    println!();
    println!("  Програми");
    for a in s.apps.iter().take(12) {
        let cat = rules.category(&a.category).map_or(a.category.as_str(), |c| c.name.as_str());
        let share = a.ms as f64 * 100.0 / s.active_ms as f64;
        println!("    {} {} {:>6}  {:>3.0}%", pad(&a.app, 20), pad(cat, 26), fmt_hmm(a.ms), share);
    }
    if store_titles {
        println!();
        println!("  Вікна");
        for w in s.windows.iter().take(10) {
            let title = w.title.as_deref().unwrap_or("(без заголовка)");
            println!("    {} {} {:>6}", pad(&w.app, 14), pad(title, 48), fmt_hmm(w.ms));
        }
    }
    println!();
    println!(
        "  Перемикання вікон: {} ({:.0} за годину)",
        s.switches, s.switches_per_hour
    );
    match &s.longest_focus {
        Some(f) => {
            let cat = rules.category(&f.category).map_or(f.category.as_str(), |c| c.name.as_str());
            println!(
                "  Сесії фокусу (≥15 хв): {}, найдовша {} — {}, {}–{}",
                s.focus.len(),
                fmt_duration(f.dur()),
                cat,
                fmt_clock(f.start_ms, tz),
                fmt_clock(f.end_ms, tz)
            );
        }
        None => println!("  Сесій фокусу (≥15 хв) немає"),
    }
    let longest_pause = s.pauses.iter().map(|p| p.end_ms - p.start_ms).max().unwrap_or(0);
    println!(
        "  Паузи: {}, разом {}, найдовша {}",
        s.pauses.len(),
        fmt_hmm(s.pause_ms),
        fmt_duration(longest_pause)
    );
    if s.paused_ms > 0 {
        println!("  Запис на паузі: {}", fmt_hmm(s.paused_ms));
    }
    let i = &s.inputs;
    println!(
        "  Миша: кліки {}, прокрутка {}, перетягування {}, переміщення вікон {}",
        i.clicks, i.scrolls, i.drags, i.moves
    );
    println!("  Клавіатура: {} натискань", i.keys);
    if !s.unrecognized.is_empty() {
        println!();
        println!("  Нерозпізнане («Інше») — варто створити правило:");
        for w in s.unrecognized.iter().take(5) {
            let title = w.title.as_deref().unwrap_or("");
            println!("    {} {} {:>6}", pad(&w.exe, 22), pad(title, 40), fmt_hmm(w.ms));
        }
    }
    println!();
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cmd = args.first().map(String::as_str).unwrap_or("summary");
    if matches!(cmd, "help" | "-h" | "--help") {
        println!("chas summary [РРРР-ММ-ДД|today|yesterday]  — підсумок дня");
        println!("chas segments [РРРР-ММ-ДД]                 — сирі відрізки дня");
        return;
    }
    let paths = paths::Paths::resolve();
    if !paths.db.exists() {
        eprintln!("База ще не створена: {}. Запустіть collector.exe.", paths.db.display());
        std::process::exit(1);
    }
    let tz = tz_offset_min();
    let day = match parse_day(args.get(1).map(String::as_str), tz) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(2);
        }
    };
    let db = match Db::open_ro(&paths.db) {
        Ok(db) => db,
        Err(e) => {
            eprintln!("Не вдалося відкрити базу: {e}");
            std::process::exit(1);
        }
    };
    let (rules, _) = Rules::load_or_create(&paths.rules);
    let (settings, _) = chas_core::settings::Settings::load_or_create(&paths.settings);
    let (from, to) = query_window(day, tz);
    let segs = db.segments_overlapping(from, to).unwrap_or_default();
    match cmd {
        "summary" => {
            let inputs = db.inputs_between(from, to).unwrap_or_default();
            let s = summarize_day(&segs, &inputs, &rules, day);
            print_summary(&s, &rules, tz, settings.store_titles);
        }
        "segments" => {
            for s in segs.iter().filter(|s| local_day(s.start_ms, s.tz_min) == day || local_day(s.end_ms - 1, s.tz_min) == day) {
                let kind = match s.kind {
                    Kind::Active => "активно",
                    Kind::Idle => "неактивно",
                    Kind::Away => "блок/сон",
                    Kind::Paused => "пауза",
                };
                println!(
                    "{}–{} {:>6}с  UTC{:+}  {:<9} {:?}  {}  {}",
                    clock_s(s.start_ms, s.tz_min),
                    clock_s(s.end_ms, s.tz_min),
                    s.dur() / 1000,
                    s.tz_min / 60,
                    kind,
                    s.reason,
                    s.exe.as_deref().unwrap_or("-"),
                    s.title.as_deref().unwrap_or("")
                );
            }
        }
        other => {
            eprintln!("Невідома команда «{other}». Спробуйте: chas help");
            std::process::exit(2);
        }
    }
}
