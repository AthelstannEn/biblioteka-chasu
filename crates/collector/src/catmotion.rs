//! Коли й який кадр кота показати у віджеті (макет «Анімації кота», v.0.4).
//!
//! Чиста логіка без Windows: стан, режим і час на вході; кадр і момент наступної зміни на
//! виході. Між рухами таймера немає взагалі: наступне пробудження — початок наступного руху.
//! Кожен кадр триває щонайменше FRAME_MIN_MS, тож не більше 10 кадрів за секунду.
//! Кіт лише показує стан, а на облік не впливає: сюди нічого не повертається в трекер.

use chas_core::settings::CatMotion;

/// Найкоротший кадр: 100 мс = 10 кадрів/с.
pub const FRAME_MIN_MS: u32 = 100;
/// Кліпання (зрідка — вухо) раз на 4–8 с, поки ви активні.
const BLINK_EVERY: (u32, u32) = (4_000, 8_000);
/// Хвіст раз на 8–15 с.
const TAIL_EVERY: (u32, u32) = (8_000, 15_000);
/// Крок дихання сплячого кота (макет: 3,6 с на три кроки, туди й назад).
const BREATH_STEP_MS: u32 = 1_200;
/// Лапи: зміна кожні 330 мс (3 кадри/с), поки друк чи кліки були не давніше за 1,5 с.
const PAW_STEP_MS: u32 = 330;
const TYPING_HOLD_MS: i64 = 1_500;
/// Нагорода: книга після 30 хв фокусу, 3 с.
pub const REWARD_AFTER_MS: i64 = 30 * 60_000;

/// Кадр кота. Однаковий набір для обох розмірів віджета; у згорнутому деякі кадри
/// збігаються (вухо — як звичайний, хвіст — нахил голови, лапи — кивок).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Frame {
    /// Спить; 0–3 — крок дихання.
    Sleep(u8),
    Awake,
    /// 1 — напівзаплющені, 2 — заплющені.
    Blink(u8),
    Ear,
    /// 0–6 — кути хвоста по черзі.
    Tail(u8),
    /// 0 — ліва лапа вгорі, 1 — права.
    Paw(u8),
    /// Засинає: 0, 1 — сідає нижче, 2 — уже лежить, трохи витягнутий.
    FallAsleep(u8),
    /// Прокидається: 0 — присів, 1 — потягнувся.
    WakeUp(u8),
    /// З книгою: 0 — сидить, 1 — підскочив.
    Joy(u8),
}

impl Frame {
    /// Усі кадри, які може показати режим (для атласу).
    pub fn all(mode: CatMotion) -> Vec<Frame> {
        let mut v = vec![Frame::Awake, Frame::Sleep(0)];
        if mode == CatMotion::Still {
            return v;
        }
        v.extend((1..4).map(Frame::Sleep));
        v.extend([Frame::Blink(1), Frame::Blink(2), Frame::Ear]);
        v.extend((0..7).map(Frame::Tail));
        v.extend((0..3).map(Frame::FallAsleep));
        v.extend((0..2).map(Frame::WakeUp));
        v.extend((0..2).map(Frame::Joy));
        if mode == CatMotion::Lively {
            v.extend((0..2).map(Frame::Paw));
        }
        v
    }
}

/// Кути хвоста за макетом (cm-tail) і скільки триває кожен.
pub const TAIL_DEG: [f32; 7] = [7.0, 15.0, 7.0, -5.0, -10.0, -4.0, 5.0];
const TAIL_MS: [u32; 7] = [120, 180, 120, 180, 180, 180, 180];

pub struct Motion {
    mode: CatMotion,
    running: bool,
    awake: bool,
    frame: Frame,
    /// Рух, що йде: кадри й тривалості; `pos` — поточний кадр, `until` — коли змінити.
    seq: Vec<(Frame, u32)>,
    pos: usize,
    until: i64,
    /// Що робить рух, щоб після нього знати, куди повертатися.
    kind: Kind,
    next_blink: i64,
    next_tail: i64,
    breath: u8,
    breath_up: bool,
    last_typing: i64,
    rng: u64,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    None,
    Once,
    Breath,
    Paws,
}

impl Motion {
    pub fn new(mode: CatMotion, seed: u64) -> Motion {
        Motion {
            mode,
            running: false,
            awake: true,
            frame: Frame::Awake,
            seq: Vec::new(),
            pos: 0,
            until: 0,
            kind: Kind::None,
            next_blink: 0,
            next_tail: 0,
            breath: 0,
            breath_up: true,
            last_typing: i64::MIN / 2,
            rng: seed | 1,
        }
    }

    pub fn frame(&self) -> Frame {
        self.frame
    }

    pub fn mode(&self) -> CatMotion {
        self.mode
    }

    fn base(&self) -> Frame {
        if self.awake {
            Frame::Awake
        } else {
            Frame::Sleep(0)
        }
    }

    fn animated(&self) -> bool {
        self.running && self.mode != CatMotion::Still
    }

    /// Коли розбудити: момент наступної зміни кадру або None — таймер не потрібен.
    pub fn next_due(&self) -> Option<i64> {
        if !self.animated() {
            return None;
        }
        if self.kind != Kind::None {
            return Some(self.until);
        }
        if self.awake {
            Some(self.next_blink.min(self.next_tail))
        } else {
            None
        }
    }

    fn rand(&mut self, (lo, hi): (u32, u32)) -> i64 {
        // xorshift64: інтервали мають бути випадкові, але тести — відтворювані.
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 7;
        self.rng ^= self.rng << 17;
        (lo + (self.rng % (hi - lo + 1) as u64) as u32) as i64
    }

    fn start(&mut self, now: i64, kind: Kind, seq: Vec<(Frame, u32)>) {
        debug_assert!(seq.iter().all(|s| s.1 >= FRAME_MIN_MS));
        self.frame = seq[0].0;
        self.until = now + seq[0].1 as i64;
        self.seq = seq;
        self.pos = 0;
        self.kind = kind;
    }

    fn stop_motion(&mut self) {
        self.seq.clear();
        self.kind = Kind::None;
    }

    /// Спокій між рухами: базова поза, наступні кліпання й хвіст, а сплячому — дихання.
    fn rest(&mut self, now: i64) {
        self.stop_motion();
        self.frame = self.base();
        if !self.animated() {
            return;
        }
        if self.awake {
            self.next_blink = now + self.rand(BLINK_EVERY);
            // Хвіст, що настав посеред іншого руху, — одразу після нього, з короткою паузою.
            self.next_tail = self.next_tail.max(now + 400);
        } else {
            self.breath = 0;
            self.breath_up = true;
            self.kind = Kind::Breath;
            self.until = now + BREATH_STEP_MS as i64;
        }
    }

    /// Чи можна рухатися взагалі: віджет видно, екран не заблоковано, немає повноекранної
    /// програми, економії заряду, а ефекти анімації Windows увімкнено. Інакше — повна зупинка.
    /// Повертає true, якщо кадр змінився.
    pub fn set_running(&mut self, now: i64, on: bool) -> bool {
        if on == self.running {
            return false;
        }
        let before = self.frame;
        self.running = on;
        self.rest(now);
        if on {
            self.next_tail = now + self.rand(TAIL_EVERY);
        }
        before != self.frame
    }

    pub fn set_mode(&mut self, now: i64, mode: CatMotion) -> bool {
        if mode == self.mode {
            return false;
        }
        let before = self.frame;
        self.mode = mode;
        self.rest(now);
        before != self.frame
    }

    /// Стан запису змінився: засинає (неактивність, пауза) чи прокидається.
    pub fn set_awake(&mut self, now: i64, awake: bool) -> bool {
        if awake == self.awake {
            return false;
        }
        let before = self.frame;
        self.awake = awake;
        if !self.animated() {
            self.rest(now);
        } else if awake {
            self.start(now, Kind::Once, vec![(Frame::WakeUp(0), 140), (Frame::WakeUp(1), 210)]);
            self.next_tail = now + self.rand(TAIL_EVERY);
        } else {
            self.start(
                now,
                Kind::Once,
                vec![(Frame::FallAsleep(0), 140), (Frame::FallAsleep(1), 140), (Frame::FallAsleep(2), 140)],
            );
        }
        before != self.frame
    }

    /// Ви друкуєте чи клацаєте (лише «Жвавий»): кіт перебирає лапами.
    pub fn typing(&mut self, now: i64) -> bool {
        self.last_typing = now;
        if self.mode != CatMotion::Lively || !self.animated() || !self.awake || self.kind != Kind::None {
            return false;
        }
        self.start(now, Kind::Paws, vec![(Frame::Paw(0), PAW_STEP_MS), (Frame::Paw(1), PAW_STEP_MS)]);
        true
    }

    /// 30 хв фокусу: кіт приносить книгу й мружиться, 3 с.
    pub fn reward(&mut self, now: i64) -> bool {
        if !self.animated() || !self.awake {
            return false;
        }
        let before = self.frame;
        // За макетом (cm-joy): двічі підстрибує, далі сидить із книгою до кінця трьох секунд.
        self.start(
            now,
            Kind::Once,
            vec![(Frame::Joy(0), 300), (Frame::Joy(1), 180), (Frame::Joy(0), 180), (Frame::Joy(1), 180), (Frame::Joy(0), 2_160)],
        );
        before != self.frame
    }

    /// Час настав (таймер). Повертає true, якщо кадр змінився.
    pub fn advance(&mut self, now: i64) -> bool {
        if !self.animated() {
            return false;
        }
        let before = self.frame;
        match self.kind {
            Kind::Once | Kind::Paws if now >= self.until => {
                self.pos += 1;
                if self.pos >= self.seq.len() && self.kind == Kind::Paws && now - self.last_typing < TYPING_HOLD_MS {
                    self.pos = 0;
                }
                if self.pos < self.seq.len() {
                    self.frame = self.seq[self.pos].0;
                    self.until = now + self.seq[self.pos].1 as i64;
                } else {
                    self.rest(now);
                }
            }
            Kind::Breath if now >= self.until => {
                if self.breath_up && self.breath == 3 {
                    self.breath_up = false;
                } else if !self.breath_up && self.breath == 0 {
                    self.breath_up = true;
                }
                self.breath = if self.breath_up { self.breath + 1 } else { self.breath - 1 };
                self.frame = Frame::Sleep(self.breath);
                self.until = now + BREATH_STEP_MS as i64;
            }
            Kind::None if self.awake => {
                if now >= self.next_tail && self.next_tail <= self.next_blink {
                    self.start(
                        now,
                        Kind::Once,
                        TAIL_DEG.iter().enumerate().map(|(i, _)| (Frame::Tail(i as u8), TAIL_MS[i])).collect(),
                    );
                    self.next_tail = now + self.rand(TAIL_EVERY);
                } else if now >= self.next_blink {
                    // Зрідка замість кліпання смикає вухом (макет: «а зрідка смикає вухом»).
                    if self.rand((0, 3)) == 0 {
                        self.start(now, Kind::Once, vec![(Frame::Ear, 100), (Frame::Awake, 100), (Frame::Ear, 100)]);
                    } else {
                        self.start(now, Kind::Once, vec![(Frame::Blink(1), 100), (Frame::Blink(2), 150), (Frame::Blink(1), 100)]);
                    }
                    self.next_blink = now + self.rand(BLINK_EVERY);
                }
            }
            _ => {}
        }
        before != self.frame
    }
}

/// Сесія фокусу наживо, як у метриках дня: одна полиця, а інші полиці чи неактивність до
/// FOCUS_GAP_MS між її відрізками серію не рвуть. Нагорода — один раз за серію, коли вона
/// досягла 30 хв.
#[derive(Default)]
pub struct FocusWatch {
    /// (полиця, початок серії, коли востаннє бачили, нагороду вже дано).
    run: Option<(String, i64, i64, bool)>,
    /// Інша полиця, що йде зараз, і відколи: стане новою серією, якщо перерва затягнеться.
    other: Option<(String, i64)>,
}

impl FocusWatch {
    /// `cat` — полиця поточного активного вікна або None (неактивно, пауза, виняток).
    /// Повертає true, коли саме зараз настав час нагороди.
    pub fn update(&mut self, now: i64, cat: Option<&str>) -> bool {
        let gap = chas_core::metrics::FOCUS_GAP_MS;
        let Some(cat) = cat else {
            self.other = None;
            return false;
        };
        let fresh = match &self.run {
            Some((c, _, last, _)) if c == cat => now - *last > gap,
            Some((_, _, last, _)) => now - *last > gap,
            None => true,
        };
        let same = self.run.as_ref().is_some_and(|r| r.0 == cat);
        if same && !fresh {
            if let Some(r) = self.run.as_mut() {
                r.2 = now;
            }
            self.other = None;
        } else if !same && !fresh {
            let since = match &self.other {
                Some((c, t)) if c == cat => *t,
                _ => now,
            };
            self.other = Some((cat.to_string(), since));
        } else {
            let since = match self.other.take() {
                Some((c, t)) if c == cat => t,
                _ => now,
            };
            self.run = Some((cat.to_string(), since, now, false));
        }
        match &mut self.run {
            Some((c, start, _, rewarded)) if c == cat && !*rewarded && now - *start >= REWARD_AFTER_MS => {
                *rewarded = true;
                true
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Прогнати годинник: будити лише тоді, коли просить next_due. Повертає (момент, кадр).
    fn run(m: &mut Motion, from: i64, to: i64) -> Vec<(i64, Frame)> {
        let mut out = Vec::new();
        let mut now = from;
        while let Some(due) = m.next_due() {
            if due > to {
                break;
            }
            assert!(due >= now, "таймер у минулому");
            now = due;
            if m.advance(now) {
                out.push((now, m.frame()));
            }
        }
        out
    }

    #[test]
    fn still_never_wakes() {
        let mut m = Motion::new(CatMotion::Still, 7);
        m.set_running(0, true);
        assert_eq!(m.next_due(), None);
        assert!(m.set_awake(10, false));
        assert_eq!(m.frame(), Frame::Sleep(0));
        assert_eq!(m.next_due(), None);
        assert!(!m.reward(20));
        assert!(!m.typing(30));
    }

    #[test]
    fn stopped_has_no_timer_and_shows_pose() {
        let mut m = Motion::new(CatMotion::Calm, 7);
        assert_eq!(m.next_due(), None);
        m.set_running(0, true);
        assert!(m.next_due().is_some());
        m.set_awake(100, false);
        m.set_running(200, false);
        assert_eq!(m.next_due(), None);
        assert_eq!(m.frame(), Frame::Sleep(0));
        assert!(!m.advance(10_000));
    }

    #[test]
    fn calm_awake_blinks_every_4_to_8_s_and_tail_every_8_to_15_s_without_wakeups_between() {
        let mut m = Motion::new(CatMotion::Calm, 12345);
        m.set_running(0, true);
        let frames = run(&mut m, 0, 10 * 60_000);
        // Початки рухів: кадр після базового.
        let mut starts = Vec::new();
        let mut prev = Frame::Awake;
        for &(t, f) in &frames {
            if prev == Frame::Awake && f != Frame::Awake {
                starts.push((t, f));
            }
            prev = f;
        }
        let blinks: Vec<i64> = starts.iter().filter(|s| matches!(s.1, Frame::Blink(_) | Frame::Ear)).map(|s| s.0).collect();
        let tails: Vec<i64> = starts.iter().filter(|s| matches!(s.1, Frame::Tail(_))).map(|s| s.0).collect();
        assert!(blinks.len() >= 60 && blinks.len() <= 160, "кліпань за 10 хв: {}", blinks.len());
        assert!(tails.len() >= 35 && tails.len() <= 80, "хвостів за 10 хв: {}", tails.len());
        for w in tails.windows(2) {
            assert!(w[1] - w[0] >= 8_000, "хвіст частіше ніж раз на 8 с");
        }
        // Пробуджень рівно стільки, скільки змін кадру: між рухами таймер не спрацьовує марно.
        let wakeups = frames.len();
        let per_sec = wakeups as f64 / 600.0;
        assert!(per_sec < 2.0, "у середньому {per_sec:.2} кадра/с");
    }

    #[test]
    fn no_frame_shorter_than_100_ms() {
        for mode in [CatMotion::Calm, CatMotion::Lively] {
            let mut m = Motion::new(mode, 99);
            m.set_running(0, true);
            let mut now = 0;
            let mut last_change = 0;
            for step in 0..20_000 {
                if step % 50 == 0 {
                    m.typing(now);
                }
                if step == 3_000 {
                    m.reward(now);
                }
                if step == 6_000 {
                    m.set_awake(now, false);
                }
                if step == 9_000 {
                    m.set_awake(now, true);
                }
                let Some(due) = m.next_due() else { break };
                now = due.max(now);
                if m.advance(now) {
                    assert!(now - last_change >= FRAME_MIN_MS as i64 || last_change == 0, "кадр {} мс", now - last_change);
                    last_change = now;
                }
            }
        }
    }

    #[test]
    fn asleep_breathes_slowly_and_transitions_play_once() {
        let mut m = Motion::new(CatMotion::Calm, 5);
        m.set_running(0, true);
        assert!(m.set_awake(1_000, false));
        assert_eq!(m.frame(), Frame::FallAsleep(0));
        let f = run(&mut m, 1_000, 1_000 + 420 + 6 * 1_200);
        let seq: Vec<Frame> = f.iter().map(|x| x.1).collect();
        assert_eq!(&seq[..3], &[Frame::FallAsleep(1), Frame::FallAsleep(2), Frame::Sleep(0)]);
        assert_eq!(
            &seq[3..],
            &[Frame::Sleep(1), Frame::Sleep(2), Frame::Sleep(3), Frame::Sleep(2), Frame::Sleep(1), Frame::Sleep(0)]
        );
        assert!(m.set_awake(20_000, true));
        assert_eq!(m.frame(), Frame::WakeUp(0));
        let f = run(&mut m, 20_000, 20_400);
        assert_eq!(f.iter().map(|x| x.1).collect::<Vec<_>>(), vec![Frame::WakeUp(1), Frame::Awake]);
    }

    #[test]
    fn paws_only_in_lively_and_only_while_typing() {
        let mut calm = Motion::new(CatMotion::Calm, 3);
        calm.set_running(0, true);
        assert!(!calm.typing(100));

        let mut m = Motion::new(CatMotion::Lively, 3);
        m.set_running(0, true);
        assert!(m.typing(100));
        assert_eq!(m.frame(), Frame::Paw(0));
        // Друк ще йде: лапи по черзі кожні 330 мс.
        m.typing(500);
        let f = run(&mut m, 100, 1_200);
        assert!(f.iter().take(3).all(|x| matches!(x.1, Frame::Paw(_))), "{f:?}");
        // Друк скінчився — кіт сідає й далі лише кліпає.
        let f = run(&mut m, 1_200, 4_000);
        assert!(f.iter().any(|x| x.1 == Frame::Awake));
        assert!(!f.iter().skip_while(|x| x.1 != Frame::Awake).any(|x| matches!(x.1, Frame::Paw(_))));
    }

    #[test]
    fn reward_shows_book_for_3_s_then_sits() {
        let mut m = Motion::new(CatMotion::Calm, 1);
        m.set_running(0, true);
        assert!(m.reward(1_000));
        assert_eq!(m.frame(), Frame::Joy(0));
        let f = run(&mut m, 1_000, 4_100);
        assert_eq!(f.last().unwrap(), &(4_000, Frame::Awake));
        assert!(f.iter().filter(|x| x.1 == Frame::Joy(1)).count() == 2);
        // Сплячий кіт книгу не приносить.
        m.set_awake(5_000, false);
        assert!(!m.reward(6_000));
    }

    #[test]
    fn focus_reward_once_at_30_min() {
        let min = 60_000;
        let mut w = FocusWatch::default();
        let fired: Vec<i64> = (0..=60).map(|m| m * min).filter(|&t| w.update(t, Some("docs"))).collect();
        assert_eq!(fired, vec![30 * min]);
    }

    #[test]
    fn short_distraction_keeps_focus_long_break_restarts() {
        let min = 60_000;
        // 40 с в пошті посеред документів: серія триває, нагорода на 30-й хвилині.
        let mut w = FocusWatch::default();
        let mut fired = Vec::new();
        for t in (0..=31 * 6).map(|i| i * 10_000) {
            let cat = if (600_000..640_000).contains(&t) { "comms" } else { "docs" };
            if w.update(t, Some(cat)) {
                fired.push(t);
            }
        }
        assert_eq!(fired, vec![30 * min]);
        // Неактивність 5 хв на 20-й хвилині: нова серія, о 40-й лише 15 хв — нагороди немає.
        let mut w = FocusWatch::default();
        for t in (0..=20).map(|m| m * min) {
            assert!(!w.update(t, Some("docs")));
        }
        assert!(!w.update(22 * min, None));
        for t in (25..=40).map(|m| m * min) {
            assert!(!w.update(t, Some("docs")), "{t}");
        }
        // Довга робота в іншій полиці стає її власною серією від свого початку.
        let mut w = FocusWatch::default();
        assert!(!w.update(0, Some("docs")));
        let fired: Vec<i64> = (1..=40).map(|m| m * min).filter(|&t| w.update(t, Some("data"))).collect();
        assert_eq!(fired, vec![31 * min]);
    }
}
