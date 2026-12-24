//! Головний цикл збирача: приховане вікно, хуки, таймери, трей, меню, віджет.
//!
//! Усе працює в одному потоці. Події приходять через чергу повідомлень:
//! SetWinEventHook (WINEVENT_OUTOFCONTEXT), WM_INPUT, WM_TIMER, сесія, живлення.
//! Опитування вікна немає: таймер раз на 10 с лише перевіряє неактивність,
//! сон і північ.

use crate::catmotion::{FocusWatch, Motion};
use crate::menu::{self, Act, Anchor, Menu, MenuView, WidgetChoice};
use crate::paint::{self, Fonts};
use crate::paths::Paths;
use crate::procinfo::{self, ProcCache};
use crate::rawinput::InputState;
use crate::tray::{Tray, TrayState, WM_TRAY};
use crate::widget::{self, Form, Hot, View, Widget};
use crate::{autostart, logf, win};
use chas_core::db::Db;
use chas_core::model::{InputCounts, MinuteInputs};
use chas_core::rules::Rules;
use chas_core::settings::{CatMotion, Settings};
use chas_core::time::{day_start_utc, fmt_clock, fmt_duration, fmt_hmm, local_day, next_local_midnight, DAY, MIN};
use chas_core::tracker::{FgWindow, Status, Tracker, TrackerConfig};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::SystemTime;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HANDLE, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Power::RegisterPowerSettingNotification;
use windows::Win32::System::RemoteDesktop::{WTSRegisterSessionNotification, WTSUnRegisterSessionNotification};
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetCapture, ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_ESCAPE,
};
const WM_MOUSELEAVE: u32 = 0x02A3;
use windows::Win32::UI::WindowsAndMessaging::*;

const MAIN_CLASS: PCWSTR = w!("BibliotekaChasuMain");
pub const WM_SHOW_WIDGET: u32 = WM_APP + 2;
/// Позначка команд від room.exe у WM_COPYDATA («BCH1»).
pub const IPC_MAGIC: usize = 0x4243_4831;
const WIDGET_ENABLED: bool = true;

const TIMER_TICK: usize = 1;
const TIMER_FLUSH: usize = 2;
const TIMER_TITLE: usize = 3;
const TIMER_RESUME: usize = 4;
const TIMER_TASKBAR: usize = 5;
const TIMER_FULLSCREEN: usize = 6;
/// Наступний кадр кота (SetCoalescableTimer, одноразово; між рухами не стоїть).
const TIMER_CAT: usize = 7;
/// Як часто перевіряти, чи не відкрито повноекранну програму (відео на весь екран
/// в тому самому вікні браузера не змінює переднє вікно, тож лише подій замало).
const FULLSCREEN_MS: u32 = 2_000;
/// Скільки чекати, чи клік по панелі завдань був кліком по нашій іконці.
const TASKBAR_GRACE_MS: u32 = 700;
/// Допуск між нашою позначкою власного введення і часом з GetLastInputInfo.
const OWN_INPUT_SLACK_MS: i64 = 300;
/// Клік по іконці, що щойно закрив меню, не має відкривати його знову.
const MENU_REOPEN_GUARD_MS: i64 = 400;
const TICK_MS: u32 = 10_000;
const TITLE_DEBOUNCE_MS: u32 = 1_500;
const TITLE_MAX_WAIT_MS: i64 = 10_000;

const EVENT_FOREGROUND: u32 = 0x0003;
const EVENT_MOVESIZESTART: u32 = 0x000A;
const EVENT_MOVESIZEEND: u32 = 0x000B;
const EVENT_NAMECHANGE: u32 = 0x800C;
const WINEVENT_OUTOFCONTEXT: u32 = 0x0000;
const WINEVENT_SKIPOWNPROCESS: u32 = 0x0002;

const WTS_SESSION_LOCK: u32 = 0x7;
const WTS_SESSION_UNLOCK: u32 = 0x8;
const PBT_APMSUSPEND: u32 = 0x4;
const PBT_APMRESUMESUSPEND: u32 = 0x7;
const PBT_APMRESUMEAUTOMATIC: u32 = 0x12;
const PBT_APMPOWERSTATUSCHANGE: u32 = 0xA;
const PBT_POWERSETTINGCHANGE: u32 = 0x8013;
/// GUID_POWER_SAVING_STATUS: економія заряду (Battery saver / Energy saver).
const GUID_POWER_SAVING_STATUS: windows::core::GUID = windows::core::GUID::from_u128(0xe00958c0_c213_4ace_ac77_fecced2eeea5);

static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

/// Доступ до стану з обробників Windows. Якщо стан уже зайнятий (повторний вхід
/// під час синхронного повідомлення), подія пропускається.
pub fn with_app<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|cell| {
        let mut b = cell.try_borrow_mut().ok()?;
        let a = b.as_mut()?;
        Some(f(a))
    })
}

pub struct App {
    paths: Paths,
    settings: Settings,
    rules: Rules,
    db: Db,
    tracker: Tracker,
    /// Direct2D потрібен лише віджету; без віджета звільняється після малювання іконок.
    fonts: Option<Fonts>,
    tray: Tray,
    widget: Option<Widget>,
    menu: Option<Menu>,
    menu_closed_at: i64,
    hwnd: HWND,
    own_pid: u32,
    fg_hwnd: HWND,
    name_hook: HWINEVENTHOOK,
    name_pid: u32,
    hooks: Vec<HWINEVENTHOOK>,
    input: InputState,
    minutes: BTreeMap<i64, (i32, InputCounts)>,
    procs: ProcCache,
    title_pending: Option<i64>,
    /// Клік по панелі завдань, що чекає: можливо, це клік по нашій іконці.
    taskbar_pending: Option<HWND>,
    /// Останнє власне введення (віджет, меню, іконка) і останнє чуже (UTC мс).
    own_input_ms: i64,
    foreign_input_ms: i64,
    /// Останній зарахований клік: (хвилина, коли) — щоб забрати клік по нашій іконці.
    last_click: Option<(i64, i64)>,
    /// Час зміни settings.json і rules.json: зміна → перечитати без перезапуску.
    config_mtimes: (Option<SystemTime>, Option<SystemTime>),
    last_flush: i64,
    db_today_active: i64,
    today_start: i64,
    purged_day: i64,
    stopped: bool,
    /// Кіт у віджеті: який кадр і коли наступний (catmotion.rs).
    cat: Motion,
    focus: FocusWatch,
    /// На коли стоїть TIMER_CAT (монотонні мс), щоб не переставляти той самий.
    cat_due: Option<i64>,
    /// Кадрів кота показано з останньої зміни режиму, і відколи (для вимірів у журналі).
    cat_frames: u64,
    cat_frames_since: i64,
    /// Економія заряду ввімкнена; ефекти анімації Windows увімкнені.
    power_saving: bool,
    anim_effects: bool,
}

fn tracker_config(s: &Settings) -> TrackerConfig {
    TrackerConfig { idle_ms: s.idle_threshold_sec as i64 * 1000, store_titles: s.store_titles, ..TrackerConfig::default() }
}

pub fn run(paths: Paths) -> Result<(), String> {
    unsafe {
        let hinst = GetModuleHandleW(None).map_err(|e| e.to_string())?;
        let wc = WNDCLASSW {
            lpfnWndProc: Some(main_wndproc),
            hInstance: hinst.into(),
            lpszClassName: MAIN_CLASS,
            ..Default::default()
        };
        RegisterClassW(&wc);
        widget::register_class(Some(widget_wndproc));
        menu::register_class(Some(menu_wndproc));

        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            MAIN_CLASS,
            w!("Бібліотека часу"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            HINSTANCE(hinst.0),
            None,
        )
        .map_err(|e| format!("CreateWindowExW: {e}"))?;
        TASKBAR_CREATED.store(RegisterWindowMessageW(w!("TaskbarCreated")), Ordering::Relaxed);

        let (mut settings, err) = Settings::load_or_create(&paths.settings);
        if let Some(e) = err {
            logf!("{e}");
        }
        let now = win::now_ms();
        if settings.paused && settings.paused_until_ms.is_some_and(|u| u <= now) {
            // Пауза на час скінчилася, поки збирач не працював.
            settings.paused = false;
            settings.paused_since_ms = None;
            settings.paused_until_ms = None;
            let _ = settings.save(&paths.settings);
        }
        let (rules, err) = Rules::load_or_create(&paths.rules);
        if let Some(e) = err {
            logf!("{e}");
        }
        let db = Db::open_rw(&paths.db).map_err(|e| format!("БД: {e}"))?;
        match db.recover_open() {
            Ok(n) if n > 0 => logf!("відновлено після аварійного завершення: закрито {n} відкритих відрізків"),
            Err(e) => logf!("recover_open: {e}"),
            _ => {}
        }

        let tz = win::tz_offset_min();
        let paused_since = settings.paused.then(|| settings.paused_since_ms.unwrap_or(now));
        let tracker = Tracker::new(tracker_config(&settings), now, win::mono_ms(), tz, paused_since);
        let tray = Tray::new(hwnd, win::light_taskbar());

        let mut hooks = Vec::new();
        for (a, b) in [(EVENT_FOREGROUND, EVENT_FOREGROUND), (EVENT_MOVESIZESTART, EVENT_MOVESIZEEND)] {
            let h = SetWinEventHook(a, b, None, Some(win_event), 0, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS);
            if h.is_invalid() {
                logf!("SetWinEventHook {a:#x} не вдався");
            }
            hooks.push(h);
        }
        let mut input = InputState::default();
        input.register(hwnd, settings.count_mouse, settings.count_keys);
        if let Err(e) = WTSRegisterSessionNotification(hwnd, 0) {
            logf!("WTSRegisterSessionNotification: {e}");
        }
        SetTimer(hwnd, TIMER_TICK, TICK_MS, None);
        SetTimer(hwnd, TIMER_FLUSH, settings.flush_interval_sec * 1000, None);
        SetTimer(hwnd, TIMER_FULLSCREEN, FULLSCREEN_MS, None);
        if let Err(e) = RegisterPowerSettingNotification(HANDLE(hwnd.0), &GUID_POWER_SAVING_STATUS, DEVICE_NOTIFY_WINDOW_HANDLE) {
            logf!("RegisterPowerSettingNotification: {e}");
        }
        let cat_mode = settings.widget.cat_motion;

        let app = App {
            paths,
            settings,
            rules,
            db,
            tracker,
            fonts: None,
            tray,
            widget: None,
            menu: None,
            menu_closed_at: 0,
            hwnd,
            own_pid: std::process::id(),
            fg_hwnd: HWND::default(),
            name_hook: HWINEVENTHOOK::default(),
            name_pid: 0,
            hooks,
            input,
            minutes: BTreeMap::new(),
            procs: ProcCache::default(),
            title_pending: None,
            taskbar_pending: None,
            own_input_ms: 0,
            foreign_input_ms: win::last_input_ms(now),
            last_click: None,
            config_mtimes: (None, None),
            last_flush: now,
            db_today_active: 0,
            today_start: 0,
            purged_day: i64::MIN,
            stopped: false,
            cat: Motion::new(cat_mode, now as u64 ^ 0x9E37_79B9_7F4A_7C15),
            focus: FocusWatch::default(),
            cat_due: None,
            cat_frames: 0,
            cat_frames_since: win::mono_ms(),
            power_saving: win::power_saving(),
            anim_effects: win::animation_effects(),
        };
        APP.with(|c| *c.borrow_mut() = Some(app));
        logf!("запуск, версія {}", env!("CARGO_PKG_VERSION"));

        with_app(|a| {
            a.config_mtimes = a.read_config_mtimes();
            a.sync_autostart();
            a.schedule_resume(now);
            a.purge_if_new_day(now);
            a.refresh_today(now);
            a.on_foreground(GetForegroundWindow());
            if WIDGET_ENABLED && a.settings.widget.visible {
                a.show_widget(true, false);
            }
            a.refresh_ui(true);
            a.flush();
        });

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        with_app(|a| a.shutdown());
        let _ = WTSUnRegisterSessionNotification(hwnd);
        APP.with(|c| c.borrow_mut().take());
        logf!("завершення");
    }
    Ok(())
}

impl App {
    fn make_fg(&self, exe: String, title: Option<String>) -> FgWindow {
        let excluded = self.rules.is_excluded(&exe, title.as_deref());
        let meeting = self.rules.is_meeting(&exe, title.as_deref());
        FgWindow { exe, title, excluded, meeting }
    }

    fn counting(&self) -> bool {
        matches!(self.tracker.status(), Status::Active | Status::Idle { .. })
    }

    pub fn on_foreground(&mut self, hwnd: HWND) {
        if hwnd.0.is_null() {
            return;
        }
        if is_taskbar(hwnd) {
            // Можливо, це клік по нашій іконці: тоді панель завдань не рахуємо.
            self.taskbar_pending = Some(hwnd);
            unsafe {
                SetTimer(self.hwnd, TIMER_TASKBAR, TASKBAR_GRACE_MS, None);
            }
            return;
        }
        self.cancel_taskbar_pending();
        self.apply_foreground(hwnd);
    }

    fn cancel_taskbar_pending(&mut self) {
        if self.taskbar_pending.take().is_some() {
            unsafe {
                let _ = KillTimer(self.hwnd, TIMER_TASKBAR);
            }
        }
    }

    pub fn on_taskbar_timer(&mut self) {
        unsafe {
            let _ = KillTimer(self.hwnd, TIMER_TASKBAR);
        }
        if let Some(h) = self.taskbar_pending.take() {
            self.apply_foreground(h);
        }
    }

    fn apply_foreground(&mut self, hwnd: HWND) {
        let now = win::now_ms();
        let Some(info) = procinfo::window_info(hwnd, &mut self.procs, now) else { return };
        if info.owner_pid == self.own_pid {
            return;
        }
        self.fg_hwnd = hwnd;
        self.title_pending = None;
        unsafe {
            let _ = KillTimer(self.hwnd, TIMER_TITLE);
        }
        self.hook_names(info.owner_pid);
        let fg = self.make_fg(info.exe, info.title);
        self.tracker.on_foreground(now, fg);
        self.check_fullscreen();
        self.refresh_ui(false);
    }

    /// Підписка на зміну заголовків лише для процесу активного вікна,
    /// щоб не отримувати потік подій від усієї системи.
    fn hook_names(&mut self, pid: u32) {
        if pid == self.name_pid && !self.name_hook.is_invalid() {
            return;
        }
        unsafe {
            if !self.name_hook.is_invalid() {
                let _ = UnhookWinEvent(self.name_hook);
            }
            self.name_hook = SetWinEventHook(
                EVENT_NAMECHANGE,
                EVENT_NAMECHANGE,
                None,
                Some(win_event),
                pid,
                0,
                WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
            );
        }
        self.name_pid = pid;
    }

    pub fn on_name_change(&mut self, hwnd: HWND) {
        if hwnd != self.fg_hwnd {
            return;
        }
        let now = win::now_ms();
        let first = *self.title_pending.get_or_insert(now);
        if now - first >= TITLE_MAX_WAIT_MS {
            self.apply_title();
        } else {
            // Чекаємо, поки заголовок перестане мінятися.
            unsafe {
                SetTimer(self.hwnd, TIMER_TITLE, TITLE_DEBOUNCE_MS, None);
            }
        }
    }

    fn apply_title(&mut self) {
        unsafe {
            let _ = KillTimer(self.hwnd, TIMER_TITLE);
        }
        let Some(at) = self.title_pending.take() else { return };
        let Some(exe) = self.tracker.foreground().map(|f| f.exe.clone()) else { return };
        let title = procinfo::window_title(self.fg_hwnd);
        let fg = self.make_fg(exe, title);
        self.tracker.on_title(at, fg.title, fg.excluded, fg.meeting);
        self.refresh_ui(false);
    }

    pub fn on_raw_input(&mut self, lparam: LPARAM) {
        let status = self.tracker.status();
        let counting = matches!(status, Status::Active | Status::Idle { .. });
        let idle = matches!(status, Status::Idle { .. });
        let own_windows = self.own_windows();
        let menu_hwnd = self.menu.as_ref().map(|m| m.hwnd);
        let is_own = |keyboard: bool| {
            if keyboard {
                menu_hwnd.is_some_and(|m| unsafe { GetForegroundWindow() } == m)
            } else {
                cursor_over(&own_windows)
            }
        };
        let raw =
            self.input.handle(lparam, self.settings.count_mouse && counting, self.settings.count_keys && counting, idle, &is_own);
        let now = win::now_ms();
        if raw.own {
            self.own_input_ms = now;
        } else if raw.counts.is_some() {
            self.foreign_input_ms = now;
        }
        if idle && !raw.own {
            // Будь-яке чуже введення (навіть рух) повертає з неактивності одразу.
            let last = self.effective_last_input(now);
            self.tracker.on_activity_check(now, last);
            self.refresh_ui(false);
        }
        if let Some(c) = raw.counts {
            if c.clicks + c.keys + c.scrolls > 0
                && self.settings.widget.cat_motion == CatMotion::Lively
                && self.cat.typing(win::mono_ms())
            {
                self.show_cat_frame();
                self.schedule_cat(win::mono_ms());
            }
            self.add_counts(c);
        }
    }

    fn own_windows(&self) -> [HWND; 2] {
        [self.widget.as_ref().map_or(HWND::default(), |w| w.hwnd), self.menu.as_ref().map_or(HWND::default(), |m| m.hwnd)]
    }

    /// Остання мить чужого введення. GetLastInputInfo бачить і кліки по нашому
    /// віджету чи меню; їх відкидаємо, щоб вони не виводили з неактивності.
    /// Скільки мс тому було чуже введення — лише читає, нічого не змінює в обліку (для кота).
    fn input_ago(&self) -> i64 {
        let now = win::now_ms();
        now - self.last_foreign_input(now)
    }

    /// Остання мить чужого введення, лише читання (для показу й кота).
    fn last_foreign_input(&self, now: i64) -> i64 {
        let li = win::last_input_ms(now);
        if li > self.own_input_ms + OWN_INPUT_SLACK_MS {
            li.max(self.foreign_input_ms)
        } else {
            self.foreign_input_ms
        }
    }

    fn effective_last_input(&mut self, now: i64) -> i64 {
        let li = win::last_input_ms(now);
        if li > self.own_input_ms + OWN_INPUT_SLACK_MS {
            self.foreign_input_ms = self.foreign_input_ms.max(li);
        }
        self.foreign_input_ms
    }

    pub fn mark_own_input(&mut self) {
        self.own_input_ms = win::now_ms();
    }

    fn add_counts(&mut self, c: InputCounts) {
        let now = win::now_ms();
        let tz = self.tracker.tz();
        let minute = now.div_euclid(MIN);
        if c.clicks > 0 {
            self.last_click = Some((minute, now));
        }
        self.minutes.entry(minute).or_insert((tz, InputCounts::default())).1.add(&c);
    }

    /// Клік по нашій іконці в треї Raw Input уже зарахував як клік по панелі завдань — забрати.
    fn uncount_last_click(&mut self) {
        let now = win::now_ms();
        if let Some((minute, at)) = self.last_click.take() {
            if now - at < 1500 {
                if let Some((_, c)) = self.minutes.get_mut(&minute) {
                    c.clicks = c.clicks.saturating_sub(1);
                }
            }
        }
    }

    pub fn on_tray_click(&mut self) {
        self.mark_own_input();
        self.uncount_last_click();
        self.cancel_taskbar_pending();
        self.toggle_menu(None);
    }

    pub fn on_movesize(&mut self, start: bool, _hwnd: HWND) {
        if start {
            self.input.on_movesize_start();
        } else {
            let c = self.input.on_movesize_end();
            if self.counting() && self.settings.count_mouse && !c.is_zero() {
                self.add_counts(c);
            }
        }
    }

    pub fn on_tick(&mut self) {
        let now = win::now_ms();
        let tz = win::tz_offset_min();
        let last = self.effective_last_input(now);
        self.tracker.on_tick(now, win::mono_ms(), tz, last);
        self.check_resume();
        self.check_config_files();
        self.purge_if_new_day(now);
        if local_day(now, self.tracker.tz()) != local_day(self.today_start, self.tracker.tz()) {
            self.refresh_today(now);
        }
        self.refresh_ui(false);
    }

    fn purge_if_new_day(&mut self, now: i64) {
        let day = local_day(now, self.tracker.tz());
        if day == self.purged_day {
            return;
        }
        self.purged_day = day;
        let cutoff = now - self.settings.retention_days as i64 * DAY;
        match self.db.purge_before(cutoff) {
            Ok(n) if n > 0 => logf!("автоочищення: видалено {n} відрізків старших за {} днів", self.settings.retention_days),
            Err(e) => logf!("автоочищення: {e}"),
            _ => {}
        }
    }

    fn refresh_today(&mut self, now: i64) {
        let tz = self.tracker.tz();
        self.today_start = day_start_utc(local_day(now, tz), tz);
        self.db_today_active = self.db.active_ms_between(self.today_start, self.today_start + DAY).unwrap_or(0);
    }

    pub fn flush(&mut self) {
        self.flush_with(true);
    }

    /// `with_open = false`: записати лише закриті відрізки, поточний лишається поза БД.
    fn flush_with(&mut self, with_open: bool) {
        let now = win::now_ms();
        let batch = self.tracker.take_flush(now);
        let inputs: Vec<MinuteInputs> = std::mem::take(&mut self.minutes).into_iter().map(|(m, (tz, c))| (m, tz, c)).collect();
        let open = if with_open { batch.open } else { None };
        match self.db.write_batch(&batch.closed, open.as_ref(), &inputs) {
            Ok(id) => {
                self.tracker.set_open_id(id);
                self.last_flush = now;
                self.refresh_today(now);
            }
            Err(e) => {
                logf!("запис пакета не вдався, повторю: {e}");
                self.tracker.restore(batch.closed);
                for (m, tz, c) in inputs {
                    self.minutes.entry(m).or_insert((tz, InputCounts::default())).1.add(&c);
                }
            }
        }
    }

    pub fn on_session(&mut self, code: u32) {
        let now = win::now_ms();
        match code {
            WTS_SESSION_LOCK => self.tracker.on_lock(now),
            WTS_SESSION_UNLOCK => self.tracker.on_unlock(now),
            _ => return,
        }
        self.flush();
        self.refresh_ui(false);
    }

    pub fn on_power(&mut self, code: u32) {
        let now = win::now_ms();
        if code == PBT_POWERSETTINGCHANGE || code == PBT_APMPOWERSTATUSCHANGE {
            let ps = win::power_saving();
            if ps != self.power_saving {
                self.power_saving = ps;
                logf!("економія заряду: {}", if ps { "увімкнено, кіт не рухається" } else { "вимкнено" });
                self.update_cat();
            }
            return;
        }
        match code {
            PBT_APMSUSPEND => {
                self.tracker.on_suspend(now);
                logf!("сон");
            }
            PBT_APMRESUMEAUTOMATIC | PBT_APMRESUMESUSPEND => {
                self.tracker.on_resume(now, win::mono_ms());
                if let Some(w) = self.widget.as_mut() {
                    w.ensure_visible();
                }
                logf!("пробудження");
            }
            _ => return,
        }
        self.flush();
        self.refresh_ui(false);
    }

    pub fn on_time_changed(&mut self) {
        let now = win::now_ms();
        let tz = win::tz_offset_min();
        if tz != self.tracker.tz() {
            logf!("часовий пояс змінено: {} → {} хв", self.tracker.tz(), tz);
        }
        self.tracker.on_time_changed(now, win::mono_ms(), tz);
        self.flush();
        self.refresh_ui(false);
    }

    pub fn on_display_change(&mut self) {
        if let Some(w) = self.widget.as_mut() {
            w.ensure_visible();
        }
        self.check_fullscreen();
        self.refresh_ui(false);
    }

    /// Кнопка на віджеті: пауза без строку або продовжити.
    pub fn toggle_pause(&mut self) {
        if self.tracker.is_paused() {
            self.resume();
        } else {
            self.pause_until(None);
        }
    }

    /// Пауза до `until` (None — доки не продовжать вручну).
    pub fn pause_until(&mut self, until: Option<i64>) {
        let now = win::now_ms();
        if !self.tracker.is_paused() {
            self.tracker.pause(now);
            self.settings.paused_since_ms = Some(now);
        }
        self.settings.paused = true;
        self.settings.paused_until_ms = until;
        self.schedule_resume(now);
        self.save_settings();
        self.flush();
        self.refresh_ui(false);
    }

    pub fn resume(&mut self) {
        let now = win::now_ms();
        self.tracker.unpause(now);
        self.settings.paused = false;
        self.settings.paused_since_ms = None;
        self.settings.paused_until_ms = None;
        self.schedule_resume(now);
        self.save_settings();
        self.flush();
        self.refresh_ui(false);
    }

    /// Команда від кімнати (WM_COPYDATA): pause, resume, delete, reload. Усе інше відкидається.
    pub fn on_ipc(&mut self, cmd: &str) -> bool {
        let now = win::now_ms();
        let mut it = cmd.split_ascii_whitespace();
        let ok = match (it.next(), it.next().map(str::parse::<i64>), it.next().map(str::parse::<i64>), it.next()) {
            (Some("pause"), Some(Ok(0)), None, None) => {
                self.pause_until(None);
                true
            }
            (Some("pause"), Some(Ok(until)), None, None) if until > now && until < now + 7 * DAY => {
                self.pause_until(Some(until));
                true
            }
            (Some("resume"), None, None, None) => {
                if self.tracker.is_paused() {
                    self.resume();
                }
                true
            }
            (Some("delete"), Some(Ok(from)), Some(Ok(to)), None) => self.delete_period(from, to),
            // Кімната змінила settings.json чи rules.json: перечитати зараз, а не за наступним тактом.
            (Some("reload"), None, None, None) => {
                self.check_config_files();
                true
            }
            _ => false,
        };
        logf!("кімната: {cmd} — {}", if ok { "виконано" } else { "відхилено" });
        ok
    }

    /// Видалити записи за [from, to). Майбутнє не чіпаємо: межа — зараз.
    fn delete_period(&mut self, from: i64, to: i64) -> bool {
        let now = win::now_ms();
        let to = to.min(now);
        if from < 0 || to <= from {
            return false;
        }
        // Поточний відрізок розрізаємо в «зараз» і записуємо лише закриту частину,
        // щоб наступний пакет не повернув у БД щойно видалене.
        self.tracker.split_now(now);
        self.flush_with(false);
        let ok = match self.db.delete_range(from, to) {
            Ok(n) => {
                logf!("видалено за період: {n} відрізків");
                true
            }
            Err(e) => {
                logf!("видалення за період: {e}");
                false
            }
        };
        self.refresh_today(now);
        self.refresh_ui(false);
        ok
    }

    /// Таймер на кінець паузи. Після сну WM_TIMER може запізнитися — тоді спрацює on_tick.
    fn schedule_resume(&self, now: i64) {
        unsafe {
            let _ = KillTimer(self.hwnd, TIMER_RESUME);
            if let (true, Some(until)) = (self.settings.paused, self.settings.paused_until_ms) {
                SetTimer(self.hwnd, TIMER_RESUME, (until - now).clamp(1000, 0x7FFF_FFFF) as u32, None);
            }
        }
    }

    pub fn check_resume(&mut self) {
        let now = win::now_ms();
        match (self.tracker.is_paused(), self.settings.paused_until_ms) {
            (true, Some(until)) if until <= now + 500 => {
                logf!("пауза скінчилася о {}, запис продовжено", fmt_clock(until, self.tracker.tz()));
                self.resume();
            }
            (true, Some(_)) => self.schedule_resume(now),
            _ => {}
        }
    }

    fn save_settings(&mut self) {
        if let Err(e) = self.settings.save(&self.paths.settings) {
            logf!("settings.json: {e}");
        }
        self.config_mtimes.0 = mtime(&self.paths.settings);
    }

    fn read_config_mtimes(&self) -> (Option<SystemTime>, Option<SystemTime>) {
        (mtime(&self.paths.settings), mtime(&self.paths.rules))
    }

    /// settings.json чи rules.json змінили ззовні (Блокнот, згодом — кімната): перечитати.
    fn check_config_files(&mut self) {
        let now = self.read_config_mtimes();
        if now != self.config_mtimes {
            self.config_mtimes = now;
            self.reload();
        }
    }

    fn sync_autostart(&self) {
        if let Some(msg) = autostart::sync(self.settings.autostart) {
            logf!("{msg}");
        }
    }

    /// Показати чи сховати віджет. `save` — це вибір людини (меню), його запам'ятати.
    pub fn show_widget(&mut self, on: bool, save: bool) {
        if on && self.widget.is_none() {
            let form = if self.settings.widget.collapsed { Form::Pill } else { Form::Full };
            match Widget::create(self.settings.widget.x.zip(self.settings.widget.y), form) {
                Ok(w) => self.widget = Some(w),
                Err(e) => {
                    logf!("віджет: {e}");
                    return;
                }
            }
        }
        if save {
            self.settings.widget.visible = on;
            self.save_settings();
        }
        if on {
            self.check_fullscreen();
        }
        self.apply_widget_visibility();
    }

    /// Повний чи згорнутий вигляд (з меню або кліком по віджету). Показує віджет, якщо сховано.
    pub fn set_widget_form(&mut self, form: Form) {
        self.settings.widget.collapsed = form == Form::Pill;
        if let Some(w) = self.widget.as_mut() {
            w.set_form(form);
        }
        self.show_widget(true, true);
        self.save_widget_position();
    }

    /// Віджет видно, якщо його вибрано і на його моніторі немає повноекранної програми.
    fn apply_widget_visibility(&mut self) {
        let want = self.settings.widget.visible;
        let Some(w) = self.widget.as_mut() else { return };
        let show = want && !w.covered;
        if show == w.is_visible() {
            return;
        }
        w.invalidate();
        w.show(show);
        if show {
            self.refresh_ui(false);
        } else {
            // Сховано (зокрема під повноекранною програмою): кіт стоїть, таймера немає.
            self.update_cat();
        }
    }

    /// Сховати віджет під повноекранною програмою й повернути, коли вона закриється.
    /// Вибір у меню це не змінює. Повертається після двох перевірок поспіль без
    /// повноекранного вікна, щоб коротка зміна (спливне вікно, меню) не блимала віджетом.
    pub fn check_fullscreen(&mut self) {
        if !self.settings.widget.visible {
            return;
        }
        let Some(w) = self.widget.as_ref() else { return };
        if w.dragging() {
            return;
        }
        // Наше меню на передньому плані — нічого не міняємо.
        let fg = unsafe { GetForegroundWindow() };
        if !fg.0.is_null() && self.own_windows().contains(&fg) {
            return;
        }
        let found = widget::fullscreen_window(w.hwnd);
        let app = found.and_then(|h| procinfo::window_info(h, &mut self.procs, win::now_ms())).map(|i| i.exe);
        let Some(w) = self.widget.as_mut() else { return };
        match (found.is_some(), w.covered) {
            (true, false) => {
                w.covered = true;
                w.clear_checks = 0;
                logf!("віджет: сховано під повноекранною програмою ({})", app.as_deref().unwrap_or("?"));
                self.apply_widget_visibility();
            }
            (true, true) => w.clear_checks = 0,
            (false, true) => {
                w.clear_checks += 1;
                if w.clear_checks >= 2 {
                    w.covered = false;
                    w.clear_checks = 0;
                    logf!("віджет: повернуто");
                    self.apply_widget_visibility();
                }
            }
            (false, false) => {}
        }
    }

    pub fn save_widget_position(&mut self) {
        if let Some(w) = self.widget.as_ref() {
            let (x, y) = w.position();
            self.settings.widget.x = Some(x);
            self.settings.widget.y = Some(y);
            self.save_settings();
        }
    }

    fn widget_client_point(&self) -> Option<POINT> {
        let w = self.widget.as_ref()?;
        let mut p = POINT::default();
        let mut r = RECT::default();
        unsafe {
            GetCursorPos(&mut p).ok()?;
            GetWindowRect(w.hwnd, &mut r).ok()?;
        }
        Some(POINT { x: p.x - r.left, y: p.y - r.top })
    }

    /// Курсор-рука над тим, що натискається.
    pub fn widget_cursor_clickable(&self) -> bool {
        let (Some(w), Some(p)) = (self.widget.as_ref(), self.widget_client_point()) else { return false };
        !w.dragging() && w.clickable(w.hit(p.x, p.y))
    }

    pub fn widget_hover(&mut self, inside: bool) {
        let p = if inside { self.widget_client_point() } else { None };
        let Some(w) = self.widget.as_mut() else { return };
        let hot = if w.dragging() { Hot::None } else { p.map_or(Hot::None, |p| w.hit(p.x, p.y)) };
        if w.hot != hot {
            w.hot = hot;
            self.refresh_ui(false);
        }
    }

    pub fn widget_press(&mut self) {
        let mut p = POINT::default();
        if unsafe { GetCursorPos(&mut p) }.is_err() {
            return;
        }
        if let Some(w) = self.widget.as_mut() {
            w.press(p);
        }
    }

    /// Рух з натиснутою кнопкою. true — віджет перетягують.
    pub fn widget_drag(&mut self) -> bool {
        let mut p = POINT::default();
        if unsafe { GetCursorPos(&mut p) }.is_err() {
            return false;
        }
        let Some(w) = self.widget.as_mut() else { return false };
        let was = w.dragging();
        let moved = w.drag_to(p);
        if moved && !was {
            w.hot = Hot::None;
            self.refresh_ui(false);
        }
        moved
    }

    /// Кнопку відпущено: кінець перетягування або клік.
    pub fn widget_release(&mut self) {
        let p = self.widget_client_point();
        let Some(w) = self.widget.as_mut() else { return };
        let form = w.form;
        let hit = p.map_or(Hot::None, |p| w.hit(p.x, p.y));
        match w.release() {
            Some(true) => self.save_widget_position(),
            Some(false) => match (hit, form) {
                (Hot::Pause, _) => self.toggle_pause(),
                (Hot::Collapse, _) => self.set_widget_form(Form::Pill),
                (Hot::Body, Form::Pill) => self.set_widget_form(Form::Full),
                _ => {}
            },
            None => {}
        }
        self.widget_hover(true);
    }

    /// Захоплення миші забрали посеред перетягування (Esc, інше вікно): зберегти, де лишився.
    pub fn widget_capture_lost(&mut self) {
        if let Some(true) = self.widget.as_mut().and_then(|w| w.release()) {
            self.save_widget_position();
        }
    }

    pub fn widget_dpi_changed(&mut self, suggested: &RECT) {
        if let Some(w) = self.widget.as_mut() {
            w.dpi_changed(suggested);
        }
        self.refresh_ui(false);
    }

    /// Активний час сьогодні для віджета, трею й меню. Хвилини після останнього введення
    /// не показуються, поки людина не повернеться (`Tracker::quiet_ms`): так лічильник
    /// стоїть без введення й ніколи не відкочується, коли спрацьовує поріг неактивності.
    /// У БД записується все як раніше.
    fn today_active_ms(&self, now: i64) -> i64 {
        let quiet = self.tracker.quiet_ms(now, self.last_foreign_input(now), self.today_start);
        self.db_today_active + self.tracker.unflushed_active_ms(now, self.today_start, self.last_flush) - quiet
    }

    /// Категорія поточного вікна: назва, колір, іконка.
    fn current_category(&self) -> Option<(String, u32, String)> {
        let f = self.tracker.foreground()?;
        let m = self.rules.classify(&f.exe, f.title.as_deref());
        let cat = self.rules.category(m.category);
        Some((
            cat.map_or_else(|| "Інше".to_string(), |c| c.name.clone()),
            cat.map_or(0xA3AFBA, |c| paint::parse_hex(&c.color)),
            cat.map_or_else(|| "dots".to_string(), |c| c.icon.clone()),
        ))
    }

    fn view(&self, now: i64) -> View {
        let status = self.tracker.status();
        let tz = self.tracker.tz();
        let grey = |t: String| (t, 0xA3AFBA, String::new());
        let (line, dot, icon) = match &status {
            Status::Active => self.current_category().unwrap_or_else(|| grey("Очікую вікно".to_string())),
            Status::Excluded => grey("Не записується".to_string()),
            Status::Idle { since_ms } => grey(format!("Неактивно {} хв", ((now - since_ms) / MIN).max(0))),
            Status::Paused { since_ms } => (format!("Запис на паузі з {}", fmt_clock(*since_ms, tz)), 0xF6EAD2, String::new()),
            Status::Away => grey("Екран заблоковано".to_string()),
        };
        View {
            time: fmt_hmm(self.today_active_ms(now)),
            awake: matches!(status, Status::Active | Status::Excluded),
            paused: matches!(status, Status::Paused { .. }),
            line,
            dot,
            icon,
        }
    }

    fn menu_view(&self, now: i64) -> MenuView {
        let tz = self.tracker.tz();
        let status = match self.tracker.status() {
            Status::Active => {
                format!("Записую: {}", self.current_category().map_or_else(|| "очікую вікно".to_string(), |c| c.0))
            }
            Status::Excluded => "Не записую: це вікно у винятках".to_string(),
            Status::Idle { .. } => "Неактивно, активно сьогодні".to_string(),
            Status::Paused { .. } => match self.settings.paused_until_ms {
                Some(u) if local_day(u - 1, tz) > local_day(now, tz) => "На паузі до завтра, активно сьогодні".to_string(),
                Some(u) => format!("На паузі до {}, активно сьогодні", fmt_clock(u, tz)),
                None => "На паузі, активно сьогодні".to_string(),
            },
            Status::Away => "Екран заблоковано".to_string(),
        };
        MenuView {
            status,
            total: fmt_duration(self.today_active_ms(now)),
            paused: self.tracker.is_paused(),
            widget: match (self.settings.widget.visible, self.settings.widget.collapsed) {
                (false, _) => WidgetChoice::Hidden,
                (true, false) => WidgetChoice::Full,
                (true, true) => WidgetChoice::Pill,
            },
        }
    }

    fn refresh_ui(&mut self, force_tray: bool) {
        let now = win::now_ms();
        let view = self.view(now);
        let total = fmt_duration(self.today_active_ms(now));
        let (state, tip) = match self.tracker.status() {
            Status::Active => (TrayState::Live, format!("Бібліотека часу: {total} активно")),
            Status::Paused { .. } => (TrayState::Paused, format!("Бібліотека часу: {total} активно, запис на паузі")),
            _ => (TrayState::Idle, format!("Бібліотека часу: {total} активно, зараз неактивно")),
        };
        self.tray.update(state, &tip, force_tray);
        let need_fonts = self.menu.is_some() || self.widget.as_ref().is_some_and(|w| w.is_visible() || force_tray);
        if need_fonts && self.fonts.is_none() {
            self.fonts = Fonts::new().ok();
        }
        if self.menu.is_some() {
            let mv = self.menu_view(now);
            if let (Some(m), Some(f)) = (self.menu.as_mut(), self.fonts.as_mut()) {
                if let Err(e) = m.render(f, &mv) {
                    logf!("малювання меню: {e}");
                }
            }
        }
        self.update_cat();
        if let (Some(w), Some(f)) = (self.widget.as_mut(), self.fonts.as_mut()) {
            if w.is_visible() || force_tray {
                if let Err(e) = w.render(f, &view) {
                    logf!("малювання віджета: {e}");
                }
            }
        }
    }

    // ---------------------------------------------------------------- кіт у віджеті

    /// Звести стан кота з усім, що на нього впливає, і поставити (або зняти) таймер.
    /// Повна зупинка — віджет сховано (зокрема під повноекранною програмою), екран
    /// заблоковано, економія заряду, вимкнені ефекти анімації Windows або режим «Без руху».
    /// Кіт лише показує стан: нічого звідси не потрапляє в облік.
    fn update_cat(&mut self) {
        let now = win::mono_ms();
        let status = self.tracker.status();
        let mode = self.settings.widget.cat_motion;
        let visible = self.widget.as_ref().is_some_and(|w| w.is_visible());
        let running = visible && !matches!(status, Status::Away) && !self.power_saving && self.anim_effects;
        let awake = matches!(status, Status::Active | Status::Excluded);
        if mode != self.cat.mode() {
            let mins = (now - self.cat_frames_since) as f64 / 60_000.0;
            logf!(
                "кіт: режим {:?} → {:?}; попередній показав {} кадрів за {:.1} хв",
                self.cat.mode(),
                mode,
                self.cat_frames,
                mins
            );
            self.cat_frames = 0;
            self.cat_frames_since = now;
            self.cat.set_mode(now, mode);
            if let Some(w) = self.widget.as_mut() {
                w.set_cat_mode(mode);
            }
        }
        self.cat.set_running(now, running);
        self.cat.set_awake(now, awake);
        if mode == CatMotion::Lively && awake {
            let ago = self.input_ago();
            if ago < 1_000 {
                self.cat.typing(now);
            }
        }
        // Нагорода за 30 хв фокусу в одній полиці.
        let shelf = if matches!(status, Status::Active) { self.current_shelf_id() } else { None };
        if self.focus.update(win::now_ms(), shelf.as_deref()) {
            self.cat.reward(now);
        }
        self.show_cat_frame();
        self.schedule_cat(now);
    }

    fn show_cat_frame(&mut self) {
        let f = self.cat.frame();
        if let Some(w) = self.widget.as_mut() {
            let before = w.cat_frame();
            if let Err(e) = w.set_cat(f) {
                logf!("кадр кота: {e}");
            }
            if before != f {
                self.cat_frames += 1;
            }
        }
    }

    fn schedule_cat(&mut self, now: i64) {
        let due = self.cat.next_due();
        if due == self.cat_due {
            return;
        }
        self.cat_due = due;
        unsafe {
            match due {
                Some(t) => {
                    let delay = (t - now).clamp(USER_TIMER_MINIMUM as i64, 60_000) as u32;
                    // Кадри руху — майже точно; очікування наступного руху (секунди) Windows
                    // може зсунути до 1/8, щоб пробудити процесор разом з іншими таймерами.
                    let tolerance = if delay < 1_000 { 10 } else { (delay / 8).min(1_000) };
                    SetCoalescableTimer(self.hwnd, TIMER_CAT, delay, None, tolerance);
                }
                None => {
                    let _ = KillTimer(self.hwnd, TIMER_CAT);
                }
            }
        }
    }

    pub fn on_cat_timer(&mut self) {
        unsafe {
            let _ = KillTimer(self.hwnd, TIMER_CAT);
        }
        self.cat_due = None;
        let now = win::mono_ms();
        // «Жвавий»: друк і рухи миші видно лише за часом останнього введення (клавіатуру
        // окремо збирач не слухає, якщо не ввімкнено підрахунок натискань).
        if self.settings.widget.cat_motion == CatMotion::Lively {
            let ago = self.input_ago();
            if ago < 1_000 {
                self.cat.typing(now);
            }
        }
        self.cat.advance(now);
        self.show_cat_frame();
        self.schedule_cat(now);
    }

    pub fn on_system_settings(&mut self) {
        let on = win::animation_effects();
        if on != self.anim_effects {
            self.anim_effects = on;
            logf!("ефекти анімації Windows: {}", if on { "увімкнено" } else { "вимкнено, кіт не рухається" });
            self.update_cat();
        }
    }

    /// Id полиці поточного вікна (для сесії фокусу).
    fn current_shelf_id(&self) -> Option<String> {
        let f = self.tracker.foreground()?;
        Some(self.rules.classify(&f.exe, f.title.as_deref()).category.to_string())
    }

    /// Відкрити меню (біля іконки або біля віджета) чи закрити, якщо відкрите.
    pub fn toggle_menu(&mut self, near: Option<RECT>) {
        if self.menu.is_some() {
            self.close_menu();
            return;
        }
        if win::now_ms() - self.menu_closed_at < MENU_REOPEN_GUARD_MS {
            return;
        }
        let anchor = match near {
            Some(r) => Anchor::Rect(r),
            None => Anchor::Tray(self.tray.rect_id()),
        };
        match Menu::create(&anchor) {
            Ok(m) => {
                self.menu = Some(m);
                self.refresh_ui(false);
            }
            Err(e) => logf!("меню: {e}"),
        }
    }

    pub fn close_menu(&mut self) {
        let Some(m) = self.menu.take() else { return };
        self.menu_closed_at = win::now_ms();
        unsafe {
            // Повернути фокус вікну, з яким працювали (якщо його не забрав клік деінде).
            if GetForegroundWindow() == m.hwnd && IsWindow(self.fg_hwnd).as_bool() {
                let _ = SetForegroundWindow(self.fg_hwnd);
            }
            let _ = DestroyWindow(m.hwnd);
        }
        if !self.widget.as_ref().is_some_and(|w| w.is_visible()) {
            self.fonts = None; // шрифти потрібні лише для малювання
        }
    }

    pub fn menu_hover(&mut self, p: Option<POINT>) {
        let paused = self.tracker.is_paused();
        let Some(m) = self.menu.as_mut() else { return };
        let hot = p.and_then(|p| m.hit(p.x, p.y, paused));
        if m.hover != hot {
            m.hover = hot;
            self.refresh_ui(false);
        }
    }

    pub fn menu_hit_at(&self, p: POINT) -> bool {
        self.menu.as_ref().is_some_and(|m| m.hit(p.x, p.y, self.tracker.is_paused()).is_some())
    }

    pub fn menu_click(&mut self, p: POINT) {
        self.mark_own_input();
        let paused = self.tracker.is_paused();
        let Some(m) = self.menu.as_ref() else { return };
        match m.hit(p.x, p.y, paused) {
            Some(act) => self.menu_action(act),
            None if !m.in_panel(p.x, p.y) => self.close_menu(),
            None => {}
        }
    }

    fn menu_action(&mut self, act: Act) {
        let now = win::now_ms();
        match act {
            Act::OpenRoom => {
                self.close_menu();
                self.open_room();
            }
            Act::WidgetFull => self.set_widget_form(Form::Full),
            Act::WidgetPill => self.set_widget_form(Form::Pill),
            Act::WidgetHide => self.show_widget(false, true),
            Act::Pause15 => self.pause_until(Some(now + 15 * MIN)),
            Act::Pause60 => self.pause_until(Some(now + 60 * MIN)),
            Act::PauseTomorrow => self.pause_until(Some(next_local_midnight(now, self.tracker.tz()))),
            Act::Resume => self.resume(),
            Act::Settings => {
                self.close_menu();
                self.open_settings();
            }
            Act::Exit => {
                self.close_menu();
                unsafe {
                    let _ = DestroyWindow(self.hwnd);
                }
            }
        }
    }

    /// Кімната (room.exe поруч зі збирачем) з'явиться на етапі 3; доти — підсумок дня в консолі.
    /// Кімната лежить поруч зі збирачем. Якщо її немає (збірка без room.exe) — підсумок у консолі.
    fn open_room(&mut self) {
        self.launch_room(None);
    }

    /// Налаштування відкриваються в кімнаті; без неї — settings.json у Блокноті.
    /// Збережені зміни збирач підхоплює сам (перевіряє файл раз на 10 с) або за командою кімнати.
    fn open_settings(&mut self) {
        if self.launch_room(Some("--settings")) {
            return;
        }
        if !self.paths.settings.exists() {
            self.save_settings();
        }
        let mut cmd = std::process::Command::new("notepad.exe");
        cmd.arg(&self.paths.settings);
        spawn(cmd, "Блокнот");
    }

    fn launch_room(&mut self, arg: Option<&str>) -> bool {
        self.flush();
        let Some(dir) = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf())) else { return false };
        let room = dir.join("room.exe");
        if room.exists() {
            // Кімната (або вже відкрита її копія) має право вийти на передній план.
            unsafe {
                let _ = AllowSetForegroundWindow(ASFW_ANY);
            }
            let mut cmd = std::process::Command::new(&room);
            if let Some(a) = arg {
                cmd.arg(a);
            }
            spawn(cmd, "кімната");
            return true;
        }
        if arg.is_none() {
            use std::os::windows::process::CommandExt;
            let mut cmd = std::process::Command::new("cmd.exe");
            cmd.raw_arg(format!("/k \"\"{}\" summary\"", dir.join("chas.exe").display()));
            spawn(cmd, "консоль");
        }
        false
    }

    pub fn on_theme_change(&mut self) {
        if self.tray.set_light(win::light_taskbar()) {
            self.refresh_ui(false);
        }
    }

    /// Повторний запуск (ярлик на робочому столі, коли збирач уже працює): відкрити меню.
    pub fn on_second_launch(&mut self) {
        if self.menu.is_none() {
            self.menu_closed_at = 0;
            self.toggle_menu(None);
        }
    }

    pub fn widget_rect(&self) -> Option<RECT> {
        let w = self.widget.as_ref()?;
        let mut r = RECT::default();
        unsafe { GetWindowRect(w.hwnd, &mut r).ok()? };
        Some(r)
    }

    pub fn reload(&mut self) {
        let (settings, err) = Settings::load_or_create(&self.paths.settings);
        if let Some(e) = err {
            logf!("{e}");
        }
        let (rules, err) = Rules::load_or_create(&self.paths.rules);
        if let Some(e) = err {
            logf!("{e}");
        }
        self.rules = rules;
        self.tracker.cfg.idle_ms = settings.idle_threshold_sec as i64 * 1000;
        self.tracker.cfg.store_titles = settings.store_titles;
        self.input.register(self.hwnd, settings.count_mouse, settings.count_keys);
        unsafe {
            SetTimer(self.hwnd, TIMER_FLUSH, settings.flush_interval_sec * 1000, None);
        }
        // Пауза й позиція віджета лишаються такими, як зараз у збирачі; рух кота — з файлу
        // (його вибирають у кімнаті).
        let cat_motion = settings.widget.cat_motion;
        let keep =
            (self.settings.paused, self.settings.paused_since_ms, self.settings.paused_until_ms, self.settings.widget.clone());
        self.settings = settings;
        (self.settings.paused, self.settings.paused_since_ms, self.settings.paused_until_ms, self.settings.widget) = keep;
        self.settings.widget.cat_motion = cat_motion;
        self.sync_autostart();
        // Переоцінити поточне вікно: могли змінитися винятки чи правила.
        self.title_pending = Some(win::now_ms());
        self.apply_title();
        logf!("налаштування перечитано");
    }

    pub fn shutdown(&mut self) {
        if self.stopped {
            return;
        }
        self.stopped = true;
        self.tracker.shutdown(win::now_ms());
        self.flush();
        unsafe {
            for h in self.hooks.drain(..) {
                if !h.is_invalid() {
                    let _ = UnhookWinEvent(h);
                }
            }
            if !self.name_hook.is_invalid() {
                let _ = UnhookWinEvent(self.name_hook);
            }
        }
        self.close_menu();
        self.tray.remove();
        if let Some(w) = self.widget.take() {
            unsafe {
                let _ = DestroyWindow(w.hwnd);
            }
        }
    }
}

unsafe extern "system" fn win_event(
    _hook: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    id_object: i32,
    id_child: i32,
    _thread: u32,
    _time: u32,
) {
    match event {
        EVENT_FOREGROUND => {
            with_app(|a| a.on_foreground(hwnd));
        }
        EVENT_NAMECHANGE if id_object == 0 && id_child == 0 => {
            with_app(|a| a.on_name_change(hwnd));
        }
        EVENT_MOVESIZESTART => {
            with_app(|a| a.on_movesize(true, hwnd));
        }
        EVENT_MOVESIZEEND => {
            with_app(|a| a.on_movesize(false, hwnd));
        }
        _ => {}
    }
}

unsafe extern "system" fn main_wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_INPUT => {
            with_app(|a| a.on_raw_input(lparam));
            return DefWindowProcW(hwnd, msg, wparam, lparam);
        }
        WM_TIMER => {
            match wparam.0 {
                TIMER_TICK => {
                    with_app(|a| a.on_tick());
                }
                TIMER_FLUSH => {
                    with_app(|a| a.flush());
                }
                TIMER_TITLE => {
                    with_app(|a| a.apply_title());
                }
                TIMER_RESUME => {
                    with_app(|a| a.check_resume());
                }
                TIMER_TASKBAR => {
                    with_app(|a| a.on_taskbar_timer());
                }
                TIMER_FULLSCREEN => {
                    with_app(|a| a.check_fullscreen());
                }
                TIMER_CAT => {
                    with_app(|a| a.on_cat_timer());
                }
                _ => {}
            }
            return LRESULT(0);
        }
        WM_WTSSESSION_CHANGE => {
            with_app(|a| a.on_session(wparam.0 as u32));
            return LRESULT(0);
        }
        WM_POWERBROADCAST => {
            with_app(|a| a.on_power(wparam.0 as u32));
            return LRESULT(1);
        }
        WM_TIMECHANGE => {
            with_app(|a| a.on_time_changed());
            return LRESULT(0);
        }
        WM_DISPLAYCHANGE => {
            with_app(|a| a.on_display_change());
        }
        WM_QUERYENDSESSION => return LRESULT(1),
        WM_ENDSESSION => {
            if wparam.0 != 0 {
                with_app(|a| a.shutdown());
            }
            return LRESULT(0);
        }
        WM_TRAY => {
            match win::loword(lparam.0 as usize) {
                WM_LBUTTONUP | WM_RBUTTONUP => {
                    with_app(|a| a.on_tray_click());
                }
                _ => {}
            }
            return LRESULT(0);
        }
        WM_SHOW_WIDGET => {
            with_app(|a| a.on_second_launch());
            return LRESULT(0);
        }
        WM_COPYDATA => {
            // Команди кімнати: dwData = IPC_MAGIC, дані — короткий рядок UTF-8.
            let cds = lparam.0 as *const windows::Win32::System::DataExchange::COPYDATASTRUCT;
            if cds.is_null() {
                return LRESULT(0);
            }
            let cds = &*cds;
            if cds.dwData != IPC_MAGIC || cds.lpData.is_null() || cds.cbData == 0 || cds.cbData > 128 {
                return LRESULT(0);
            }
            let bytes = std::slice::from_raw_parts(cds.lpData as *const u8, cds.cbData as usize);
            let ok = std::str::from_utf8(bytes).ok().and_then(|cmd| with_app(|a| a.on_ipc(cmd))).unwrap_or(false);
            return LRESULT(ok as isize);
        }
        WM_SETTINGCHANGE => {
            // Світла/темна тема панелі завдань: «ImmersiveColorSet». Перечитати дешево — без розбору рядка.
            // Тут же — «Ефекти анімації» Windows (SPI_SETCLIENTAREAANIMATION).
            with_app(|a| {
                a.on_theme_change();
                a.on_system_settings();
            });
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            return LRESULT(0);
        }
        m if m != 0 && m == TASKBAR_CREATED.load(Ordering::Relaxed) => {
            // Провідник перезапустився: іконку треба додати заново.
            with_app(|a| a.refresh_ui(true));
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

fn lparam_point(lparam: LPARAM) -> POINT {
    POINT { x: (lparam.0 & 0xFFFF) as u16 as i16 as i32, y: ((lparam.0 >> 16) & 0xFFFF) as u16 as i16 as i32 }
}

unsafe extern "system" fn widget_wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        // Уся площа — клієнтська: перетягування й кліки обробляємо самі, щоб відрізнити
        // клік (розгорнути, пауза) від перетягування і прилипати до країв під час руху.
        WM_NCHITTEST => return LRESULT(HTCLIENT as isize),
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        // Запит закрити ззовні (taskkill, менеджери задач) стосується всієї програми:
        // передаємо головному вікну, щоб записати останній пакет і вийти коректно.
        // Інакше DefWindowProc знищив би лише віджет, а збирач лишився б без нього.
        WM_CLOSE => {
            if let Ok(main) = FindWindowW(MAIN_CLASS, None) {
                let _ = PostMessageW(main, WM_CLOSE, WPARAM(0), LPARAM(0));
            }
            return LRESULT(0);
        }
        WM_SETCURSOR => {
            if win::loword(lparam.0 as usize) == HTCLIENT {
                let hand = with_app(|a| a.widget_cursor_clickable()).unwrap_or(false);
                if let Ok(c) = LoadCursorW(None, if hand { IDC_HAND } else { IDC_ARROW }) {
                    SetCursor(c);
                }
                return LRESULT(1);
            }
        }
        WM_LBUTTONDOWN => {
            SetCapture(hwnd);
            with_app(|a| {
                a.mark_own_input();
                a.widget_press();
            });
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            let mut tme = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            let _ = TrackMouseEvent(&mut tme);
            let captured = GetCapture() == hwnd;
            with_app(|a| {
                a.mark_own_input();
                if !(captured && a.widget_drag()) {
                    a.widget_hover(true);
                }
            });
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            with_app(|a| a.widget_hover(false));
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            with_app(|a| {
                a.mark_own_input();
                a.widget_release();
            });
            // Поза with_app: ReleaseCapture одразу надсилає WM_CAPTURECHANGED сюди ж.
            let _ = ReleaseCapture();
            return LRESULT(0);
        }
        WM_CAPTURECHANGED => {
            with_app(|a| a.widget_capture_lost());
            return LRESULT(0);
        }
        WM_RBUTTONUP => {
            with_app(|a| {
                a.mark_own_input();
                let r = a.widget_rect();
                a.toggle_menu(r);
            });
            return LRESULT(0);
        }
        WM_CONTEXTMENU => return LRESULT(0),
        WM_DPICHANGED => {
            let r = *(lparam.0 as *const RECT);
            with_app(|a| a.widget_dpi_changed(&r));
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

/// Запустити програму з меню (кімнату, консоль, Блокнот) напряму через CreateProcess:
/// ShellExecute підтягнув би в збирач shell32 з Провідником (+15 МБ, що лишаються назавжди).
/// Звичайний пріоритет явно: інакше дочірній процес успадкував би найнижчий пріоритет збирача.
/// Під межі Job Object він не потрапляє (JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK, limits.rs).
fn spawn(mut cmd: std::process::Command, what: &str) {
    use std::os::windows::process::CommandExt;
    use windows::Win32::System::Threading::{CREATE_NEW_CONSOLE, NORMAL_PRIORITY_CLASS};
    let console = cmd.get_program().eq_ignore_ascii_case("cmd.exe");
    let flags = NORMAL_PRIORITY_CLASS.0 | if console { CREATE_NEW_CONSOLE.0 } else { 0 };
    if let Err(e) = cmd.creation_flags(flags).spawn() {
        logf!("{what}: не вдалося запустити: {e}");
    }
}

fn mtime(p: &std::path::Path) -> Option<SystemTime> {
    std::fs::metadata(p).and_then(|m| m.modified()).ok()
}

/// Курсор над одним з наших вікон (віджет, меню)?
fn cursor_over(own: &[HWND]) -> bool {
    unsafe {
        let mut p = POINT::default();
        if GetCursorPos(&mut p).is_err() {
            return false;
        }
        let h = WindowFromPoint(p);
        if h.0.is_null() {
            return false;
        }
        let root = GetAncestor(h, GA_ROOT);
        own.iter().any(|o| !o.0.is_null() && *o == root)
    }
}

/// Панель завдань і область сповіщень (там живе наша іконка).
fn is_taskbar(hwnd: HWND) -> bool {
    let mut buf = [0u16; 64];
    let n = unsafe { GetClassNameW(hwnd, &mut buf) } as usize;
    let class = String::from_utf16_lossy(&buf[..n.min(buf.len())]);
    matches!(
        class.as_str(),
        "Shell_TrayWnd" | "Shell_SecondaryTrayWnd" | "NotifyIconOverflowWindow" | "TopLevelWindowForOverflowXamlIsland"
    )
}

unsafe extern "system" fn menu_wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_ACTIVATE => {
            if win::loword(wparam.0) == WA_INACTIVE {
                // Клік поза меню: закрити. Під час власного закриття стан зайнятий — це нормально.
                with_app(|a| a.close_menu());
            }
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            let mut tme = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            let _ = TrackMouseEvent(&mut tme);
            let p = lparam_point(lparam);
            with_app(|a| {
                a.mark_own_input();
                a.menu_hover(Some(p));
            });
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            with_app(|a| a.menu_hover(None));
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            let p = lparam_point(lparam);
            with_app(|a| a.menu_click(p));
            return LRESULT(0);
        }
        WM_SETCURSOR => {
            let mut p = POINT::default();
            let _ = GetCursorPos(&mut p);
            let mut r = RECT::default();
            let _ = GetWindowRect(hwnd, &mut r);
            let hot = with_app(|a| a.menu_hit_at(POINT { x: p.x - r.left, y: p.y - r.top })).unwrap_or(false);
            if let Ok(c) = LoadCursorW(None, if hot { IDC_HAND } else { IDC_ARROW }) {
                SetCursor(c);
            }
            return LRESULT(1);
        }
        WM_KEYDOWN => {
            with_app(|a| {
                a.mark_own_input();
                if wparam.0 == VK_ESCAPE.0 as usize {
                    a.close_menu();
                }
            });
            return LRESULT(0);
        }
        WM_CLOSE => {
            if let Ok(main) = FindWindowW(MAIN_CLASS, None) {
                let _ = PostMessageW(main, WM_CLOSE, WPARAM(0), LPARAM(0));
            }
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}
