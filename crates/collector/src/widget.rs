//! Віджет на робочому столі у двох виглядах: повний 240×120 і згорнутий 148×40 (третій вигляд —
//! сховано). Шароване вікно (UpdateLayeredWindow), намальоване tiny-skia + DirectWrite (paint.rs).
//! Не забирає фокус (WS_EX_NOACTIVATE), тож не псує облік вікон; не видно в Alt+Tab і на
//! панелі завдань (WS_EX_TOOLWINDOW). Перетягується за будь-яке місце, прилипає до країв
//! робочої області, ховається, коли на його моніторі відкрито повноекранну програму.

use crate::paint::{self, Canvas, Fonts, TextStyle, Theme};
use windows::core::{w, Result};
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromPoint, MonitorFromRect, MonitorFromWindow, HMONITOR, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    MONITOR_DEFAULTTONULL, MONITOR_DEFAULTTOPRIMARY,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Shell::{SHQueryUserNotificationState, QUNS_BUSY, QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN};
use windows::Win32::UI::WindowsAndMessaging::*;

/// Відступ від краю робочої області: як у макеті (right 16, над панеллю завдань ще 16).
const MARGIN: f32 = 16.0;
/// Ближче за стільки до відступу — прилипає.
const SNAP: f32 = 16.0;

// Повний вигляд, координати дизайну.
pub const W: f32 = 240.0;
pub const H: f32 = 120.0;
const BTN: (f32, f32, f32, f32) = (184.0, 20.0, 228.0, 64.0);
/// Стрілка згортання праворуч у рядку стану.
const COLLAPSE: (f32, f32, f32, f32) = (196.0, 82.0, 228.0, 110.0);

// Згорнутий вигляд.
pub const PW: f32 = 148.0;
pub const PH: f32 = 40.0;

const BG: u32 = 0x14232B;
const TEXT: u32 = 0xF6EAD2;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Form {
    Full,
    Pill,
}

impl Form {
    fn size(self) -> (f32, f32) {
        match self {
            Form::Full => (W, H),
            Form::Pill => (PW, PH),
        }
    }
}

/// Що під курсором.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Hot {
    None,
    /// Решта віджета: тягнути; у згорнутому вигляді клік розгортає.
    Body,
    Pause,
    Collapse,
}

#[derive(Clone, Debug, PartialEq)]
pub struct View {
    pub time: String,
    pub awake: bool,
    pub paused: bool,
    pub line: String,
    pub dot: u32,
    /// Іконка категорії (поле icon у rules.json) для згорнутого вигляду; порожньо — неактивно.
    pub icon: String,
}

#[derive(Clone, Copy, Debug)]
struct Drag {
    /// Курсор мінус лівий верхній кут вікна в момент натискання.
    grab: (i32, i32),
    start: POINT,
    moving: bool,
}

pub struct Widget {
    pub hwnd: HWND,
    pub form: Form,
    pub hot: Hot,
    /// Сховано, бо на цьому моніторі повноекранна програма.
    pub covered: bool,
    drag: Option<Drag>,
    last: Option<(View, u32, Form, Hot)>,
}

pub const CLASS: windows::core::PCWSTR = w!("BibliotekaChasuWidget");

pub fn register_class(wndproc: WNDPROC) {
    unsafe {
        let hinst = GetModuleHandleW(None).unwrap_or_default();
        let wc = WNDCLASSW {
            lpfnWndProc: wndproc,
            hInstance: hinst.into(),
            lpszClassName: CLASS,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            ..Default::default()
        };
        RegisterClassW(&wc);
    }
}

fn monitor_info(mon: HMONITOR) -> Option<MONITORINFO> {
    let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    unsafe { GetMonitorInfoW(mon, &mut mi) }.as_bool().then_some(mi)
}

/// Позиція після перетягування: цілком у робочій області, а біля краю — рівно на відступі `margin`.
/// `wa` — (ліво, верх, право, низ) робочої області монітора, усе у фізичних пікселях.
pub fn snap(x: i32, y: i32, w: i32, h: i32, wa: (i32, i32, i32, i32), margin: i32, dist: i32) -> (i32, i32) {
    fn axis(p: i32, size: i32, lo: i32, hi: i32, margin: i32, dist: i32) -> i32 {
        let p = p.clamp(lo, (hi - size).max(lo));
        if p - lo < margin + dist {
            lo + margin
        } else if hi - (p + size) < margin + dist {
            hi - size - margin
        } else {
            p
        }
    }
    (axis(x, w, wa.0, wa.2, margin, dist), axis(y, h, wa.1, wa.3, margin, dist))
}

/// Новий лівий верхній кут при зміні розміру: тримаємо той кут, що ближче до країв монітора,
/// щоб віджет у правому нижньому куті згортався туди ж, а не «від'їжджав» від краю.
pub fn anchored(pos: (i32, i32), old: (i32, i32), new: (i32, i32), wa: (i32, i32, i32, i32)) -> (i32, i32) {
    let right = pos.0 + old.0 / 2 > (wa.0 + wa.2) / 2;
    let bottom = pos.1 + old.1 / 2 > (wa.1 + wa.3) / 2;
    (
        if right { pos.0 + old.0 - new.0 } else { pos.0 },
        if bottom { pos.1 + old.1 - new.1 } else { pos.1 },
    )
}

fn rect4(r: &RECT) -> (i32, i32, i32, i32) {
    (r.left, r.top, r.right, r.bottom)
}

impl Widget {
    pub fn create(pos: Option<(i32, i32)>, form: Form) -> Result<Widget> {
        unsafe {
            let hinst = GetModuleHandleW(None)?;
            let (w, h) = form.size();
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
                CLASS,
                w!("Бібліотека часу"),
                WS_POPUP,
                0,
                0,
                w as i32,
                h as i32,
                None,
                None,
                hinst,
                None,
            )?;
            let wdg = Widget { hwnd, form, hot: Hot::None, covered: false, drag: None, last: None };
            let (x, y) = wdg.valid_position(pos);
            let _ = SetWindowPos(hwnd, HWND_TOPMOST, x, y, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE);
            Ok(wdg)
        }
    }

    pub fn scale(&self) -> f32 {
        let dpi = unsafe { GetDpiForWindow(self.hwnd) };
        if dpi == 0 { 1.0 } else { dpi as f32 / 96.0 }
    }

    pub fn size_px(&self) -> (i32, i32) {
        let s = self.scale();
        let (w, h) = self.form.size();
        ((w * s).round() as i32, (h * s).round() as i32)
    }

    fn px(&self, v: f32) -> i32 {
        (v * self.scale()).round() as i32
    }

    /// Збережена позиція, якщо вона на наявному моніторі; інакше правий нижній кут основного.
    pub fn valid_position(&self, pos: Option<(i32, i32)>) -> (i32, i32) {
        let (w, h) = self.size_px();
        if let Some((x, y)) = pos {
            let r = RECT { left: x, top: y, right: x + w, bottom: y + h };
            let mon = unsafe { MonitorFromRect(&r, MONITOR_DEFAULTTONULL) };
            if let Some(mi) = (!mon.is_invalid()).then(|| monitor_info(mon)).flatten() {
                let wa = mi.rcWork;
                // Щонайменше половина віджета має бути видима.
                let vis_w = (r.right.min(wa.right) - r.left.max(wa.left)).max(0);
                let vis_h = (r.bottom.min(wa.bottom) - r.top.max(wa.top)).max(0);
                if vis_w * 2 >= w && vis_h * 2 >= h {
                    return (x, y);
                }
            }
        }
        let mon = unsafe { MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY) };
        let wa = monitor_info(mon).map(|m| m.rcWork).unwrap_or_default();
        let m = self.px(MARGIN);
        (wa.right - w - m, wa.bottom - h - m)
    }

    pub fn position(&self) -> (i32, i32) {
        let mut r = RECT::default();
        unsafe {
            let _ = GetWindowRect(self.hwnd, &mut r);
        }
        (r.left, r.top)
    }

    fn work_area(&self) -> (i32, i32, i32, i32) {
        let mon = unsafe { MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST) };
        monitor_info(mon).map(|m| rect4(&m.rcWork)).unwrap_or_default()
    }

    fn place(&self, x: i32, y: i32, size: Option<(i32, i32)>) {
        let (w, h, flags) = match size {
            Some((w, h)) => (w, h, SWP_NOACTIVATE),
            None => (0, 0, SWP_NOSIZE | SWP_NOACTIVATE),
        };
        unsafe {
            let _ = SetWindowPos(self.hwnd, HWND_TOPMOST, x, y, w, h, flags);
        }
    }

    /// Після зміни моніторів повернути віджет на видимий екран.
    pub fn ensure_visible(&mut self) {
        let cur = self.position();
        let (x, y) = self.valid_position(Some(cur));
        if (x, y) != cur {
            self.place(x, y, None);
        }
        self.last = None;
    }

    /// Повний ↔ згорнутий; кут, ближчий до країв екрана, лишається на місці.
    pub fn set_form(&mut self, form: Form) {
        if self.form == form {
            return;
        }
        let old = self.size_px();
        let pos = self.position();
        self.form = form;
        let new = self.size_px();
        let wa = self.work_area();
        let (x, y) = anchored(pos, old, new, wa);
        let (x, y) = snap(x, y, new.0, new.1, wa, self.px(MARGIN), 0);
        self.place(x, y, Some(new));
        self.hot = Hot::None;
        self.last = None;
    }

    pub fn show(&self, on: bool) {
        unsafe {
            let _ = ShowWindow(self.hwnd, if on { SW_SHOWNOACTIVATE } else { SW_HIDE });
        }
    }

    pub fn is_visible(&self) -> bool {
        unsafe { IsWindowVisible(self.hwnd).as_bool() }
    }

    /// Що під точкою (координати клієнта, px).
    pub fn hit(&self, client_x: i32, client_y: i32) -> Hot {
        let s = self.scale();
        let (x, y) = (client_x as f32 / s, client_y as f32 / s);
        let (w, h) = self.form.size();
        let inside = |b: (f32, f32, f32, f32)| x >= b.0 && x <= b.2 && y >= b.1 && y <= b.3;
        if !inside((0.0, 0.0, w, h)) {
            return Hot::None;
        }
        match self.form {
            Form::Full if inside(BTN) => Hot::Pause,
            Form::Full if inside(COLLAPSE) => Hot::Collapse,
            _ => Hot::Body,
        }
    }

    /// Чи веде клік у цій точці до дії (для курсора-руки).
    pub fn clickable(&self, hot: Hot) -> bool {
        matches!(hot, Hot::Pause | Hot::Collapse) || (hot == Hot::Body && self.form == Form::Pill)
    }

    pub fn invalidate(&mut self) {
        self.last = None;
    }

    // ---------------------------------------------------------------- перетягування

    pub fn press(&mut self, cursor: POINT) {
        let (x, y) = self.position();
        self.drag = Some(Drag { grab: (cursor.x - x, cursor.y - y), start: cursor, moving: false });
    }

    pub fn dragging(&self) -> bool {
        self.drag.is_some_and(|d| d.moving)
    }

    /// Курсор рухається з натиснутою кнопкою. true — віджет переміщено (це перетягування, а не клік).
    pub fn drag_to(&mut self, cursor: POINT) -> bool {
        let Some(mut d) = self.drag else { return false };
        if !d.moving {
            let (tx, ty) = unsafe { (GetSystemMetrics(SM_CXDRAG), GetSystemMetrics(SM_CYDRAG)) };
            if (cursor.x - d.start.x).abs() < tx && (cursor.y - d.start.y).abs() < ty {
                return false;
            }
            d.moving = true;
            self.drag = Some(d);
        }
        let (w, h) = self.size_px();
        // Монітор під курсором: віджет переходить між екранами разом із мишею.
        let mon = unsafe { MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST) };
        let wa = monitor_info(mon).map(|m| rect4(&m.rcWork)).unwrap_or_else(|| self.work_area());
        let (x, y) = snap(cursor.x - d.grab.0, cursor.y - d.grab.1, w, h, wa, self.px(MARGIN), self.px(SNAP));
        if (x, y) != self.position() {
            self.place(x, y, None);
        }
        true
    }

    /// Кнопку відпущено (або захоплення миші втрачено). Some(true) — було перетягування.
    pub fn release(&mut self) -> Option<bool> {
        self.drag.take().map(|d| d.moving)
    }

    /// WM_DPICHANGED: новий розмір; під час перетягування позицію веде курсор.
    pub fn dpi_changed(&mut self, suggested: &RECT) {
        let (w, h) = (suggested.right - suggested.left, suggested.bottom - suggested.top);
        if let Some(d) = self.drag.as_mut() {
            let old_w = {
                let s = unsafe { GetDpiForWindow(self.hwnd) }.max(96) as f32 / 96.0;
                ((self.form.size().0 * s).round() as i32).max(1)
            };
            d.grab = (d.grab.0 * w / old_w, d.grab.1 * w / old_w);
            unsafe {
                let _ = SetWindowPos(self.hwnd, HWND_TOPMOST, 0, 0, w, h, SWP_NOMOVE | SWP_NOACTIVATE);
            }
        } else {
            self.place(suggested.left, suggested.top, Some((w, h)));
        }
        self.last = None;
    }

    /// Перемалювати, лише якщо щось змінилося.
    pub fn render(&mut self, fonts: &mut Fonts, view: &View) -> Result<()> {
        let dpi = unsafe { GetDpiForWindow(self.hwnd) }.max(96);
        let key = (view.clone(), dpi, self.form, self.hot);
        if self.last.as_ref() == Some(&key) {
            return Ok(());
        }
        let s = dpi as f32 / 96.0;
        let c = match self.form {
            Form::Full => draw(fonts, view, self.hot, s)?,
            Form::Pill => draw_pill(fonts, view, self.hot == Hot::Body, s)?,
        };
        let Some(c) = c else { return Ok(()) };
        let (x, y) = self.position();
        paint::present_layered(self.hwnd, &c, x, y)?;
        self.last = Some(key);
        Ok(())
    }
}

/// Повноекранна програма на моніторі віджета: гра, відео на весь екран, презентація.
/// Вікно на передньому плані займає весь монітор (не лише робочу область) і не має рамки
/// із заголовком, або Windows сама повідомляє про повноекранний режим.
pub fn fullscreen_covers(widget: HWND) -> bool {
    unsafe {
        let quns = SHQueryUserNotificationState().ok();
        if matches!(quns, Some(q) if q == QUNS_RUNNING_D3D_FULL_SCREEN || q == QUNS_PRESENTATION_MODE) {
            return true;
        }
        let fg = GetForegroundWindow();
        if fg.0.is_null() || fg == widget || fg == GetShellWindow() || fg == GetDesktopWindow() {
            return false;
        }
        // Робочий стіл (Progman/WorkerW) теж займає весь монітор, але це не програма.
        let mut cls = [0u16; 32];
        let n = GetClassNameW(fg, &mut cls).max(0) as usize;
        let cls = String::from_utf16_lossy(&cls[..n.min(32)]);
        if cls == "Progman" || cls == "WorkerW" {
            return false;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(fg, Some(&mut pid));
        if pid == std::process::id() {
            return false;
        }
        let mon = MonitorFromWindow(fg, MONITOR_DEFAULTTONULL);
        if mon.is_invalid() || mon != MonitorFromWindow(widget, MONITOR_DEFAULTTONEAREST) {
            return false;
        }
        let Some(mi) = monitor_info(mon) else { return false };
        let mut r = RECT::default();
        if GetWindowRect(fg, &mut r).is_err() {
            return false;
        }
        let m = mi.rcMonitor;
        let covers = r.left <= m.left && r.top <= m.top && r.right >= m.right && r.bottom >= m.bottom;
        if !covers {
            return false;
        }
        // Розгорнуте звичайне вікно з автоприховуваною панеллю завдань теж займає весь монітор,
        // але має заголовок. Повноекранні програми прибирають WS_CAPTION (браузери, плеєри, ігри).
        let style = GetWindowLongW(fg, GWL_STYLE) as u32;
        let captioned = style & WS_CAPTION.0 == WS_CAPTION.0;
        !captioned || quns == Some(QUNS_BUSY)
    }
}

/// Намалювати повний віджет у полотно з масштабом `s` (1.0 = 96 DPI).
pub fn draw(fonts: &mut Fonts, view: &View, hot: Hot, s: f32) -> Result<Option<Canvas>> {
    let Some(mut c) = Canvas::new((W * s).round() as u32, (H * s).round() as u32, s) else { return Ok(None) };

    // Розміщення — як у макеті «Міні-віджет» (flex, padding 10/12, gap 8).
    c.round_rect(0.0, 0.0, W, H, 14.0, BG);
    paint::draw_cat(&mut c, 12.0, 10.0, 1.0, view.awake, Theme::Evening);

    let time = TextStyle { family: "Podkova", weight: 700, size: 32.0, line_height: 32.0, color: TEXT };
    let small = TextStyle { family: "Nunito", weight: 700, size: 12.0, line_height: 16.2, color: 0xB9C6C2 };
    // Блок «час + підпис» (32 + 16,2) по центру рядка висотою 64.
    let top = 10.0 + (64.0 - 48.2) / 2.0;
    fonts.draw(&mut c, &time, &view.time, 96.0, top, 182.0)?;
    fonts.draw(&mut c, &small, "активно", 96.0, top + 32.0, 182.0)?;

    let btn_color = if hot == Hot::Pause { 0xF5C566 } else { 0xF0B64A };
    c.round_rect(BTN.0, BTN.1, BTN.2, BTN.3, 12.0, btn_color);
    let sym = if view.paused { "M5 3l12 7-12 7z" } else { "M4 3h4v14H4zM12 3h4v14h-4z" };
    c.svg_fill(sym, 0x241708, BTN.0 + 12.0, BTN.1 + 12.0);

    // Рядок стану: 82..110, крапка, текст з «…», стрілка згортання (30×28 праворуч).
    c.round_rect(12.0, 82.0, 228.0, 110.0, 8.0, 0x20363F);
    if hot == Hot::Collapse {
        c.round_rect(COLLAPSE.0 + 2.0, COLLAPSE.1 + 2.0, COLLAPSE.2 - 2.0, COLLAPSE.3 - 2.0, 6.0, 0x2E4D58);
    }
    c.round_rect(20.0, 91.0, 30.0, 101.0, 3.0, view.dot);
    let line = TextStyle { family: "Nunito", weight: 800, size: 13.0, line_height: 17.55, color: TEXT };
    let text = fonts.ellipsize(&line, &view.line, 190.0 - 38.0);
    fonts.draw(&mut c, &line, &text, 38.0, 82.0 + (28.0 - 17.55) / 2.0, 190.0)?;
    c.svg_line("M3 5l4 4 4-4", TEXT, 2.0, 206.0, 89.0);
    Ok(Some(c))
}

// Іконки категорій 24×24 з макета (обведення), як у кімнаті (room/src/icons.ts).
fn icon_path(name: &str) -> &'static str {
    match name {
        "doc" => "M6 3h9l4 4v14H6zM9 12h7M9 16h7",
        "chart" => "M5 20V11M11 20V5M17 20v-7M2 20h20",
        "screen" => "M4 5h16v11H4zM9 20h6M12 16v4",
        "camera" => "M3 7h12v10H3zM15 11l6-3v8l-6-3",
        "chat" => "M4 5h16v11H10l-5 4v-4H4z",
        "cap" => "M2 9l10-5 10 5-10 5zM6 11v5c3 3 9 3 12 0v-5",
        "globe" => "M12 3a9 9 0 1 0 0 18a9 9 0 1 0 0-18M3 12h18M12 3c-4 5-4 13 0 18M12 3c4 5 4 13 0 18",
        _ => "M5 12h.01M12 12h.01M19 12h.01",
    }
}

/// Згорнутий віджет 148×40 за макетом «Згорнутий віджет»: голова кота, час, значок стану.
pub fn draw_pill(fonts: &mut Fonts, view: &View, hover: bool, s: f32) -> Result<Option<Canvas>> {
    let Some(mut c) = Canvas::new((PW * s).round() as u32, (PH * s).round() as u32, s) else { return Ok(None) };
    c.round_rect(0.0, 0.0, PW, PH, 12.0, if hover { 0x1B2F38 } else { BG });

    // Кіт 28×28 (сітка 24) з відступом 10 зліва, по центру висоти.
    let k = 28.0 / 24.0;
    let (cx, cy) = (10.0, 6.0);
    c.svg_outlined("M3 4l6 4h6l6-4v10a7 7 0 0 1-7 7h-4a7 7 0 0 1-7-7z", 0x231F28, 0xD5DEDA, 1.3, cx, cy, k);
    c.svg_fill_scaled(
        "M12 8.5Q12.7 13 13.6 14.5Q18 16 16.3 18.6Q12 21.3 7.7 18.6Q6 16 10.4 14.5Q11.3 13 12 8.5z",
        0xF8F4EA,
        cx,
        cy,
        k,
    );
    c.svg_fill_scaled("M10.8 15.5h2.4l-1.2 1.5z", 0xE58F86, cx, cy, k);
    if view.awake {
        let ts = c.ts.pre_concat(tiny_skia::Transform::from_row(k, 0.0, 0.0, k, cx, cy));
        c.fill(paint::ellipse(7.3, 12.3, 2.0, 2.6), 0xFFD36B, ts);
        c.fill(paint::ellipse(16.7, 12.3, 2.0, 2.6), 0xFFD36B, ts);
        c.svg_line_scaled("M7.3 10.3v4M16.7 10.3v4", 0x231F28, 1.3, false, cx, cy, k);
    } else {
        c.svg_line_scaled("M5.5 12q1.7 1.9 3.6 0M14.9 12q1.7 1.9 3.6 0", 0xF8F4EA, 1.6, true, cx, cy, k);
    }

    // Час: Podkova 700 23, від x = 10 + 28 + 9.
    let time = TextStyle { family: "Podkova", weight: 700, size: 23.0, line_height: 23.0, color: TEXT };
    fonts.draw(&mut c, &time, &view.time, 47.0, (PH - 23.0) / 2.0, 105.0)?;

    // Значок 26×26 праворуч (відступ 8): колір і іконка категорії, місяць — неактивно, пауза.
    let (bg, icon, sw) = if view.paused {
        (TEXT, "M8 5v14M16 5v14", 4.0)
    } else if view.awake && !view.icon.is_empty() {
        (view.dot, icon_path(&view.icon), 2.2)
    } else {
        (0xA3AFBA, "M20 14.5A8.5 8.5 0 1 1 10.5 4 7 7 0 0 0 20 14.5z", 2.2)
    };
    let (bx, by) = (PW - 8.0 - 26.0, (PH - 26.0) / 2.0);
    c.round_rect(bx, by, bx + 26.0, by + 26.0, 7.0, bg);
    c.svg_line_scaled(icon, 0x1B1511, sw, true, bx + 4.5, by + 4.5, 17.0 / 24.0);
    Ok(Some(c))
}

/// `collector.exe --preview <папка>`: віджет у обох виглядах і станах на 100% і 150%,
/// меню трею, аркуш іконок трею та кіт у трьох темах — у BMP, для перевірки без запуску збирача.
pub fn preview(dir: &std::path::Path) -> Result<()> {
    let _ = std::fs::create_dir_all(dir);
    let mut fonts = Fonts::new()?;
    let v = |time: &str, awake, paused, line: &str, dot, icon: &str| View {
        time: time.into(),
        awake,
        paused,
        line: line.into(),
        dot,
        icon: icon.into(),
    };
    let states = [
        ("live", v("3:37", true, false, "Документи і ТЗ", 0xE8AE35, "doc")),
        ("idle", v("3:37", false, false, "Неактивно 12 хв", 0xA3AFBA, "")),
        ("paused", v("3:37", false, true, "Запис на паузі з 13:15", 0xF6EAD2, "")),
        ("long", v("10:05", true, false, "Дуже довга назва вікна, що не влазить у рядок", 0x4C98C4, "globe")),
    ];
    for scale in [1.0f32, 1.5] {
        let pct = (scale * 100.0) as i32;
        for (name, v) in &states {
            if let Some(c) = draw(&mut fonts, v, Hot::None, scale)? {
                let _ = paint::save_bmp(&c, &dir.join(format!("widget-{name}-{pct}.bmp")));
            }
            if let Some(c) = draw_pill(&mut fonts, v, false, scale)? {
                let _ = paint::save_bmp(&c, &dir.join(format!("pill-{name}-{pct}.bmp")));
            }
        }
        if let Some(c) = draw(&mut fonts, &states[0].1, Hot::Collapse, scale)? {
            let _ = paint::save_bmp(&c, &dir.join(format!("widget-hover-collapse-{pct}.bmp")));
        }
    }
    crate::menu::preview(&mut fonts, dir)?;
    let _ = crate::tray::preview_sheet(&dir.join("tray-icons.bmp"));
    for (theme, bg, tname) in [(Theme::Evening, 0x14232B, "evening"), (Theme::Shelf, 0x6B4A2E, "shelf"), (Theme::Day, 0xEFE6D2, "day")] {
        for scale in [1.0f32, 1.25, 1.5] {
            let Some(mut c) = Canvas::new((160.0 * scale) as u32, (64.0 * scale) as u32, scale) else { continue };
            c.round_rect(0.0, 0.0, 160.0, 64.0, 0.0, bg);
            paint::draw_cat(&mut c, 0.0, 0.0, 1.0, true, theme);
            paint::draw_cat(&mut c, 80.0, 0.0, 1.0, false, theme);
            let _ = paint::save_bmp(&c, &dir.join(format!("cat-{tname}-{}.bmp", (scale * 100.0) as i32)));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const WA: (i32, i32, i32, i32) = (0, 0, 1920, 1032); // 1920×1080 з панеллю завдань 48

    #[test]
    fn snaps_to_edges_with_margin() {
        // Майже в правому нижньому куті → рівно на відступі 16.
        assert_eq!(snap(1660, 890, 240, 120, WA, 16, 16), (1664, 896));
        // Посередині — без змін.
        assert_eq!(snap(800, 400, 240, 120, WA, 16, 16), (800, 400));
        // Винесений за край — повертається всередину й прилипає.
        assert_eq!(snap(-100, 2000, 240, 120, WA, 16, 16), (16, 896));
        // Другий монітор ліворуч з від'ємними координатами.
        assert_eq!(snap(-1900, 10, 148, 40, (-1920, 0, 0, 1080), 16, 16), (-1904, 16));
    }

    #[test]
    fn collapse_keeps_nearest_corner() {
        // Правий нижній кут: правий і нижній краї лишаються на місці.
        assert_eq!(anchored((1664, 896), (240, 120), (148, 40), WA), (1756, 976));
        // Лівий верхній: лівий верхній кут на місці.
        assert_eq!(anchored((16, 16), (240, 120), (148, 40), WA), (16, 16));
        // І назад: розгортання з правого нижнього кута не виходить за екран.
        assert_eq!(anchored((1756, 976), (148, 40), (240, 120), WA), (1664, 896));
    }
}
