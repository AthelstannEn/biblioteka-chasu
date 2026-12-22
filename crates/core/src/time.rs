//! Час без сторонніх бібліотек.
//!
//! Усі мітки зберігаються як UTC у мілісекундах від 1970-01-01.
//! Поряд зберігається зсув часового поясу в хвилинах (місцевий = UTC + зсув),
//! який діяв у момент запису. «День» рахується за цим зсувом.

pub const SEC: i64 = 1_000;
pub const MIN: i64 = 60_000;
pub const HOUR: i64 = 3_600_000;
pub const DAY: i64 = 86_400_000;

/// Номер місцевого дня (днів від 1970-01-01 за місцевим часом).
pub fn local_day(utc_ms: i64, tz_min: i32) -> i64 {
    (utc_ms + tz_min as i64 * MIN).div_euclid(DAY)
}

/// UTC-мітка початку місцевого дня `day` для зсуву `tz_min`.
pub fn day_start_utc(day: i64, tz_min: i32) -> i64 {
    day * DAY - tz_min as i64 * MIN
}

/// Наступна місцева північ після `utc_ms` (строго більша).
pub fn next_local_midnight(utc_ms: i64, tz_min: i32) -> i64 {
    day_start_utc(local_day(utc_ms, tz_min) + 1, tz_min)
}

/// Мілісекунди від місцевої півночі.
pub fn local_ms_of_day(utc_ms: i64, tz_min: i32) -> i64 {
    (utc_ms + tz_min as i64 * MIN).rem_euclid(DAY)
}

/// Дата (рік, місяць 1–12, день 1–31) за номером дня. Алгоритм Говарда Хіннанта.
pub fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

pub fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let m = m as i64;
    let d = d as i64;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// День тижня: 0 = понеділок … 6 = неділя.
pub fn weekday(day: i64) -> u32 {
    // 1970-01-01 був четвер (3).
    ((day + 3).rem_euclid(7)) as u32
}

/// `YYYY-MM-DD` → номер дня.
pub fn parse_date(s: &str) -> Option<i64> {
    let mut it = s.trim().split('-');
    let y: i64 = it.next()?.parse().ok()?;
    let m: u32 = it.next()?.parse().ok()?;
    let d: u32 = it.next()?.parse().ok()?;
    if it.next().is_some() || !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    let day = days_from_civil(y, m, d);
    // Відкинути 31 лютого тощо.
    (civil_from_days(day) == (y, m, d)).then_some(day)
}

pub fn format_iso(day: i64) -> String {
    let (y, m, d) = civil_from_days(day);
    format!("{y:04}-{m:02}-{d:02}")
}

const WEEKDAYS: [&str; 7] = [
    "Понеділок", "Вівторок", "Середа", "Четвер", "Пʼятниця", "Субота", "Неділя",
];
const MONTHS_GEN: [&str; 12] = [
    "січня", "лютого", "березня", "квітня", "травня", "червня", "липня", "серпня",
    "вересня", "жовтня", "листопада", "грудня",
];

/// «Вівторок, 22 грудня»
pub fn format_uk_day(day: i64) -> String {
    let (_, m, d) = civil_from_days(day);
    format!("{}, {} {}", WEEKDAYS[weekday(day) as usize], d, MONTHS_GEN[(m - 1) as usize])
}

/// «7 год 10 хв», «45 хв», «0 хв»
pub fn fmt_duration(ms: i64) -> String {
    let total_min = ms.max(0) / MIN;
    let (h, m) = (total_min / 60, total_min % 60);
    match (h, m) {
        (0, m) => format!("{m} хв"),
        (h, 0) => format!("{h} год"),
        (h, m) => format!("{h} год {m} хв"),
    }
}

/// «7:10» (години:хвилини тривалості)
pub fn fmt_hmm(ms: i64) -> String {
    let total_min = ms.max(0) / MIN;
    format!("{}:{:02}", total_min / 60, total_min % 60)
}

/// Місцевий годинник «09:25» для UTC-мітки.
pub fn fmt_clock(utc_ms: i64, tz_min: i32) -> String {
    let t = local_ms_of_day(utc_ms, tz_min) / MIN;
    format!("{:02}:{:02}", t / 60, t % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn civil_roundtrip() {
        for day in [-1000, -1, 0, 1, 10_957, 20_444, 20_809, 30_000] {
            let (y, m, d) = civil_from_days(day);
            assert_eq!(days_from_civil(y, m, d), day);
        }
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(parse_date("2026-12-22").map(format_iso).as_deref(), Some("2026-12-22"));
        assert_eq!(parse_date("2026-02-30"), None);
    }

    #[test]
    fn weekday_and_names() {
        let d = parse_date("2026-12-22").unwrap();
        assert_eq!(weekday(d), 1); // вівторок
        assert_eq!(format_uk_day(d), "Вівторок, 22 грудня");
    }

    #[test]
    fn local_day_uses_offset() {
        // 2026-12-22 23:30 у Києві (UTC+2) = 21:30 UTC
        let day = parse_date("2026-12-22").unwrap();
        let utc = day_start_utc(day, 120) + 23 * HOUR + 30 * MIN;
        assert_eq!(local_day(utc, 120), day);
        assert_eq!(local_day(utc, 180), day + 1); // у UTC+3 це вже 00:30 наступного дня
        assert_eq!(next_local_midnight(utc, 120), day_start_utc(day + 1, 120));
        assert_eq!(fmt_clock(utc, 120), "23:30");
    }

    #[test]
    fn durations() {
        assert_eq!(fmt_duration(7 * HOUR + 10 * MIN + 59 * SEC), "7 год 10 хв");
        assert_eq!(fmt_duration(45 * MIN), "45 хв");
        assert_eq!(fmt_duration(2 * HOUR), "2 год");
        assert_eq!(fmt_hmm(3 * HOUR + 37 * MIN), "3:37");
    }
}
