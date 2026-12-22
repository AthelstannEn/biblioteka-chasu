//! Метрики дня. Формули описано в METRICS.md.

use crate::model::{InputCounts, Kind, MinuteInputs, Reason, Segment};
use crate::rules::{Rules, OTHER};
use crate::time::{day_start_utc, local_day, HOUR, MIN};
use serde::Serialize;
use std::collections::HashMap;

/// Відволікання до цієї тривалості не перериває сесію фокусу.
pub const FOCUS_GAP_MS: i64 = MIN;
/// Сесія фокусу: одна категорія щонайменше стільки.
pub const FOCUS_MIN_MS: i64 = 15 * MIN;

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct CatTotal {
    pub id: String,
    pub name: String,
    pub color: String,
    pub ms: i64,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct AppTotal {
    pub app: String,
    pub category: String,
    pub ms: i64,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct WindowTotal {
    pub app: String,
    pub exe: String,
    pub title: Option<String>,
    pub category: String,
    pub ms: i64,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Span {
    pub start_ms: i64,
    pub end_ms: i64,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct FocusSession {
    pub category: String,
    pub start_ms: i64,
    pub end_ms: i64,
}

impl FocusSession {
    pub fn dur(&self) -> i64 {
        self.end_ms - self.start_ms
    }
}

#[derive(Clone, Debug, Serialize, PartialEq, Default)]
pub struct HourBucket {
    pub hour: u32,
    /// Хвилини за категоріями, мс.
    pub categories: Vec<(String, i64)>,
    pub pause_ms: i64,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct DaySummary {
    pub day: i64,
    pub active_ms: i64,
    pub first_ms: Option<i64>,
    pub last_ms: Option<i64>,
    pub categories: Vec<CatTotal>,
    pub apps: Vec<AppTotal>,
    pub windows: Vec<WindowTotal>,
    pub switches: u32,
    pub switches_per_hour: f64,
    pub focus: Vec<FocusSession>,
    pub longest_focus: Option<FocusSession>,
    pub pauses: Vec<Span>,
    pub pause_ms: i64,
    pub paused_ms: i64,
    pub inputs: InputCounts,
    pub hours: Vec<HourBucket>,
    /// Нерозпізнане («Інше»): кандидати на нове правило.
    pub unrecognized: Vec<WindowTotal>,
}

/// Відрізок, обрізаний межами місцевого дня `day` (за його власним поясом).
fn clip(s: &Segment, day: i64) -> Option<Segment> {
    let from = day_start_utc(day, s.tz_min);
    let to = day_start_utc(day + 1, s.tz_min);
    let start = s.start_ms.max(from);
    let end = s.end_ms.min(to);
    (end > start).then(|| Segment { start_ms: start, end_ms: end, ..s.clone() })
}

/// Межі запиту до БД, щоб гарантовано захопити день за будь-якого поясу (±14 год).
pub fn query_window(day: i64, tz_min: i32) -> (i64, i64) {
    (day_start_utc(day, tz_min) - 14 * HOUR, day_start_utc(day + 1, tz_min) + 14 * HOUR)
}

pub fn summarize_day(segments: &[Segment], inputs: &[MinuteInputs], rules: &Rules, day: i64) -> DaySummary {
    let mut segs: Vec<Segment> = segments.iter().filter_map(|s| clip(s, day)).collect();
    segs.sort_by_key(|s| (s.start_ms, s.end_ms));

    struct Act<'a> {
        seg: &'a Segment,
        category: String,
        app: String,
    }
    let acts: Vec<Act> = segs
        .iter()
        .filter(|s| s.kind == Kind::Active)
        .map(|s| {
            let exe = s.exe.as_deref().unwrap_or("unknown");
            let title = s.title.as_deref();
            Act { seg: s, category: rules.classify(exe, title).category.to_string(), app: rules.app_display(exe, title) }
        })
        .collect();

    let active_ms: i64 = acts.iter().map(|a| a.seg.dur()).sum();
    let first_ms = acts.first().map(|a| a.seg.start_ms);
    let last_ms = acts.iter().map(|a| a.seg.end_ms).max();

    // Категорії в порядку з правил, без нульових.
    let mut by_cat: HashMap<&str, i64> = HashMap::new();
    for a in &acts {
        *by_cat.entry(a.category.as_str()).or_default() += a.seg.dur();
    }
    let mut categories: Vec<CatTotal> = by_cat
        .iter()
        .map(|(id, ms)| {
            let c = rules.category(id);
            CatTotal {
                id: id.to_string(),
                name: c.map_or_else(|| id.to_string(), |c| c.name.clone()),
                color: c.map_or_else(|| "#A3AFBA".into(), |c| c.color.clone()),
                ms: *ms,
            }
        })
        .collect();
    categories.sort_by(|a, b| b.ms.cmp(&a.ms).then(a.id.cmp(&b.id)));

    let mut by_app: HashMap<(&str, &str), i64> = HashMap::new();
    for a in &acts {
        *by_app.entry((a.app.as_str(), a.category.as_str())).or_default() += a.seg.dur();
    }
    let mut apps: Vec<AppTotal> =
        by_app.into_iter().map(|((app, cat), ms)| AppTotal { app: app.into(), category: cat.into(), ms }).collect();
    apps.sort_by(|a, b| b.ms.cmp(&a.ms).then(a.app.cmp(&b.app)));

    let mut by_win: HashMap<(&str, &str, Option<&str>, &str), i64> = HashMap::new();
    for a in &acts {
        let key = (a.app.as_str(), a.seg.exe.as_deref().unwrap_or("unknown"), a.seg.title.as_deref(), a.category.as_str());
        *by_win.entry(key).or_default() += a.seg.dur();
    }
    let mut windows: Vec<WindowTotal> = by_win
        .into_iter()
        .map(|((app, exe, title, cat), ms)| WindowTotal {
            app: app.into(),
            exe: exe.into(),
            title: title.map(Into::into),
            category: cat.into(),
            ms,
        })
        .collect();
    windows.sort_by(|a, b| b.ms.cmp(&a.ms).then(a.title.cmp(&b.title)));
    let unrecognized: Vec<WindowTotal> = windows.iter().filter(|w| w.category == OTHER).take(20).cloned().collect();

    // Перемикання: відрізки, що почалися через зміну активного вікна.
    let switches = acts.iter().filter(|a| a.seg.reason == Reason::Switch).count() as u32;
    let switches_per_hour = if active_ms > 0 { switches as f64 / (active_ms as f64 / HOUR as f64) } else { 0.0 };

    // Сесії фокусу.
    let focus = focus_sessions(acts.iter().map(|a| (a.category.as_str(), a.seg.start_ms, a.seg.end_ms)));
    let longest_focus = focus.iter().max_by_key(|f| f.dur()).cloned();

    // Паузи: неактивність, блокування й сон між першою і останньою активністю.
    let mut pauses: Vec<Span> = Vec::new();
    if let (Some(first), Some(last)) = (first_ms, last_ms) {
        for s in segs.iter().filter(|s| matches!(s.kind, Kind::Idle | Kind::Away)) {
            let start = s.start_ms.max(first);
            let end = s.end_ms.min(last);
            if end <= start {
                continue;
            }
            match pauses.last_mut() {
                Some(p) if p.end_ms >= start => p.end_ms = p.end_ms.max(end),
                _ => pauses.push(Span { start_ms: start, end_ms: end }),
            }
        }
    }
    let pause_ms = pauses.iter().map(|p| p.end_ms - p.start_ms).sum();
    let paused_ms = segs.iter().filter(|s| s.kind == Kind::Paused).map(Segment::dur).sum();

    // Введення: хвилини, що належать цьому місцевому дню.
    let mut total_inputs = InputCounts::default();
    for (minute, tz, c) in inputs {
        if local_day(minute * MIN, *tz) == day {
            total_inputs.add(c);
        }
    }

    // Розбивка за годинами.
    let mut hours: Vec<HourBucket> = (0..24).map(|h| HourBucket { hour: h, ..Default::default() }).collect();
    let mut add_hours = |s: &Segment, cat: Option<&str>| {
        let base = day_start_utc(day, s.tz_min);
        let mut t = s.start_ms;
        while t < s.end_ms {
            let h = ((t - base) / HOUR).clamp(0, 23);
            let h_end = (base + (h + 1) * HOUR).min(s.end_ms).max(t + 1);
            let piece = h_end - t;
            let b = &mut hours[h as usize];
            match cat {
                Some(c) => match b.categories.iter_mut().find(|(id, _)| id == c) {
                    Some((_, ms)) => *ms += piece,
                    None => b.categories.push((c.to_string(), piece)),
                },
                None => b.pause_ms += piece,
            }
            t = h_end;
        }
    };
    for a in &acts {
        add_hours(a.seg, Some(&a.category));
    }
    for p in &pauses {
        // Паузи беремо з поясом першого відрізка дня.
        let tz = segs.first().map_or(0, |s| s.tz_min);
        let s = Segment {
            id: None,
            start_ms: p.start_ms,
            end_ms: p.end_ms,
            tz_min: tz,
            kind: Kind::Idle,
            reason: Reason::Split,
            exe: None,
            title: None,
        };
        add_hours(&s, None);
    }

    DaySummary {
        day,
        active_ms,
        first_ms,
        last_ms,
        categories,
        apps,
        windows,
        switches,
        switches_per_hour,
        focus,
        longest_focus,
        pauses,
        pause_ms,
        paused_ms,
        inputs: total_inputs,
        hours,
        unrecognized,
    }
}

/// Сесії фокусу з активних відрізків (категорія, початок, кінець), відсортованих за часом.
///
/// Для кожної категорії ведемо «серію»: вона триває, поки проміжок між
/// відрізками цієї категорії не перевищує FOCUS_GAP_MS (будь-що в проміжку:
/// інші категорії, неактивність, винятки). Серія від FOCUS_MIN_MS — сесія фокусу.
pub fn focus_sessions<'a>(items: impl Iterator<Item = (&'a str, i64, i64)>) -> Vec<FocusSession> {
    let mut runs: HashMap<&str, (i64, i64)> = HashMap::new();
    let mut out = Vec::new();
    for (cat, start, end) in items {
        match runs.get_mut(cat) {
            Some((_, last_end)) if start - *last_end <= FOCUS_GAP_MS => {
                *last_end = (*last_end).max(end);
            }
            Some(run) => {
                let (s, e) = *run;
                if e - s >= FOCUS_MIN_MS {
                    out.push(FocusSession { category: cat.to_string(), start_ms: s, end_ms: e });
                }
                *run = (start, end);
            }
            None => {
                runs.insert(cat, (start, end));
            }
        }
    }
    for (cat, (s, e)) in runs {
        if e - s >= FOCUS_MIN_MS {
            out.push(FocusSession { category: cat.to_string(), start_ms: s, end_ms: e });
        }
    }
    out.sort_by_key(|f| f.start_ms);
    out
}

/// Порівняння двох днів: різниця активного часу й часу за категоріями.
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct DayComparison {
    pub active_delta_ms: i64,
    pub switches_delta: i64,
    pub categories: Vec<(String, i64, i64)>,
}

pub fn compare_days(a: &DaySummary, b: &DaySummary) -> DayComparison {
    let mut ids: Vec<String> = a.categories.iter().chain(b.categories.iter()).map(|c| c.id.clone()).collect();
    ids.sort();
    ids.dedup();
    let get = |s: &DaySummary, id: &str| s.categories.iter().find(|c| c.id == id).map_or(0, |c| c.ms);
    DayComparison {
        active_delta_ms: b.active_ms - a.active_ms,
        switches_delta: b.switches as i64 - a.switches as i64,
        categories: ids
            .into_iter()
            .map(|id| {
                let (x, y) = (get(a, &id), get(b, &id));
                (id, x, y)
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time::{parse_date, SEC};

    const TZ: i32 = 120;

    fn day() -> i64 {
        parse_date("2026-12-22").unwrap()
    }
    fn at(h: i64, m: i64) -> i64 {
        day_start_utc(day(), TZ) + h * HOUR + m * MIN
    }
    fn act(s: i64, e: i64, exe: &str, title: &str, reason: Reason) -> Segment {
        Segment {
            id: None,
            start_ms: s,
            end_ms: e,
            tz_min: TZ,
            kind: Kind::Active,
            reason,
            exe: Some(exe.into()),
            title: Some(title.into()),
        }
    }
    fn plain(s: i64, e: i64, kind: Kind) -> Segment {
        Segment { id: None, start_ms: s, end_ms: e, tz_min: TZ, kind, reason: Reason::Resume, exe: None, title: None }
    }

    #[test]
    fn totals_switches_and_pauses() {
        let r = Rules::builtin();
        let segs = vec![
            act(at(9, 0), at(9, 30), "WINWORD.EXE", "ТЗ.docx", Reason::Switch),
            act(at(9, 30), at(9, 40), "chrome.exe", "Сторінка - Confluence", Reason::Switch),
            plain(at(9, 40), at(10, 0), Kind::Idle),
            act(at(10, 0), at(10, 20), "EXCEL.EXE", "дані.xlsx", Reason::Resume),
            act(at(10, 20), at(10, 25), "mystery.exe", "Щось", Reason::Switch),
        ];
        let s = summarize_day(&segs, &[], &r, day());
        assert_eq!(s.active_ms, 65 * MIN);
        assert_eq!(s.categories[0].id, "docs");
        assert_eq!(s.categories[0].ms, 40 * MIN);
        assert_eq!(s.switches, 3);
        assert_eq!(s.pauses, vec![Span { start_ms: at(9, 40), end_ms: at(10, 0) }]);
        assert_eq!(s.pause_ms, 20 * MIN);
        assert_eq!(s.unrecognized.len(), 1);
        assert_eq!(s.unrecognized[0].exe, "mystery.exe");
        assert!(s.apps.iter().any(|a| a.app == "Confluence"));
        // Години: 9-та година — 40 хв роботи і 20 хв паузи.
        let h9 = &s.hours[9];
        assert_eq!(h9.categories.iter().map(|c| c.1).sum::<i64>(), 40 * MIN);
        assert_eq!(h9.pause_ms, 20 * MIN);
    }

    #[test]
    fn focus_tolerates_short_distractions() {
        // 10 хв документи, 50 с месенджер, 10 хв документи → одна сесія 20 хв 50 с.
        let items = vec![
            ("docs", at(9, 0), at(9, 10)),
            ("comms", at(9, 10), at(9, 10) + 50 * SEC),
            ("docs", at(9, 10) + 50 * SEC, at(9, 20) + 50 * SEC),
        ];
        let f = focus_sessions(items.into_iter());
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].category, "docs");
        assert_eq!(f[0].dur(), 20 * MIN + 50 * SEC);
    }

    #[test]
    fn focus_breaks_after_long_distraction_and_needs_15_min() {
        let items = vec![
            ("docs", at(9, 0), at(9, 10)),
            ("comms", at(9, 10), at(9, 12)), // 2 хв — перериває
            ("docs", at(9, 12), at(9, 26)),  // лише 14 хв — не сесія
            ("data", at(9, 26), at(9, 45)),  // 19 хв — сесія
        ];
        let f = focus_sessions(items.into_iter());
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].category, "data");
    }

    #[test]
    fn day_is_clipped_by_local_midnight_and_tz() {
        let r = Rules::builtin();
        let d = day();
        // 23:30–00:30 за Києвом: у 22.12 лише 30 хв.
        let segs = vec![act(at(23, 30), at(24, 30), "WINWORD.EXE", "a", Reason::Switch)];
        assert_eq!(summarize_day(&segs, &[], &r, d).active_ms, 30 * MIN);
        assert_eq!(summarize_day(&segs, &[], &r, d + 1).active_ms, 30 * MIN);
        // Той самий UTC-відрізок, записаний у поясі UTC+3, повністю належить 23.12.
        let mut s3 = segs[0].clone();
        s3.tz_min = 180;
        assert_eq!(summarize_day(&[s3.clone()], &[], &r, d).active_ms, 0);
        assert_eq!(summarize_day(&[s3], &[], &r, d + 1).active_ms, 60 * MIN);
    }

    #[test]
    fn inputs_counted_by_local_day() {
        let r = Rules::builtin();
        let c = InputCounts { clicks: 3, scrolls: 2, drags: 1, keys: 0, moves: 1 };
        let m_in = at(12, 0) / MIN;
        let m_out = at(24, 1) / MIN;
        let s = summarize_day(&[], &[(m_in, TZ, c), (m_out, TZ, c)], &r, day());
        assert_eq!(s.inputs, c);
    }

    #[test]
    fn compare() {
        let r = Rules::builtin();
        let a = summarize_day(&[act(at(9, 0), at(10, 0), "WINWORD.EXE", "a", Reason::Switch)], &[], &r, day());
        let b = summarize_day(&[act(at(9, 0), at(9, 30), "EXCEL.EXE", "b", Reason::Switch)], &[], &r, day());
        let c = compare_days(&a, &b);
        assert_eq!(c.active_delta_ms, -30 * MIN);
        assert!(c.categories.contains(&("docs".to_string(), 60 * MIN, 0)));
    }
}
