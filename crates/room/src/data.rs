//! Дані для кімнати: усе читається з SQLite лише на читання й рахується тут або в chas-core.

use chas_core::db::Db;
use chas_core::metrics::{query_window, summarize_day, CatTotal, DaySummary, FocusSession};
use chas_core::model::{Kind, Segment};
use chas_core::rules::Rules;
use chas_core::time::{day_start_utc, format_iso, local_day, weekday, DAY};
use serde::Serialize;

/// Відрізок дня для кімнати: час — мілісекунди від місцевої півночі цього дня.
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Seg {
    pub s: i64,
    pub e: i64,
    /// 0 — активно, 1 — неактивно (пауза), 2 — запис на паузі.
    pub k: u8,
    /// Категорія й «програма» (лише для активних).
    pub c: String,
    pub a: String,
    /// Файл програми (для правил і винятків).
    pub x: String,
    /// Заголовок вікна, якщо його зберігали.
    pub t: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct CatMeta {
    pub id: String,
    pub name: String,
    pub color: String,
    pub icon: String,
}

#[derive(Debug, Serialize)]
pub struct DayView {
    pub day: String,
    pub weekday: u32,
    pub today: bool,
    pub tz_min: i32,
    /// Мілісекунди від місцевої півночі зараз (для сьогодні) або кінець дня.
    pub now_local: i64,
    pub categories: Vec<CatMeta>,
    pub summary: DaySummary,
    pub segs: Vec<Seg>,
}

#[derive(Debug, Serialize)]
pub struct WeekDay {
    pub day: String,
    pub weekday: u32,
    pub active_ms: i64,
    pub first_ms: Option<i64>,
    pub last_ms: Option<i64>,
    pub categories: Vec<CatTotal>,
    pub longest_focus: Option<FocusSession>,
    pub switches: u32,
    pub drags: u32,
    pub pause_ms: i64,
}

#[derive(Debug, Serialize)]
pub struct WeekView {
    pub first: String,
    pub last: String,
    pub tz_min: i32,
    pub categories: Vec<CatMeta>,
    pub days: Vec<WeekDay>,
}

pub fn cat_meta(rules: &Rules) -> Vec<CatMeta> {
    rules
        .categories
        .iter()
        .map(|c| CatMeta { id: c.id.clone(), name: c.name.clone(), color: c.color.clone(), icon: c.icon.clone() })
        .collect()
}

/// Відрізки дня, обрізані його межами (за власним поясом кожного відрізка).
pub fn day_segs(segments: &[Segment], rules: &Rules, day: i64) -> Vec<Seg> {
    let mut out: Vec<Seg> = segments
        .iter()
        .filter_map(|s| {
            let from = day_start_utc(day, s.tz_min);
            let to = day_start_utc(day + 1, s.tz_min);
            let start = s.start_ms.max(from);
            let end = s.end_ms.min(to);
            if end <= start {
                return None;
            }
            let (k, c, a, x, t) = match s.kind {
                Kind::Active => {
                    let exe = s.exe.as_deref().unwrap_or("unknown");
                    let title = s.title.as_deref();
                    let m = rules.classify(exe, title);
                    (0, m.category.to_string(), rules.app_display(exe, title), exe.to_string(), s.title.clone())
                }
                Kind::Idle => (1, String::new(), String::new(), String::new(), None),
                Kind::Paused => (2, String::new(), String::new(), String::new(), None),
                Kind::Away => return None,
            };
            Some(Seg { s: start - from, e: end - from, k, c, a, x, t })
        })
        .collect();
    out.sort_by_key(|s| (s.s, s.e));
    out
}

pub fn load_day(db: &Db, rules: &Rules, day: i64, tz_now: i32, now_ms: i64) -> Result<DayView, String> {
    let (from, to) = query_window(day, tz_now);
    let segments = db.segments_overlapping(from, to).map_err(|e| e.to_string())?;
    let inputs = db.inputs_between(from, to).map_err(|e| e.to_string())?;
    let summary = summarize_day(&segments, &inputs, rules, day);
    let today = local_day(now_ms, tz_now) == day;
    let now_local = if today { now_ms - day_start_utc(day, tz_now) } else { DAY };
    Ok(DayView {
        day: format_iso(day),
        weekday: weekday(day),
        today,
        tz_min: tz_now,
        now_local,
        categories: cat_meta(rules),
        segs: day_segs(&segments, rules, day),
        summary,
    })
}

/// Тиждень з понеділка, що містить `day`.
pub fn load_week(db: &Db, rules: &Rules, day: i64, tz_now: i32) -> Result<WeekView, String> {
    let monday = day - weekday(day) as i64;
    let (from, _) = query_window(monday, tz_now);
    let (_, to) = query_window(monday + 6, tz_now);
    let segments = db.segments_overlapping(from, to).map_err(|e| e.to_string())?;
    let inputs = db.inputs_between(from, to).map_err(|e| e.to_string())?;
    let days = (monday..monday + 7)
        .map(|d| {
            let s = summarize_day(&segments, &inputs, rules, d);
            WeekDay {
                day: format_iso(d),
                weekday: weekday(d),
                active_ms: s.active_ms,
                first_ms: s.first_ms,
                last_ms: s.last_ms,
                categories: s.categories,
                longest_focus: s.longest_focus,
                switches: s.switches,
                drags: s.inputs.drags,
                pause_ms: s.pause_ms,
            }
        })
        .collect();
    Ok(WeekView {
        first: format_iso(monday),
        last: format_iso(monday + 6),
        tz_min: tz_now,
        categories: cat_meta(rules),
        days,
    })
}

/// Розмір бази разом із журналом WAL, байти.
pub fn db_size(path: &std::path::Path) -> u64 {
    let mut n = 0;
    for ext in ["", "-wal", "-shm"] {
        let mut p = path.as_os_str().to_owned();
        p.push(ext);
        n += std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
    }
    n
}

/// Межі видалення: «сьогодні», «7 днів», «усе» → [from, to) у UTC мс.
pub fn delete_bounds(scope: &str, now_ms: i64, tz: i32) -> Option<(i64, i64)> {
    let today = local_day(now_ms, tz);
    match scope {
        "today" => Some((day_start_utc(today, tz), now_ms)),
        "week" => Some((day_start_utc(today - 6, tz), now_ms)),
        "all" => Some((0, now_ms)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chas_core::model::Reason;
    use chas_core::time::{days_from_civil, MIN};

    fn seg(start: i64, end: i64, kind: Kind, exe: Option<&str>, title: Option<&str>) -> Segment {
        Segment {
            id: None,
            start_ms: start,
            end_ms: end,
            tz_min: 120,
            kind,
            reason: Reason::Switch,
            exe: exe.map(Into::into),
            title: title.map(Into::into),
        }
    }

    #[test]
    fn segs_are_clipped_to_local_day_and_classified() {
        let rules = Rules::builtin();
        let day = days_from_civil(2026, 12, 22);
        let d0 = day_start_utc(day, 120);
        let segs = vec![
            // Почався вчора о 23:50 за місцевим — має обрізатися до півночі.
            seg(d0 - 10 * MIN, d0 + 20 * MIN, Kind::Active, Some("WINWORD.EXE"), Some("ТЗ.docx")),
            seg(d0 + 20 * MIN, d0 + 30 * MIN, Kind::Idle, None, None),
            seg(d0 + 30 * MIN, d0 + 40 * MIN, Kind::Away, None, None),
            seg(d0 + 40 * MIN, d0 + 50 * MIN, Kind::Paused, None, None),
        ];
        let out = day_segs(&segs, &rules, day);
        assert_eq!(out.len(), 3, "сон/блокування не показуємо");
        assert_eq!((out[0].s, out[0].e), (0, 20 * MIN));
        assert_eq!(out[0].c, "docs");
        assert_eq!(out[0].a, "Word");
        assert_eq!(out[1].k, 1);
        assert_eq!(out[2].k, 2);
    }

    #[test]
    fn day_and_week_from_db() {
        let rules = Rules::builtin();
        let mut db = Db::open_memory().unwrap();
        let day = days_from_civil(2026, 12, 22); // вівторок
        let d0 = day_start_utc(day, 120);
        let closed = vec![
            seg(d0 + 9 * 60 * MIN, d0 + 10 * 60 * MIN, Kind::Active, Some("EXCEL.EXE"), Some("Звіт.xlsx")),
            seg(d0 + 10 * 60 * MIN, d0 + 10 * 60 * MIN + 30 * MIN, Kind::Active, Some("WINWORD.EXE"), None),
        ];
        db.write_batch(&closed, None, &[]).unwrap();
        let v = load_day(&db, &rules, day, 120, d0 + 12 * 60 * MIN).unwrap();
        assert!(v.today);
        assert_eq!(v.summary.active_ms, 90 * MIN);
        assert_eq!(v.segs.len(), 2);
        assert_eq!(v.now_local, 12 * 60 * MIN);
        assert_eq!(v.categories.len(), rules.categories.len());

        let w = load_week(&db, &rules, day, 120).unwrap();
        assert_eq!(w.days.len(), 7);
        assert_eq!(w.days[0].weekday, 0, "тиждень з понеділка");
        assert_eq!(w.days[1].active_ms, 90 * MIN);
        assert_eq!(w.days.iter().map(|d| d.active_ms).sum::<i64>(), 90 * MIN);
    }

    #[test]
    fn delete_bounds_never_reach_future() {
        let now = day_start_utc(days_from_civil(2026, 12, 22), 120) + 13 * 60 * MIN;
        let (f, t) = delete_bounds("today", now, 120).unwrap();
        assert_eq!(t, now);
        assert_eq!(now - f, 13 * 60 * MIN);
        let (f7, _) = delete_bounds("week", now, 120).unwrap();
        assert_eq!(f - f7, 6 * DAY);
        assert_eq!(delete_bounds("all", now, 120), Some((0, now)));
        assert_eq!(delete_bounds("x", now, 120), None);
    }
}
