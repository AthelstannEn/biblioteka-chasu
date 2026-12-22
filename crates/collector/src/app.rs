//! Головний цикл збирача: приховане вікно, хуки, таймери, трей, віджет.
//!
//! Усе працює в одному потоці. Події приходять через чергу повідомлень:
//! SetWinEventHook (WINEVENT_OUTOFCONTEXT), WM_INPUT, WM_TIMER, сесія, живлення.
//! Опитування вікна немає: таймер раз на 10 с лише перевіряє неактивність,
//! сон і північ.

use crate::gfx::{self, Gfx};
use crate::paths::Paths;
use crate::procinfo::{self, ProcCache};
use crate::rawinput::InputState;
use crate::tray::{self, MenuState, Tray, WM_TRAY};
use crate::widget::{self, View, Widget};
use crate::{autostart, logf, win};
use chas_core::db::Db;
use chas_core::model::{InputCounts, MinuteInputs};
use chas_core::rules::Rules;
use chas_core::settings::Settings;
use chas_core::time::{day_start_utc, fmt_clock, fmt_hmm, local_day, DAY, MIN};
use chas_core::tracker::{FgWindow, Status, Tracker, TrackerConfig};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU32, Ordering};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::RemoteDesktop::{WTSRegisterSessionNotification, WTSUnRegisterSessionNotification};
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::Input::KeyboardAndMouse::{TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT};
const WM_MOUSELEAVE: u32 = 0x02A3;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::*;

const MAIN_CLASS: PCWSTR = w!("BibliotekaChasuMain");
pub const WM_SHOW_WIDGET: u32 = WM_APP + 2;
/// Віджет (усі три вигляди) з'явиться на етапі 4; до того код є, але вимкнений.
const WIDGET_ENABLED: bool = false;

const TIMER_TICK: usize = 1;
const TIMER_FLUSH: usize = 2;
const TIMER_TITLE: usize = 3;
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
    gfx: Option<Gfx>,
    tray: Tray,
    widget: Option<Widget>,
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
    last_flush: i64,
    db_today_active: i64,
    today_start: i64,
    purged_day: i64,
    stopped: bool,
}

fn tracker_config(s: &Settings) -> TrackerConfig {
    TrackerConfig {
        idle_ms: s.idle_threshold_sec as i64 * 1000,
        store_titles: s.store_titles,
        ..TrackerConfig::default()
    }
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

        let (settings, err) = Settings::load_or_create(&paths.settings);
        if let Some(e) = err {
            logf!("{e}");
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

        let now = win::now_ms();
        let tz = win::tz_offset_min();
        let paused_since = settings.paused.then(|| settings.paused_since_ms.unwrap_or(now));
        let tracker = Tracker::new(tracker_config(&settings), now, win::mono_ms(), tz, paused_since);
        let tray = Tray::new(hwnd);
        let gfx: Option<Gfx> = None;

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

        let app = App {
            paths,
            settings,
            rules,
            db,
            tracker,
            gfx,
            tray,
            widget: None,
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
            last_flush: now,
            db_today_active: 0,
            today_start: 0,
            purged_day: i64::MIN,
            stopped: false,
        };
        APP.with(|c| *c.borrow_mut() = Some(app));
        logf!("запуск, версія {}", env!("CARGO_PKG_VERSION"));

        with_app(|a| {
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
        let counts = self.input.handle(lparam, self.settings.count_mouse && counting, self.settings.count_keys && counting);
        if matches!(status, Status::Idle { .. }) {
            // Будь-яке введення (навіть рух) повертає з неактивності одразу.
            let now = win::now_ms();
            self.tracker.on_activity_check(now, win::last_input_ms(now));
            self.refresh_ui(false);
        }
        if let Some(c) = counts {
            self.add_counts(c);
        }
    }

    fn add_counts(&mut self, c: InputCounts) {
        let now = win::now_ms();
        let tz = self.tracker.tz();
        self.minutes.entry(now.div_euclid(MIN)).or_insert((tz, InputCounts::default())).1.add(&c);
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
        self.tracker.on_tick(now, win::mono_ms(), tz, win::last_input_ms(now));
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
        let now = win::now_ms();
        let batch = self.tracker.take_flush(now);
        let inputs: Vec<MinuteInputs> =
            std::mem::take(&mut self.minutes).into_iter().map(|(m, (tz, c))| (m, tz, c)).collect();
        match self.db.write_batch(&batch.closed, batch.open.as_ref(), &inputs) {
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
        self.refresh_ui(false);
    }

    pub fn toggle_pause(&mut self) {
        let now = win::now_ms();
        if self.tracker.is_paused() {
            self.tracker.unpause(now);
            self.settings.paused = false;
            self.settings.paused_since_ms = None;
        } else {
            self.tracker.pause(now);
            self.settings.paused = true;
            self.settings.paused_since_ms = Some(now);
        }
        self.save_settings();
        self.flush();
        self.refresh_ui(false);
    }

    fn save_settings(&self) {
        if let Err(e) = self.settings.save(&self.paths.settings) {
            logf!("settings.json: {e}");
        }
    }

    pub fn show_widget(&mut self, on: bool, save: bool) {
        if on && self.widget.is_none() {
            match Widget::create(self.settings.widget.x.zip(self.settings.widget.y)) {
                Ok(w) => self.widget = Some(w),
                Err(e) => {
                    logf!("віджет: {e}");
                    return;
                }
            }
        }
        if let Some(w) = self.widget.as_mut() {
            w.invalidate();
        }
        if on {
            self.refresh_ui(false);
        }
        if let Some(w) = self.widget.as_ref() {
            w.show(on);
        }
        if save {
            self.settings.widget.visible = on;
            self.save_settings();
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

    pub fn widget_in_button(&self, x: i32, y: i32) -> bool {
        self.widget.as_ref().is_some_and(|w| w.in_button(x, y))
    }

    pub fn widget_hover(&mut self, hover: bool) {
        if let Some(w) = self.widget.as_mut() {
            if w.hover != hover {
                w.hover = hover;
                self.refresh_ui(false);
            }
        }
    }

    pub fn widget_dpi_changed(&mut self, suggested: &RECT) {
        if let Some(w) = self.widget.as_mut() {
            unsafe {
                let _ = SetWindowPos(
                    w.hwnd,
                    HWND_TOPMOST,
                    suggested.left,
                    suggested.top,
                    suggested.right - suggested.left,
                    suggested.bottom - suggested.top,
                    SWP_NOACTIVATE,
                );
            }
            w.invalidate();
        }
        self.refresh_ui(false);
    }

    fn today_active_ms(&self, now: i64) -> i64 {
        self.db_today_active + self.tracker.unflushed_active_ms(now, self.today_start, self.last_flush)
    }

    fn view(&self, now: i64) -> View {
        let status = self.tracker.status();
        let tz = self.tracker.tz();
        let (line, dot) = match &status {
            Status::Active => match self.tracker.foreground() {
                Some(f) => {
                    let m = self.rules.classify(&f.exe, f.title.as_deref());
                    let cat = self.rules.category(m.category);
                    (
                        cat.map_or_else(|| "Інше".to_string(), |c| c.name.clone()),
                        cat.map_or(0xA3AFBA, |c| gfx::parse_hex(&c.color)),
                    )
                }
                None => ("Очікую вікно".to_string(), 0xA3AFBA),
            },
            Status::Excluded => ("Не записується".to_string(), 0xA3AFBA),
            Status::Idle { since_ms } => (format!("Неактивно {} хв", ((now - since_ms) / MIN).max(0)), 0xA3AFBA),
            Status::Paused { since_ms } => (format!("Запис на паузі з {}", fmt_clock(*since_ms, tz)), 0xF6EAD2),
            Status::Away => ("Екран заблоковано".to_string(), 0xA3AFBA),
        };
        View {
            time: fmt_hmm(self.today_active_ms(now)),
            awake: matches!(status, Status::Active | Status::Excluded),
            paused: matches!(status, Status::Paused { .. }),
            line,
            dot,
        }
    }

    fn refresh_ui(&mut self, force_tray: bool) {
        let now = win::now_ms();
        let view = self.view(now);
        let tip = if view.paused {
            format!("Бібліотека часу — {} активно, запис на паузі", view.time)
        } else {
            format!("Бібліотека часу — {} активно", view.time)
        };
        self.tray.update(view.awake, &tip, force_tray);
        if self.widget.as_ref().is_some_and(|w| w.is_visible() || force_tray) && self.gfx.is_none() {
            self.gfx = Gfx::new().ok();
        }
        if let (Some(w), Some(g)) = (self.widget.as_mut(), self.gfx.as_ref()) {
            if w.is_visible() || force_tray {
                if let Err(e) = w.render(g, &view) {
                    logf!("малювання віджета: {e}");
                }
            }
        }
    }

    pub fn menu_state(&self) -> MenuState {
        MenuState {
            paused: self.tracker.is_paused(),
            widget_visible: self.widget.as_ref().is_some_and(|w| w.is_visible()),
            autostart: autostart::is_enabled(),
        }
    }

    pub fn handle_cmd(&mut self, id: usize) {
        match id {
            tray::cmd::PAUSE => self.toggle_pause(),
            tray::cmd::WIDGET => {
                let visible = self.widget.as_ref().is_some_and(|w| w.is_visible());
                self.show_widget(!visible, true);
            }
            tray::cmd::SUMMARY => {
                self.flush();
                let chas = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join("chas.exe")));
                if let Some(chas) = chas {
                    let args = win::wide(&format!("/k \"\"{}\" summary\"", chas.display()));
                    unsafe {
                        ShellExecuteW(None, w!("open"), w!("cmd.exe"), PCWSTR(args.as_ptr()), None, SW_SHOWNORMAL);
                    }
                }
            }
            tray::cmd::FOLDER => {
                let dir = win::wide(&self.paths.dir.display().to_string());
                unsafe {
                    ShellExecuteW(None, w!("open"), PCWSTR(dir.as_ptr()), None, None, SW_SHOWNORMAL);
                }
            }
            tray::cmd::RELOAD => self.reload(),
            tray::cmd::AUTOSTART => {
                let on = !autostart::is_enabled();
                if !autostart::set(on) {
                    logf!("не вдалося змінити автозапуск");
                }
            }
            tray::cmd::EXIT => unsafe {
                let _ = DestroyWindow(self.hwnd);
            },
            _ => {}
        }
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
        // Пауза й позиція віджета лишаються такими, як зараз у збирачі.
        let keep = (self.settings.paused, self.settings.paused_since_ms, self.settings.widget.clone());
        self.settings = settings;
        (self.settings.paused, self.settings.paused_since_ms, self.settings.widget) = keep;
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

fn show_menu(owner: HWND) {
    let Some(st) = with_app(|a| a.menu_state()) else { return };
    // Меню — модальний цикл; стан у цей час не позичений.
    let id = Tray::show_menu(owner, &st);
    if id != 0 {
        with_app(|a| a.handle_cmd(id));
    }
}

fn main_hwnd() -> HWND {
    with_app(|a| a.hwnd).unwrap_or_default()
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
                WM_LBUTTONUP | WM_RBUTTONUP | WM_CONTEXTMENU => show_menu(hwnd),
                _ => {}
            }
            return LRESULT(0);
        }
        WM_SHOW_WIDGET => {
            if WIDGET_ENABLED {
                with_app(|a| a.show_widget(true, true));
            }
            return LRESULT(0);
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
        WM_NCHITTEST => {
            let p = lparam_point(lparam);
            let mut r = RECT::default();
            let _ = GetWindowRect(hwnd, &mut r);
            let inside = with_app(|a| a.widget_in_button(p.x - r.left, p.y - r.top)).unwrap_or(false);
            return LRESULT(if inside { HTCLIENT as isize } else { HTCAPTION as isize });
        }
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_SETCURSOR => {
            if win::loword(lparam.0 as usize) == HTCLIENT {
                if let Ok(c) = LoadCursorW(None, IDC_HAND) {
                    SetCursor(c);
                }
                return LRESULT(1);
            }
        }
        WM_MOUSEMOVE => {
            let mut tme = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            let _ = TrackMouseEvent(&mut tme);
            with_app(|a| a.widget_hover(true));
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            with_app(|a| a.widget_hover(false));
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            with_app(|a| a.toggle_pause());
            return LRESULT(0);
        }
        WM_RBUTTONUP | WM_NCRBUTTONUP => {
            show_menu(main_hwnd());
            return LRESULT(0);
        }
        WM_CONTEXTMENU => return LRESULT(0),
        WM_EXITSIZEMOVE => {
            with_app(|a| a.save_widget_position());
            return LRESULT(0);
        }
        WM_DPICHANGED => {
            let r = *(lparam.0 as *const RECT);
            with_app(|a| a.widget_dpi_changed(&r));
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}
