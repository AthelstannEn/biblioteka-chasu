//! Машина станів збирача. Не знає нічого про Windows: усі події й час
//! приходять ззовні, тому її можна перевіряти з підробленим годинником.
//!
//! Стан визначається прапорцями з пріоритетом:
//! блокування/сон (Away) > пауза (Paused) > неактивність (Idle) > Active.

use crate::model::{Kind, Reason, Segment};
use crate::time::next_local_midnight;

/// Поточне активне вікно, як його бачить збирач.
#[derive(Clone, Debug, PartialEq)]
pub struct FgWindow {
    pub exe: String,
    pub title: Option<String>,
    /// Вікно з винятків: не записується зовсім.
    pub excluded: bool,
    /// Teams, Zoom, Meet: відсутність введення не вважається неактивністю.
    pub meeting: bool,
}

#[derive(Clone, Debug)]
pub struct TrackerConfig {
    pub idle_ms: i64,
    pub store_titles: bool,
    /// Активні відрізки коротші за це не зберігаються (Alt+Tab, спливні вікна);
    /// їхній час дістається наступному відрізку.
    pub min_segment_ms: i64,
    /// Якщо годинник стінки втік від монотонного більше ніж на стільки,
    /// значить, система спала, а ми не отримали повідомлення.
    pub sleep_gap_ms: i64,
}

impl Default for TrackerConfig {
    fn default() -> Self {
        TrackerConfig { idle_ms: 180_000, store_titles: true, min_segment_ms: 1_000, sleep_gap_ms: 30_000 }
    }
}

/// Стан для віджета й трею.
#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    Active,
    Excluded,
    Idle { since_ms: i64 },
    Paused { since_ms: i64 },
    Away,
}

/// Що віддати в БД.
#[derive(Debug, Default)]
pub struct FlushBatch {
    pub closed: Vec<Segment>,
    pub open: Option<Segment>,
}

pub struct Tracker {
    pub cfg: TrackerConfig,
    tz: i32,
    fg: Option<FgWindow>,
    locked: bool,
    suspended: bool,
    paused: bool,
    paused_since: i64,
    idle_since: Option<i64>,
    cur: Option<Segment>,
    /// Початок і причина відкинутого короткого відрізка: їх успадкує наступний.
    carry: Option<(i64, Reason)>,
    closed: Vec<Segment>,
    last_tick_wall: i64,
    last_tick_mono: i64,
    /// Остання межа відрізків (закриття чи відкриття): раніше за неї нічого вже не переписуємо.
    edge: i64,
}

impl Tracker {
    pub fn new(cfg: TrackerConfig, now: i64, mono: i64, tz: i32, paused_since: Option<i64>) -> Tracker {
        let mut t = Tracker {
            cfg,
            tz,
            fg: None,
            locked: false,
            suspended: false,
            paused: paused_since.is_some(),
            paused_since: paused_since.unwrap_or(now),
            idle_since: None,
            cur: None,
            carry: None,
            closed: Vec::new(),
            last_tick_wall: now,
            last_tick_mono: mono,
            edge: now,
        };
        if t.paused {
            t.open_plain(now, Kind::Paused);
        }
        t
    }

    pub fn tz(&self) -> i32 {
        self.tz
    }

    pub fn foreground(&self) -> Option<&FgWindow> {
        self.fg.as_ref()
    }

    pub fn current(&self) -> Option<&Segment> {
        self.cur.as_ref()
    }

    pub fn is_paused(&self) -> bool {
        self.paused
    }

    pub fn kind(&self) -> Kind {
        if self.locked || self.suspended {
            Kind::Away
        } else if self.paused {
            Kind::Paused
        } else if self.idle_since.is_some() {
            Kind::Idle
        } else {
            Kind::Active
        }
    }

    pub fn status(&self) -> Status {
        match self.kind() {
            Kind::Away => Status::Away,
            Kind::Paused => Status::Paused { since_ms: self.paused_since },
            Kind::Idle => Status::Idle { since_ms: self.idle_since.unwrap_or(0) },
            Kind::Active => {
                if self.fg.as_ref().is_some_and(|f| f.excluded) {
                    Status::Excluded
                } else {
                    Status::Active
                }
            }
        }
    }

    // ---------- події ----------

    /// Інше вікно стало активним (EVENT_SYSTEM_FOREGROUND).
    pub fn on_foreground(&mut self, now: i64, fg: FgWindow) {
        let same = self.fg.as_ref().is_some_and(|f| f.exe == fg.exe && f.title == fg.title && f.excluded == fg.excluded);
        self.fg = Some(fg);
        if self.kind() == Kind::Active && !same {
            self.close_cur(now);
            self.open_active(now, Reason::Switch);
        }
    }

    /// Змінився заголовок активного вікна. `at` — коли почалася зміна
    /// (збирач чекає, поки заголовок стабілізується, і передає час першої зміни).
    pub fn on_title(&mut self, at: i64, title: Option<String>, excluded: bool, meeting: bool) {
        let Some(f) = self.fg.as_mut() else { return };
        let was_excluded = f.excluded;
        f.title = title;
        f.excluded = excluded;
        f.meeting = meeting;
        if self.kind() != Kind::Active {
            return;
        }
        // Заголовок міг змінитися ще до повернення з неактивності, блокування чи паузи,
        // а збирач чекав, поки він устоїться: новий відрізок не може початися раніше
        // за останню межу, інакше той самий час порахується двічі.
        let at = at.max(self.edge);
        let want = if self.cfg.store_titles { self.fg.as_ref().and_then(|f| f.title.clone()) } else { None };
        let changed = match &self.cur {
            Some(c) => excluded || c.title != want,
            None => was_excluded && !excluded,
        };
        if changed {
            self.close_cur(at);
            self.open_active(at, Reason::Title);
        }
    }

    /// Перевірка неактивності. `last_input` — UTC-мітка останнього введення
    /// (GetLastInputInfo). Викликається таймером і при будь-якому введенні.
    pub fn on_activity_check(&mut self, now: i64, last_input: i64) {
        let last_input = last_input.min(now);
        match self.kind() {
            Kind::Active => {
                let meeting = self.fg.as_ref().is_some_and(|f| f.meeting);
                if !meeting && now - last_input >= self.cfg.idle_ms {
                    // Неактивність почалася в момент останнього введення, але не раніше
                    // за останню межу (інакше перекриє вже записаний відрізок).
                    let start = last_input.max(self.edge);
                    self.close_cur(start);
                    self.idle_since = Some(start);
                    self.open_plain(start, Kind::Idle);
                }
            }
            Kind::Idle => {
                let since = self.idle_since.unwrap_or(now);
                if last_input > since {
                    self.close_cur(last_input);
                    self.idle_since = None;
                    self.open_active(last_input, Reason::Resume);
                }
            }
            _ => {}
        }
    }

    pub fn on_lock(&mut self, now: i64) {
        self.transition(now, |s| {
            s.locked = true;
            s.idle_since = None;
        });
    }

    pub fn on_unlock(&mut self, now: i64) {
        self.transition(now, |s| s.locked = false);
    }

    pub fn on_suspend(&mut self, now: i64) {
        self.transition(now, |s| {
            s.suspended = true;
            s.idle_since = None;
        });
    }

    pub fn on_resume(&mut self, now: i64, mono: i64) {
        self.transition(now, |s| s.suspended = false);
        self.last_tick_wall = now;
        self.last_tick_mono = mono;
    }

    pub fn pause(&mut self, now: i64) {
        if self.paused {
            return;
        }
        self.transition(now, |s| {
            s.paused = true;
            s.paused_since = now;
            s.idle_since = None;
        });
    }

    pub fn unpause(&mut self, now: i64) {
        self.transition(now, |s| s.paused = false);
    }

    /// Користувач змінив системний час або часовий пояс (WM_TIMECHANGE).
    pub fn on_time_changed(&mut self, now: i64, mono: i64, tz: i32) {
        // Скільки часу минуло насправді, за монотонним годинником.
        let true_now_old_clock = self.last_tick_wall + (mono - self.last_tick_mono).max(0);
        let kind = self.kind();
        self.close_cur(true_now_old_clock.min(now.max(self.cur_start())));
        self.tz = tz;
        self.last_tick_wall = now;
        self.last_tick_mono = mono;
        self.edge = self.edge.min(now);
        self.reopen(now, kind, Reason::Split);
    }

    /// Регулярний таймер (раз на 10 с): сон без повідомлення, зміна поясу,
    /// північ, неактивність.
    pub fn on_tick(&mut self, now: i64, mono: i64, tz: i32, last_input: i64) {
        let dwall = now - self.last_tick_wall;
        let dmono = mono - self.last_tick_mono;
        if !self.suspended && dwall - dmono > self.cfg.sleep_gap_ms {
            // Система спала, а повідомлення про сон не прийшло.
            let gap_start = (self.last_tick_wall + dmono.max(0)).max(self.edge);
            let kind = self.kind();
            self.close_cur(gap_start);
            self.carry = None;
            self.closed.push(Segment {
                id: None,
                start_ms: gap_start,
                end_ms: now,
                tz_min: self.tz,
                kind: Kind::Away,
                reason: Reason::Split,
                exe: None,
                title: None,
            });
            self.edge = self.edge.max(now);
            if kind == Kind::Idle {
                self.idle_since = None;
                self.open_plain(now, Kind::Idle);
                self.idle_since = Some(now);
            } else {
                self.reopen(now, kind, Reason::Resume);
            }
        }
        self.last_tick_wall = now;
        self.last_tick_mono = mono;

        if tz != self.tz {
            // Перехід на літній час або зміна поясу без WM_TIMECHANGE.
            let kind = self.kind();
            self.close_cur(now);
            self.tz = tz;
            self.reopen(now, kind, Reason::Split);
        }

        self.split_cur_at_midnights(now);
        self.on_activity_check(now, last_input);
    }

    /// Розрізати поточний відрізок у `now`: усе до `now` стає закритим, новий шматок
    /// ще не записаний у БД. Потрібно перед видаленням за період, що зачіпає поточний відрізок.
    pub fn split_now(&mut self, now: i64) {
        let kind = self.kind();
        let had = self.cur.is_some();
        self.close_cur(now);
        self.carry = None;
        if had {
            self.reopen(now, kind, Reason::Split);
        }
    }

    /// Завершення роботи: закрити поточний відрізок.
    pub fn shutdown(&mut self, now: i64) {
        self.close_cur(now);
        self.carry = None;
    }

    // ---------- пакети для БД ----------

    pub fn take_flush(&mut self, now: i64) -> FlushBatch {
        self.split_cur_at_midnights(now);
        let closed = std::mem::take(&mut self.closed);
        let open = self.cur.as_ref().map(|c| {
            let mut c = c.clone();
            c.end_ms = now.max(c.start_ms);
            c
        });
        FlushBatch { closed, open }
    }

    /// Після успішного запису: запам'ятати id рядка відкритого відрізка.
    pub fn set_open_id(&mut self, id: Option<i64>) {
        if let (Some(c), Some(id)) = (self.cur.as_mut(), id) {
            c.id = Some(id);
        }
    }

    /// Запис не вдався: повернути закриті відрізки, щоб не загубити.
    pub fn restore(&mut self, mut closed: Vec<Segment>) {
        closed.append(&mut self.closed);
        self.closed = closed;
    }

    /// Поправка до активного часу в БД за [day_start, now]: те, чого там ще немає.
    /// `last_flush` — коли востаннє писали (відкритий рядок у БД має end = last_flush).
    /// Може бути від'ємною: якщо неактивність або зміну заголовка визначено заднім числом,
    /// рядок у БД довший за справжній відрізок, і віджет має показати менше вже зараз,
    /// а не стрибнути назад після наступного пакета.
    pub fn unflushed_active_ms(&self, now: i64, day_start: i64, last_flush: i64) -> i64 {
        let span = |a: i64, b: i64| (b - a.max(day_start)).max(0);
        let cur = self.cur.iter().map(|c| {
            let mut c = c.clone();
            c.end_ms = now;
            c
        });
        self.closed
            .iter()
            .cloned()
            .chain(cur)
            .filter(|s| s.kind == Kind::Active)
            .map(|s| {
                let real = span(s.start_ms, s.end_ms);
                if s.id.is_some() {
                    real - span(s.start_ms, last_flush)
                } else {
                    real
                }
            })
            .sum()
    }

    /// Тихий час: частина поточного активного відрізка після останнього введення.
    /// Якщо тиша дотягне до порогу неактивності, саме цей шматок і буде вирізано заднім
    /// числом. Тому віджет його не показує: лічильник стоїть, поки немає введення,
    /// і доганяє, коли людина повертається раніше. Назад він не відкочується.
    /// Для зустрічей (Teams, Zoom, Meet) тиші не буває.
    pub fn quiet_ms(&self, now: i64, last_input: i64, day_start: i64) -> i64 {
        if self.kind() != Kind::Active || self.fg.as_ref().is_some_and(|f| f.meeting) {
            return 0;
        }
        let Some(c) = self.cur.as_ref().filter(|c| c.kind == Kind::Active) else { return 0 };
        (now - last_input.min(now).max(self.edge).max(c.start_ms).max(day_start)).max(0)
    }

    // ---------- внутрішнє ----------

    fn cur_start(&self) -> i64 {
        self.cur.as_ref().map_or(i64::MIN, |c| c.start_ms)
    }

    fn transition(&mut self, now: i64, f: impl FnOnce(&mut Tracker)) {
        let before = self.kind();
        f(self);
        let after = self.kind();
        if before != after {
            self.close_cur(now);
            self.reopen(now, after, Reason::Resume);
        }
    }

    fn reopen(&mut self, at: i64, kind: Kind, reason: Reason) {
        match kind {
            Kind::Active => self.open_active(at, reason),
            k => self.open_plain(at, k),
        }
    }

    fn split_cur_at_midnights(&mut self, upto: i64) {
        loop {
            let Some(c) = self.cur.as_ref() else { return };
            let boundary = next_local_midnight(c.start_ms, c.tz_min);
            if boundary >= upto {
                return;
            }
            let mut piece = self.cur.take().unwrap();
            let mut rest = piece.clone();
            piece.end_ms = boundary;
            rest.id = None;
            rest.start_ms = boundary;
            rest.reason = Reason::Split;
            self.edge = self.edge.max(boundary);
            self.closed.push(piece);
            self.cur = Some(rest);
        }
    }

    fn close_cur(&mut self, at: i64) {
        self.split_cur_at_midnights(at);
        let Some(mut s) = self.cur.take() else {
            self.edge = self.edge.max(at);
            return;
        };
        s.end_ms = at.max(s.start_ms);
        self.edge = s.end_ms;
        if s.kind == Kind::Active && s.id.is_none() && s.dur() < self.cfg.min_segment_ms {
            // Короткий відрізок не зберігаємо: його час і «перемикання» успадкує наступний.
            let reason = match self.carry {
                Some((_, Reason::Switch)) => Reason::Switch,
                _ => s.reason,
            };
            let start = self.carry.map_or(s.start_ms, |(c, _)| c.min(s.start_ms));
            self.carry = Some((start, reason));
            return;
        }
        if s.kind != Kind::Active {
            self.carry = None;
        }
        self.closed.push(s);
    }

    fn open_plain(&mut self, at: i64, kind: Kind) {
        self.carry = None;
        self.edge = at;
        self.cur = Some(Segment {
            id: None,
            start_ms: at,
            end_ms: at,
            tz_min: self.tz,
            kind,
            reason: Reason::Resume,
            exe: None,
            title: None,
        });
    }

    fn open_active(&mut self, at: i64, reason: Reason) {
        let carry = self.carry.take();
        let Some(fg) = self.fg.as_ref().filter(|f| !f.excluded) else {
            self.edge = self.edge.max(at);
            return;
        };
        let title = if self.cfg.store_titles { fg.title.clone() } else { None };
        let (start, reason) = match carry {
            Some((s, r)) if s <= at => (s, if r == Reason::Switch { Reason::Switch } else { reason }),
            _ => (at, reason),
        };
        // Повернулися в те саме вікно після короткого відволікання (Alt+Tab туди й назад):
        // продовжуємо попередній відрізок замість нового.
        if carry.is_some() {
            let tz = self.tz;
            let same = |last: &mut Segment| {
                last.kind == Kind::Active
                    && last.end_ms == start
                    && last.exe.as_deref() == Some(fg.exe.as_str())
                    && last.title == title
                    && last.tz_min == tz
            };
            if let Some(mut s) = self.closed.pop_if(same) {
                s.end_ms = at;
                self.cur = Some(s);
                return;
            }
        }
        self.edge = self.edge.max(start);
        self.cur = Some(Segment {
            id: None,
            start_ms: start,
            end_ms: at,
            tz_min: self.tz,
            kind: Kind::Active,
            reason,
            exe: Some(fg.exe.clone()),
            title,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time::{day_start_utc, local_day, parse_date, DAY, HOUR, MIN, SEC};

    const TZ: i32 = 120; // Київ взимку

    fn win(exe: &str, title: &str) -> FgWindow {
        FgWindow { exe: exe.into(), title: Some(title.into()), excluded: false, meeting: false }
    }

    /// Початок 22.12.2026 о 09:00 за Києвом.
    fn t0() -> i64 {
        day_start_utc(parse_date("2026-12-22").unwrap(), TZ) + 9 * HOUR
    }

    struct Sim {
        t: Tracker,
        now: i64,
        mono: i64,
        last_input: i64,
        out: Vec<Segment>,
    }

    impl Sim {
        fn new() -> Sim {
            let now = t0();
            Sim { t: Tracker::new(TrackerConfig::default(), now, 0, TZ, None), now, mono: 0, last_input: now, out: vec![] }
        }
        /// Час іде, людина працює (є введення).
        fn work(&mut self, ms: i64) {
            self.advance(ms, true);
        }
        /// Час іде без введення.
        fn wait(&mut self, ms: i64) {
            self.advance(ms, false);
        }
        fn advance(&mut self, ms: i64, input: bool) {
            let step = 10 * SEC;
            let mut left = ms;
            while left > 0 {
                let d = left.min(step);
                self.now += d;
                self.mono += d;
                left -= d;
                if input {
                    self.last_input = self.now;
                }
                self.t.on_tick(self.now, self.mono, self.t.tz(), self.last_input);
            }
        }
        fn fg(&mut self, exe: &str, title: &str) {
            self.last_input = self.now;
            self.t.on_foreground(self.now, win(exe, title));
        }
        fn flush(&mut self) {
            let b = self.t.take_flush(self.now);
            self.out.extend(b.closed);
        }
        fn finish(mut self) -> Vec<Segment> {
            self.t.shutdown(self.now);
            self.flush();
            self.out
        }
    }

    fn summary(segs: &[Segment]) -> Vec<(Kind, Option<&str>, i64)> {
        segs.iter().map(|s| (s.kind, s.exe.as_deref(), s.dur() / SEC)).collect()
    }

    #[test]
    fn switching_windows() {
        let mut s = Sim::new();
        s.fg("WINWORD.EXE", "ТЗ.docx");
        s.work(10 * MIN);
        s.fg("chrome.exe", "Confluence");
        s.work(5 * MIN);
        let out = s.finish();
        assert_eq!(summary(&out), vec![(Kind::Active, Some("WINWORD.EXE"), 600), (Kind::Active, Some("chrome.exe"), 300)]);
        assert_eq!(out[1].reason, Reason::Switch);
        assert_eq!(out[0].end_ms, out[1].start_ms);
    }

    #[test]
    fn alt_tab_glance_is_merged() {
        let mut s = Sim::new();
        s.fg("WINWORD.EXE", "ТЗ.docx");
        s.work(MIN);
        s.fg("explorer.exe", "Перемикання завдань");
        s.now += 400; // 0,4 с у перемикачі
        s.fg("WINWORD.EXE", "ТЗ.docx");
        s.work(MIN);
        let out = s.finish();
        assert_eq!(summary(&out), vec![(Kind::Active, Some("WINWORD.EXE"), 120)]);
    }

    #[test]
    fn short_segment_time_goes_to_next() {
        let mut s = Sim::new();
        s.fg("WINWORD.EXE", "a");
        s.work(MIN);
        s.fg("explorer.exe", "x");
        s.now += 300;
        s.fg("EXCEL.EXE", "b");
        s.work(MIN);
        let out = s.finish();
        assert_eq!(out.len(), 2);
        assert_eq!(out[1].exe.as_deref(), Some("EXCEL.EXE"));
        assert_eq!(out[1].start_ms, out[0].end_ms);
        assert_eq!(out[1].reason, Reason::Switch);
    }

    #[test]
    fn idle_closes_retroactively_and_resumes_at_input() {
        let mut s = Sim::new();
        s.fg("WINWORD.EXE", "ТЗ.docx");
        s.work(10 * MIN);
        let last = s.now;
        s.wait(5 * MIN); // поріг 3 хв
        assert_eq!(s.t.status(), Status::Idle { since_ms: last });
        // Перше введення через 10 с після кінця очікування.
        s.work(MIN);
        let out = s.finish();
        assert_eq!(
            summary(&out),
            vec![(Kind::Active, Some("WINWORD.EXE"), 600), (Kind::Idle, None, 310), (Kind::Active, Some("WINWORD.EXE"), 50),]
        );
        assert_eq!(out[0].end_ms, last);
        assert_eq!(out[2].reason, Reason::Resume);
    }

    #[test]
    fn meeting_is_not_idle() {
        let mut s = Sim::new();
        s.t.on_foreground(s.now, FgWindow { exe: "ms-teams.exe".into(), title: None, excluded: false, meeting: true });
        s.wait(40 * MIN);
        assert_eq!(s.t.status(), Status::Active);
        let out = s.finish();
        assert_eq!(summary(&out), vec![(Kind::Active, Some("ms-teams.exe"), 2400)]);
    }

    #[test]
    fn lock_and_unlock() {
        let mut s = Sim::new();
        s.fg("WINWORD.EXE", "ТЗ.docx");
        s.work(MIN);
        s.t.on_lock(s.now);
        s.wait(20 * MIN);
        s.t.on_unlock(s.now);
        s.work(MIN);
        let out = s.finish();
        assert_eq!(
            summary(&out),
            vec![(Kind::Active, Some("WINWORD.EXE"), 60), (Kind::Away, None, 1200), (Kind::Active, Some("WINWORD.EXE"), 60)]
        );
    }

    #[test]
    fn sleep_with_notifications() {
        let mut s = Sim::new();
        s.fg("WINWORD.EXE", "ТЗ.docx");
        s.work(MIN);
        s.t.on_suspend(s.now);
        s.flush();
        // Під час сну монотонний годинник стоїть, а стінний іде.
        s.now += 2 * HOUR;
        s.t.on_resume(s.now, s.mono);
        s.work(MIN);
        let out = s.finish();
        assert_eq!(
            summary(&out),
            vec![(Kind::Active, Some("WINWORD.EXE"), 60), (Kind::Away, None, 7200), (Kind::Active, Some("WINWORD.EXE"), 60)]
        );
    }

    #[test]
    fn sleep_without_notification_is_detected() {
        let mut s = Sim::new();
        s.fg("WINWORD.EXE", "ТЗ.docx");
        s.work(MIN);
        let before = s.now;
        // Повідомлення не прийшло: просто стрибок стінного годинника.
        s.now += HOUR;
        s.last_input = s.now;
        s.t.on_tick(s.now, s.mono, TZ, s.last_input);
        s.work(MIN);
        let out = s.finish();
        assert_eq!(out[0].end_ms, before);
        assert_eq!(out[1].kind, Kind::Away);
        assert_eq!(out[1].dur(), HOUR);
        assert_eq!(out[2].kind, Kind::Active);
        assert_eq!(out[2].dur(), MIN);
    }

    #[test]
    fn midnight_splits_segment() {
        let mut s = Sim::new();
        let day = local_day(s.now, TZ);
        s.now = day_start_utc(day + 1, TZ) - 10 * MIN; // 23:50
        s.last_input = s.now;
        s.t = Tracker::new(TrackerConfig::default(), s.now, s.mono, TZ, None);
        s.fg("WINWORD.EXE", "ТЗ.docx");
        s.work(20 * MIN); // до 00:10
        let out = s.finish();
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].end_ms, day_start_utc(day + 1, TZ));
        assert_eq!(out[1].start_ms, day_start_utc(day + 1, TZ));
        assert_eq!(local_day(out[0].start_ms, TZ), day);
        assert_eq!(local_day(out[1].start_ms, TZ), day + 1);
        assert_eq!(out[0].dur(), 10 * MIN);
        assert_eq!(out[1].dur(), 10 * MIN);
        assert_eq!(out[1].reason, Reason::Split);
    }

    #[test]
    fn midnight_split_also_when_closed_by_switch() {
        let mut s = Sim::new();
        let day = local_day(s.now, TZ);
        s.now = day_start_utc(day + 1, TZ) - 5 * SEC; // 23:59:55
        s.t = Tracker::new(TrackerConfig::default(), s.now, s.mono, TZ, None);
        s.fg("WINWORD.EXE", "a");
        s.now += 8 * SEC; // 00:00:03, таймер ще не спрацював
        s.fg("EXCEL.EXE", "b");
        s.work(MIN);
        let out = s.finish();
        assert_eq!(out[0].end_ms, day_start_utc(day + 1, TZ));
        assert_eq!(out[1].exe.as_deref(), Some("WINWORD.EXE"));
        assert_eq!(out[1].start_ms, day_start_utc(day + 1, TZ));
    }

    #[test]
    fn timezone_change_splits_and_keeps_utc() {
        let mut s = Sim::new();
        s.fg("WINWORD.EXE", "ТЗ.docx");
        s.work(10 * MIN);
        let change = s.now;
        s.t.on_time_changed(s.now, s.mono, 60); // переїхали в UTC+1
        s.work(10 * MIN);
        let out = s.finish();
        assert_eq!(out.len(), 2);
        assert_eq!((out[0].tz_min, out[1].tz_min), (120, 60));
        assert_eq!(out[0].end_ms, change);
        assert_eq!(out[1].start_ms, change);
        assert_eq!(out[0].dur() + out[1].dur(), 20 * MIN);
    }

    #[test]
    fn dst_change_detected_on_tick() {
        let mut s = Sim::new();
        s.fg("WINWORD.EXE", "ТЗ.docx");
        s.work(MIN);
        s.now += 10 * SEC;
        s.mono += 10 * SEC;
        s.last_input = s.now;
        s.t.on_tick(s.now, s.mono, 180, s.last_input);
        s.work(MIN);
        let out = s.finish();
        assert_eq!(out.len(), 2);
        assert_eq!(out[1].tz_min, 180);
    }

    #[test]
    fn pause_records_nothing_about_windows() {
        let mut s = Sim::new();
        s.fg("WINWORD.EXE", "ТЗ.docx");
        s.work(MIN);
        s.t.pause(s.now);
        s.fg("chrome.exe", "Особисте");
        s.work(10 * MIN);
        assert!(matches!(s.t.status(), Status::Paused { .. }));
        s.t.unpause(s.now);
        s.work(MIN);
        let out = s.finish();
        assert_eq!(
            summary(&out),
            vec![(Kind::Active, Some("WINWORD.EXE"), 60), (Kind::Paused, None, 600), (Kind::Active, Some("chrome.exe"), 60)]
        );
    }

    #[test]
    fn excluded_window_leaves_gap() {
        let mut s = Sim::new();
        s.fg("WINWORD.EXE", "ТЗ.docx");
        s.work(MIN);
        s.last_input = s.now;
        s.t.on_foreground(
            s.now,
            FgWindow { exe: "KeePass.exe".into(), title: Some("db".into()), excluded: true, meeting: false },
        );
        assert_eq!(s.t.status(), Status::Excluded);
        s.work(5 * MIN);
        s.fg("WINWORD.EXE", "ТЗ.docx");
        s.work(MIN);
        let out = s.finish();
        assert_eq!(summary(&out), vec![(Kind::Active, Some("WINWORD.EXE"), 60), (Kind::Active, Some("WINWORD.EXE"), 60)]);
        assert_eq!(out[1].start_ms - out[0].end_ms, 5 * MIN);
    }

    #[test]
    fn title_changes_split_unless_titles_disabled() {
        let mut s = Sim::new();
        s.fg("chrome.exe", "Пошта");
        s.work(MIN);
        s.t.on_title(s.now, Some("Confluence".into()), false, false);
        s.work(MIN);
        let out = s.finish();
        assert_eq!(out.len(), 2);
        assert_eq!(out[1].reason, Reason::Title);
        assert_eq!(out[1].title.as_deref(), Some("Confluence"));

        let mut s = Sim::new();
        s.t.cfg.store_titles = false;
        s.fg("chrome.exe", "Пошта");
        s.work(MIN);
        s.t.on_title(s.now, Some("Confluence".into()), false, false);
        s.work(MIN);
        let out = s.finish();
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].title, None);
    }

    #[test]
    fn title_to_excluded_and_back() {
        let mut s = Sim::new();
        s.fg("chrome.exe", "Пошта");
        s.work(MIN);
        s.t.on_title(s.now, Some("Приват24".into()), true, false);
        s.work(MIN);
        s.t.on_title(s.now, Some("Пошта".into()), false, false);
        s.work(MIN);
        let out = s.finish();
        assert_eq!(out.len(), 2);
        assert!(out.iter().all(|x| x.title.as_deref() == Some("Пошта")));
    }

    #[test]
    fn crash_recovery_loses_at_most_one_batch() {
        use crate::db::{count_open, Db};
        let mut db = Db::open_memory().unwrap();
        let mut s = Sim::new();
        s.fg("WINWORD.EXE", "ТЗ.docx");
        // Пакет раз на 15 с, 2 хв роботи.
        for _ in 0..8 {
            s.work(15 * SEC);
            let b = s.t.take_flush(s.now);
            let id = db.write_batch(&b.closed, b.open.as_ref(), &[]).unwrap();
            s.t.set_open_id(id);
        }
        let flushed_at = s.now;
        s.work(10 * SEC); // ці 10 с не встигли записатися
        drop(s); // аварія
        assert_eq!(count_open(&db).unwrap(), 1);
        db.recover_open().unwrap();
        assert_eq!(count_open(&db).unwrap(), 0);
        let segs = db.segments_overlapping(0, i64::MAX).unwrap();
        assert_eq!(segs.len(), 1);
        assert_eq!(segs[0].end_ms, flushed_at);
        assert_eq!(segs[0].dur(), 2 * MIN);
    }

    #[test]
    fn delete_during_open_segment_is_not_written_back() {
        // Так робить збирач на команду кімнати «delete»: розрізати, записати закрите, видалити.
        use crate::db::Db;
        let mut db = Db::open_memory().unwrap();
        let mut s = Sim::new();
        s.fg("WINWORD.EXE", "ТЗ.docx");
        let start = s.now;
        s.work(5 * MIN);
        let b = s.t.take_flush(s.now);
        let id = db.write_batch(&b.closed, b.open.as_ref(), &[]).unwrap();
        s.t.set_open_id(id);
        s.work(MIN);
        s.t.split_now(s.now);
        let b = s.t.take_flush(s.now);
        db.write_batch(&b.closed, None, &[]).unwrap();
        db.delete_range(start, s.now).unwrap();
        assert!(db.segments_overlapping(0, i64::MAX).unwrap().is_empty());
        // Робота триває: наступний пакет пише лише новий час.
        s.work(2 * MIN);
        let b = s.t.take_flush(s.now);
        db.write_batch(&b.closed, b.open.as_ref(), &[]).unwrap();
        let segs = db.segments_overlapping(0, i64::MAX).unwrap();
        assert_eq!(segs.len(), 1);
        assert_eq!(segs[0].dur(), 2 * MIN);
    }

    #[test]
    fn unflushed_active_counts_only_new_time() {
        let mut s = Sim::new();
        s.fg("WINWORD.EXE", "a");
        s.work(MIN);
        let b = s.t.take_flush(s.now);
        assert!(b.open.is_some());
        s.t.set_open_id(Some(1));
        let flushed = s.now;
        s.work(20 * SEC);
        assert_eq!(s.t.unflushed_active_ms(s.now, 0, flushed), 20 * SEC);
    }

    #[test]
    fn counter_stands_still_without_input_and_never_goes_back() {
        let mut s = Sim::new();
        s.fg("WINWORD.EXE", "ТЗ.docx");
        s.work(10 * MIN);
        let shown = |s: &Sim| s.t.unflushed_active_ms(s.now, 0, 0) - s.t.quiet_ms(s.now, s.last_input, 0);
        assert_eq!(shown(&s), 10 * MIN);
        s.wait(2 * MIN); // читає, не торкаючись миші: лічильник стоїть
        assert_eq!(shown(&s), 10 * MIN);
        s.work(10 * SEC); // повернувся раніше за 3 хв: ці 2 хв зараховані
        assert_eq!(shown(&s), 12 * MIN + 10 * SEC);
        s.wait(2 * MIN);
        assert_eq!(shown(&s), 12 * MIN + 10 * SEC);
        s.wait(2 * MIN); // поріг неактивності: вирізано рівно те, чого лічильник не показував
        assert_eq!(s.t.kind(), Kind::Idle);
        assert_eq!(shown(&s), 12 * MIN + 10 * SEC);
        // На зустрічі тиші немає.
        s.fg("ms-teams.exe", "Нарада");
        s.t.on_title(s.now, Some("Нарада".into()), false, true);
        s.wait(2 * MIN);
        assert_eq!(s.t.quiet_ms(s.now, s.last_input, 0), 0);
    }

    #[test]
    fn title_changed_while_idle_does_not_count_twice() {
        let mut s = Sim::new();
        s.fg("chrome.exe", "a");
        s.work(MIN);
        s.wait(5 * MIN); // неактивність з 1-ї хвилини
        let changed = s.now; // заголовок змінився, збирач чекає, поки устоїться
        s.now += 500;
        s.last_input = s.now; // людина повернулася
        s.work(10 * SEC);
        s.t.on_title(changed, Some("b".into()), false, false);
        s.work(MIN);
        let out = s.finish();
        for w in out.windows(2) {
            assert_eq!(w[0].end_ms, w[1].start_ms, "{:?}", summary(&out));
        }
        let active: i64 = out.iter().filter(|x| x.kind == Kind::Active).map(|x| x.dur()).sum();
        assert_eq!(active, 2 * MIN); // хвилина до неактивності й хвилина після повернення
    }

    /// Те, що показує віджет (БД на момент останнього пакета + ще не записане), має збігатися
    /// з тим, що ляже в БД; відрізки мають покривати весь час без дір і перекриттів.
    /// Випадкова послідовність: перемикання, швидкі Alt+Tab, заголовки, винятки, неактивність,
    /// блокування, пауза, сон без повідомлення, північ.
    #[test]
    fn widget_total_matches_db_on_random_day() {
        use crate::db::Db;
        for seed in 1..=40u64 {
            let mut rng = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15);
            let mut next = move |n: u64| {
                rng ^= rng << 13;
                rng ^= rng >> 7;
                rng ^= rng << 17;
                rng % n
            };
            let mut db = Db::open_memory().unwrap();
            let mut s = Sim::new();
            s.now += 14 * HOUR + 30 * MIN; // 23:30, щоб перейти через північ
            s.last_input = s.now;
            s.t = Tracker::new(TrackerConfig::default(), s.now, 0, TZ, None);
            let start = s.now;
            let mut last_flush = s.now;
            let mut had_excluded = false;
            let mut last_fg = s.now; // збирач скидає очікування заголовка при перемиканні вікна
            let mut shown_before: Option<(i64, i64)> = None; // (день, показано з урахуванням тиші)
            let apps = ["WINWORD.EXE", "chrome.exe", "EXCEL.EXE", "explorer.exe"];
            for _ in 0..600 {
                match next(12) {
                    0..=2 => {
                        let exe = apps[next(4) as usize];
                        s.fg(exe, &format!("t{}", next(3)));
                        last_fg = s.now;
                    }
                    3 => {
                        // Швидкий погляд в інше вікно й назад.
                        let back = s.t.foreground().cloned();
                        s.fg("explorer.exe", "Перемикання завдань");
                        s.now += next(900) as i64;
                        if let Some(b) = back {
                            s.last_input = s.now;
                            s.t.on_foreground(s.now, b);
                        }
                        last_fg = s.now;
                    }
                    4 => {
                        let t = Some(format!("t{}", next(3)));
                        let ex = next(10) == 0;
                        had_excluded |= ex;
                        let at = (s.now - next(2000) as i64).max(last_fg);
                        s.t.on_title(at, t, ex, false);
                        last_fg = s.now;
                    }
                    5 => s.wait((next(300) as i64 + 1) * SEC),
                    6 => {
                        s.t.on_lock(s.now);
                        s.wait((next(120) as i64 + 1) * SEC);
                        s.t.on_unlock(s.now);
                        s.last_input = s.now;
                    }
                    7 => {
                        if s.t.is_paused() {
                            s.t.unpause(s.now);
                        } else {
                            s.t.pause(s.now);
                        }
                    }
                    8 if next(20) == 0 => {
                        // Сон без повідомлення: стінний годинник стрибнув, монотонний — ні.
                        s.now += (next(600) as i64 + 60) * SEC;
                        // Прострочений таймер збирача спрацьовує одразу після пробудження.
                        s.t.on_tick(s.now, s.mono, TZ, s.last_input);
                    }
                    _ => s.work((next(90) as i64 + 1) * SEC),
                }
                // Лічильник у віджеті не відкочується. Виняток — до 2 с, коли вікно заднім числом
                // виявилося у винятках: такий час справді не рахується.
                {
                    let day = local_day(s.now, TZ);
                    let ds = day_start_utc(day, TZ);
                    let shown = db.active_ms_between(ds, ds + DAY).unwrap() + s.t.unflushed_active_ms(s.now, ds, last_flush)
                        - s.t.quiet_ms(s.now, s.last_input, ds);
                    if let Some((d, before)) = shown_before {
                        if d == day {
                            assert!(shown >= before - 2 * SEC, "seed {seed}: лічильник відкотився з {before} до {shown} мс");
                        }
                    }
                    shown_before = Some((day, shown));
                }
                // Пакет кожні ~15 с, як у збирача.
                if s.now - last_flush >= 15 * SEC || next(5) == 0 {
                    let day = local_day(s.now, TZ);
                    let ds = day_start_utc(day, TZ);
                    let shown = db.active_ms_between(ds, ds + DAY).unwrap() + s.t.unflushed_active_ms(s.now, ds, last_flush);
                    let b = s.t.take_flush(s.now);
                    let id = db.write_batch(&b.closed, b.open.as_ref(), &[]).unwrap();
                    s.t.set_open_id(id);
                    last_flush = s.now;
                    let stored = db.active_ms_between(ds, ds + DAY).unwrap();
                    assert_eq!(shown, stored, "seed {seed}: віджет показав {shown} мс, у БД {stored} мс");
                }
            }
            s.t.shutdown(s.now);
            let b = s.t.take_flush(s.now);
            db.write_batch(&b.closed, None, &[]).unwrap();
            let segs = db.segments_overlapping(0, i64::MAX).unwrap();
            let mut end = start;
            for x in &segs {
                assert!(x.start_ms >= end, "seed {seed}: перекриття {x:?}");
                // Діра можлива лише там, де було вікно з винятків.
                assert!(had_excluded || x.start_ms == end, "seed {seed}: діра {} мс перед {x:?}", x.start_ms - end);
                end = x.end_ms;
            }
            assert!(end <= s.now);
        }
    }

    #[test]
    fn paused_survives_restart() {
        let now = t0();
        let t = Tracker::new(TrackerConfig::default(), now, 0, TZ, Some(now - HOUR));
        assert_eq!(t.status(), Status::Paused { since_ms: now - HOUR });
        assert_eq!(t.current().unwrap().kind, Kind::Paused);
    }
}
