//! Експорт у CSV: один рядок — один відрізок, розрізаний місцевою північчю.
//!
//! Формат під Excel українською: UTF-8 з BOM, роздільник `;`, рядки CRLF.
//! Текст із бази (заголовки вікон, назви програм) чужий, тож клітинки, що починаються
//! з `=`, `+`, `-`, `@`, табуляції чи CR, отримують апостроф попереду: таблиця не виконає
//! їх як формулу (CSV injection).

use crate::model::{Kind, Segment};
use crate::rules::Rules;
use crate::time::{day_start_utc, format_iso, local_day, DAY};

pub const HEADER: &str = "Дата;Початок;Кінець;Тривалість;Секунд;Стан;Категорія;Програма;Файл програми;Заголовок";

fn cell(s: &str) -> String {
    let guarded = if s.starts_with(['=', '+', '-', '@', '\t', '\r']) { format!("'{s}") } else { s.to_string() };
    if guarded.contains([';', '"', '\n', '\r']) {
        format!("\"{}\"", guarded.replace('"', "\"\""))
    } else {
        guarded
    }
}

fn hms(ms: i64) -> String {
    let s = ms.max(0) / 1000;
    format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}

/// Місцевий час доби «HH:MM:SS»; кінець дня — «24:00:00».
fn clock(ms_of_day: i64) -> String {
    let s = ms_of_day.clamp(0, DAY) / 1000;
    format!("{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}

/// CSV за місцеві дні `first_day..=last_day`. Блокування й сон (Away) не виводяться, як і в кімнаті.
pub fn csv(segments: &[Segment], rules: &Rules, first_day: i64, last_day: i64) -> String {
    let mut rows: Vec<(i64, String)> = Vec::new();
    for s in segments {
        if s.kind == Kind::Away || s.end_ms <= s.start_ms {
            continue;
        }
        let (state, cat, app, exe, title) = match s.kind {
            Kind::Active => {
                let exe = s.exe.as_deref().unwrap_or("unknown");
                let title = s.title.as_deref();
                let m = rules.classify(exe, title);
                let cat = rules.category(m.category).map_or(m.category.to_string(), |c| c.name.clone());
                ("активно", cat, rules.app_display(exe, title), exe.to_string(), s.title.clone().unwrap_or_default())
            }
            Kind::Idle => ("неактивно", String::new(), String::new(), String::new(), String::new()),
            _ => ("пауза", String::new(), String::new(), String::new(), String::new()),
        };
        let d0 = local_day(s.start_ms, s.tz_min).max(first_day);
        let d1 = local_day(s.end_ms - 1, s.tz_min).min(last_day);
        for d in d0..=d1 {
            let from = day_start_utc(d, s.tz_min);
            let start = s.start_ms.max(from);
            let end = s.end_ms.min(from + DAY);
            if end <= start {
                continue;
            }
            let line = [
                format_iso(d),
                clock(start - from),
                clock(end - from),
                hms(end - start),
                ((end - start) / 1000).to_string(),
                state.to_string(),
                cell(&cat),
                cell(&app),
                cell(&exe),
                cell(&title),
            ]
            .join(";");
            rows.push((start, line));
        }
    }
    rows.sort_by_key(|r| r.0);
    let mut out = String::with_capacity(64 + rows.len() * 96);
    out.push('\u{FEFF}');
    out.push_str(HEADER);
    out.push_str("\r\n");
    for (_, l) in rows {
        out.push_str(&l);
        out.push_str("\r\n");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Reason;
    use crate::time::{days_from_civil, MIN};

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
    fn rows_are_split_at_local_midnight_and_escaped() {
        let rules = Rules::builtin();
        let day = days_from_civil(2026, 12, 21);
        let mid = day_start_utc(day + 1, 120); // місцева північ 21→22 грудня
        let segs = vec![
            // Word через північ: два рядки.
            seg(mid - 30 * MIN, mid + 15 * MIN, Kind::Active, Some("WINWORD.EXE"), Some("Звіт; \"чернетка\"")),
            // Шкідливий заголовок: має стати текстом.
            seg(mid + 20 * MIN, mid + 21 * MIN, Kind::Active, Some("chrome.exe"), Some("=HYPERLINK(\"x\")")),
            seg(mid + 21 * MIN, mid + 25 * MIN, Kind::Idle, None, None),
            seg(mid + 25 * MIN, mid + 26 * MIN, Kind::Away, None, None),
        ];
        let out = csv(&segs, &rules, day, day + 1);
        assert!(out.starts_with('\u{FEFF}'));
        let lines: Vec<&str> = out.trim_start_matches('\u{FEFF}').split("\r\n").filter(|l| !l.is_empty()).collect();
        assert_eq!(lines[0], HEADER);
        assert_eq!(lines.len(), 5, "{lines:#?}"); // заголовок, Word ×2, Chrome, неактивно; Away немає
        assert!(lines[1].starts_with("2026-12-21;23:30:00;24:00:00;0:30:00;1800;активно;"), "{}", lines[1]);
        assert!(lines[1].ends_with(";WINWORD.EXE;\"Звіт; \"\"чернетка\"\"\""), "{}", lines[1]);
        assert!(lines[2].starts_with("2026-12-22;00:00:00;00:15:00;0:15:00;900;"), "{}", lines[2]);
        assert!(lines[3].ends_with(";\"'=HYPERLINK(\"\"x\"\")\""), "{}", lines[3]);
        assert!(lines[4].starts_with("2026-12-22;00:21:00;00:25:00;0:04:00;240;неактивно;;;;"), "{}", lines[4]);
        // Лише перший день — без рядків другого.
        let one = csv(&segs, &rules, day, day);
        assert_eq!(one.matches("\r\n").count(), 2);
    }
}
