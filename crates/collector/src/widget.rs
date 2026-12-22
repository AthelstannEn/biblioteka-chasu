//! Віджет на робочому столі у двох виглядах: повний 240×120 і згорнутий 148×40 (третій вигляд —
//! сховано). Шароване вікно (UpdateLayeredWindow), намальоване tiny-skia + DirectWrite (paint.rs).
//! Не забирає фокус (WS_EX_NOACTIVATE), тож не псує облік вікон; не видно в Alt+Tab і на
//! панелі завдань (WS_EX_TOOLWINDOW). Перетягується за будь-яке місце, прилипає до країв
//! робочої області, ховається, коли на його моніторі відкрито повноекранну програму.

use crate::catmotion::Frame;
use crate::paint::{self, Canvas, Fonts, LayeredSurface, TextStyle, Theme};
use chas_core::settings::CatMotion;
use windows::core::{w, Result};
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromPoint, MonitorFromRect, MonitorFromWindow, HMONITOR, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    MONITOR_DEFAULTTONULL, MONITOR_DEFAULTTOPRIMARY,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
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
    /// Скільки перевірок поспіль повноекранного вікна вже немає (повертаємо після двох).
    pub clear_checks: u8,
    drag: Option<Drag>,
    last: Option<(View, u32, Form, Hot)>,
    /// Віджет без кота в постійному DIB; кіт накладається з атласу.
    surface: Option<LayeredSurface>,
    /// Пікселі ділянки кота без кота: під кожен новий кадр.
    under: Vec<u8>,
    atlas: Option<Atlas>,
    cat: Frame,
    mode: CatMotion,
}

/// Прямокутник у пікселях: x, y, ширина, висота.
type Rect = (i32, i32, i32, i32);

/// Готові кадри кота одним атласом: малюються один раз (для вигляду, масштабу екрана й
/// режиму руху), далі кожен кадр — лише копія пікселів. Під час руху вектори не малюються.
///
/// Повністю зберігаються лише базові пози (сидить, спить). Решта кадрів — прямокутник,
/// у якому вони відрізняються від найближчої бази: кліпання — самі очі, хвіст — хвіст.
/// Так атлас у кілька разів менший, а при зміні кадру оновлюється лише ця ділянка.
struct Atlas {
    form: Form,
    dpi: u32,
    mode: CatMotion,
    /// Ділянка кота у вікні, px.
    rect: Rect,
    frames: Vec<Frame>,
    /// Для кожного кадру — номер запису в `entries`; однакові кадри мають один запис.
    slot: Vec<usize>,
    entries: Vec<Entry>,
    px: Vec<u8>,
}

struct Entry {
    /// Запис повного кадру, з якого береться все поза `r`; для повного кадру — він сам.
    base: usize,
    /// Збережена ділянка відносно `Atlas::rect`.
    r: Rect,
    /// Де в `px` починаються її пікселі (BGRA з перемноженою альфою, рядок за рядком).
    off: usize,
}

/// Ділянка кота в координатах дизайну: з запасом на хвіст, вухо й підскок, але не заходить
/// на час праворуч і рядок стану знизу.
fn cat_area(form: Form) -> (f32, f32, f32, f32) {
    match form {
        Form::Full => (6.0, 2.0, 92.0, 80.0),
        Form::Pill => (5.0, 1.0, 43.0, 39.0),
    }
}

/// Найменший прямокутник, де два кадри різняться (None — однакові).
fn diff_box(a: &[u8], b: &[u8], w: i32, h: i32) -> Option<Rect> {
    let (mut x0, mut y0, mut x1, mut y1) = (w, h, -1, -1);
    for y in 0..h {
        for x in 0..w {
            let i = ((y * w + x) * 4) as usize;
            if a[i..i + 4] != b[i..i + 4] {
                x0 = x0.min(x);
                x1 = x1.max(x);
                y0 = y0.min(y);
                y1 = y1.max(y);
            }
        }
    }
    (x1 >= 0).then_some((x0, y0, x1 - x0 + 1, y1 - y0 + 1))
}

/// Охопний прямокутник двох.
fn union(a: Rect, b: Rect) -> Rect {
    let (x0, y0) = (a.0.min(b.0), a.1.min(b.1));
    let (x1, y1) = ((a.0 + a.2).max(b.0 + b.2), (a.1 + a.3).max(b.1 + b.3));
    (x0, y0, x1 - x0, y1 - y0)
}

impl Atlas {
    fn build(form: Form, dpi: u32, mode: CatMotion) -> Option<Atlas> {
        let s = dpi as f32 / 96.0;
        let (l, t, r, b) = cat_area(form);
        let rect = ((l * s).floor() as i32, (t * s).floor() as i32, ((r - l) * s).ceil() as i32, ((b - t) * s).ceil() as i32);
        let (w, h) = (rect.2, rect.3);
        let frames = Frame::all(mode);
        let mut imgs: Vec<Vec<u8>> = Vec::with_capacity(frames.len());
        let mut slot = Vec::with_capacity(frames.len());
        let mut entries: Vec<Entry> = Vec::new();
        // Повні записи: (номер запису, номер кадру в imgs).
        let mut full: Vec<(usize, usize)> = Vec::new();
        let mut px: Vec<u8> = Vec::new();
        for &f in &frames {
            let mut c = Canvas::new(w as u32, h as u32, s)?;
            c.ts = tiny_skia::Transform::from_row(s, 0.0, 0.0, s, -rect.0 as f32, -rect.1 as f32);
            draw_cat_into(&mut c, form, f);
            let img = c.bgra_premul();
            if let Some(j) = imgs.iter().position(|p| *p == img) {
                slot.push(slot[j]);
                imgs.push(img);
                continue;
            }
            // Найближча база: найменша ділянка відмінностей.
            let best =
                full.iter().filter_map(|&(e, k)| diff_box(&img, &imgs[k], w, h).map(|r| (e, r))).min_by_key(|(_, r)| r.2 * r.3);
            let off = px.len();
            let e = entries.len();
            match best {
                // Більше половини ділянки змінилося — зберегти кадр повністю, він стане базою.
                Some((base, r)) if r.2 * r.3 * 2 <= w * h => {
                    for y in r.1..r.1 + r.3 {
                        let i = ((y * w + r.0) * 4) as usize;
                        px.extend_from_slice(&img[i..i + (r.2 * 4) as usize]);
                    }
                    entries.push(Entry { base, r, off });
                }
                _ => {
                    px.extend_from_slice(&img);
                    entries.push(Entry { base: e, r: (0, 0, w, h), off });
                    full.push((e, imgs.len()));
                }
            }
            slot.push(e);
            imgs.push(img);
        }
        px.shrink_to_fit();
        Some(Atlas { form, dpi, mode, rect, frames, slot, entries, px })
    }

    /// Запис кадру. Кадра немає в атласі (режим щойно змінився) — базова поза.
    fn entry(&self, f: Frame) -> usize {
        let i = self.frames.iter().position(|&x| x == f).unwrap_or(if matches!(f, Frame::Sleep(_)) { 1 } else { 0 });
        self.slot[i]
    }

    /// Піксель кадру (відносно `rect`).
    fn px_at(&self, e: usize, x: i32, y: i32) -> &[u8] {
        let en = &self.entries[e];
        let (rx, ry, rw, rh) = en.r;
        if x >= rx && x < rx + rw && y >= ry && y < ry + rh {
            let i = en.off + (((y - ry) * rw + (x - rx)) * 4) as usize;
            &self.px[i..i + 4]
        } else {
            self.px_at(en.base, x, y)
        }
    }

    /// Що перемалювати при зміні кадру `a` на `b` (відносно `rect`).
    fn dirty(&self, a: usize, b: usize) -> Rect {
        let (ea, eb) = (&self.entries[a], &self.entries[b]);
        if ea.base == eb.base {
            union(ea.r, eb.r)
        } else {
            (0, 0, self.rect.2, self.rect.3)
        }
    }

    /// Накласти кадр `e` на ділянку `r` (відносно ділянки кота з лівим верхнім кутом `org` у `dst`):
    /// під ним — `under` (уся ділянка кота без кота).
    fn blit(&self, dst: &mut [u8], dst_w: i32, org: (i32, i32), under: &[u8], e: usize, r: Rect) {
        for y in r.1..r.1 + r.3 {
            for x in r.0..r.0 + r.2 {
                let u = ((y * self.rect.2 + x) * 4) as usize;
                let d = (((org.1 + y) * dst_w + org.0 + x) * 4) as usize;
                paint::blend_px(&mut dst[d..d + 4], &under[u..u + 4], self.px_at(e, x, y));
            }
        }
    }
}

/// Кіт у вигляді віджета: на подушці в повному, голова в згорнутому.
fn draw_cat_into(c: &mut Canvas, form: Form, f: Frame) {
    match form {
        Form::Full => paint::draw_cat_frame(c, 12.0, 10.0, 1.0, f, Theme::Evening),
        Form::Pill => paint::draw_cat_head(c, 10.0, 6.0, f, Theme::Evening),
    }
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
    (if right { pos.0 + old.0 - new.0 } else { pos.0 }, if bottom { pos.1 + old.1 - new.1 } else { pos.1 })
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
            let wdg = Widget {
                hwnd,
                form,
                hot: Hot::None,
                covered: false,
                clear_checks: 0,
                drag: None,
                last: None,
                surface: None,
                under: Vec::new(),
                atlas: None,
                cat: Frame::Awake,
                mode: CatMotion::Calm,
            };
            let (x, y) = wdg.valid_position(pos);
            let _ = SetWindowPos(hwnd, HWND_TOPMOST, x, y, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE);
            Ok(wdg)
        }
    }

    pub fn scale(&self) -> f32 {
        let dpi = unsafe { GetDpiForWindow(self.hwnd) };
        if dpi == 0 {
            1.0
        } else {
            dpi as f32 / 96.0
        }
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

    /// Перемалювати, лише якщо щось змінилося (крім кота: його міняє set_cat).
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
        if !self.atlas.as_ref().is_some_and(|a| a.form == self.form && a.dpi == dpi && a.mode == self.mode) {
            self.atlas = Atlas::build(self.form, dpi, self.mode);
        }
        let (w, h) = (c.pm.width() as i32, c.pm.height() as i32);
        if !self.surface.as_ref().is_some_and(|sf| sf.w == w && sf.h == h) {
            self.surface = None;
            self.surface = Some(LayeredSurface::new(w, h)?);
        }
        let Some(sf) = self.surface.as_mut() else { return Ok(()) };
        let px = c.bgra_premul();
        sf.pixels().copy_from_slice(&px);
        if let Some(a) = self.atlas.as_ref() {
            paint::copy_rect(&px, w, a.rect, &mut self.under);
            a.blit(sf.pixels(), w, (a.rect.0, a.rect.1), &self.under, a.entry(self.cat), (0, 0, a.rect.2, a.rect.3));
        }
        sf.present(self.hwnd, x, y)?;
        self.last = Some(key);
        Ok(())
    }

    pub fn cat_frame(&self) -> Frame {
        self.cat
    }

    /// Показати кадр кота: перемальовується лише його ділянка і лише коли кадр інший.
    pub fn set_cat(&mut self, f: Frame) -> Result<()> {
        if f == self.cat {
            return Ok(());
        }
        let old = self.cat;
        self.cat = f;
        let shown = self.last.is_some() && self.is_visible();
        let (Some(sf), Some(a)) = (self.surface.as_mut(), self.atlas.as_ref()) else { return Ok(()) };
        let (eo, en) = (a.entry(old), a.entry(f));
        // Невидимий віджет не малюється; однакові пікселі (вухо в згорнутому) — теж.
        if !shown || eo == en {
            return Ok(());
        }
        let r = a.dirty(eo, en);
        let w = sf.w;
        a.blit(sf.pixels(), w, (a.rect.0, a.rect.1), &self.under, en, r);
        sf.present_dirty(self.hwnd, (a.rect.0 + r.0, a.rect.1 + r.1, r.2, r.3))
    }

    /// Режим руху змінився: атлас із потрібним набором кадрів — під час наступного малювання.
    pub fn set_cat_mode(&mut self, mode: CatMotion) {
        if mode != self.mode {
            self.mode = mode;
            self.last = None;
        }
    }
}

/// Повноекранне вікно на моніторі віджета (гра, відео на весь екран, презентація), якщо є.
///
/// Вікно на передньому плані займає весь монітор, а не лише робочу область, і воно не
/// розгорнуте кнопкою «□»: розгорнуте вікно з автоприховуваною панеллю завдань теж займає
/// весь монітор, але віджет під ним має лишатися. Лише геометрія вікна: системні запити
/// стану оболонки (SHQueryUserNotificationState) тягнуть у процес половину Провідника
/// (+15 МБ) і відповідають по-різному залежно від того, чи видно сам віджет.
pub fn fullscreen_window(widget: HWND) -> Option<HWND> {
    unsafe {
        let fg = GetForegroundWindow();
        if fg.0.is_null() || fg == widget || fg == GetShellWindow() || fg == GetDesktopWindow() {
            return None;
        }
        if !IsWindowVisible(fg).as_bool() || IsIconic(fg).as_bool() || IsZoomed(fg).as_bool() {
            return None;
        }
        // Робочий стіл (Progman/WorkerW) теж займає весь монітор, але це не програма.
        let mut cls = [0u16; 32];
        let n = GetClassNameW(fg, &mut cls).max(0) as usize;
        let cls = String::from_utf16_lossy(&cls[..n.min(32)]);
        if cls == "Progman" || cls == "WorkerW" {
            return None;
        }
        let mon = MonitorFromWindow(fg, MONITOR_DEFAULTTONULL);
        if mon.is_invalid() || mon != MonitorFromWindow(widget, MONITOR_DEFAULTTONEAREST) {
            return None;
        }
        let m = monitor_info(mon)?.rcMonitor;
        let mut r = RECT::default();
        GetWindowRect(fg, &mut r).ok()?;
        (r.left <= m.left && r.top <= m.top && r.right >= m.right && r.bottom >= m.bottom).then_some(fg)
    }
}

/// Намалювати повний віджет у полотно з масштабом `s` (1.0 = 96 DPI).
pub fn draw(fonts: &mut Fonts, view: &View, hot: Hot, s: f32) -> Result<Option<Canvas>> {
    let Some(mut c) = Canvas::new((W * s).round() as u32, (H * s).round() as u32, s) else { return Ok(None) };

    // Розміщення — як у макеті «Міні-віджет» (flex, padding 10/12, gap 8).
    c.round_rect(0.0, 0.0, W, H, 14.0, BG);
    // Кіт — окремо, з атласу кадрів (Widget::render і set_cat).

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

    // Кіт 28×28 (сітка 24) з відступом 10 зліва — окремо, з атласу кадрів.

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
            let pose = if v.awake { Frame::Awake } else { Frame::Sleep(0) };
            if let Some(mut c) = draw(&mut fonts, v, Hot::None, scale)? {
                draw_cat_into(&mut c, Form::Full, pose);
                let _ = paint::save_bmp(&c, &dir.join(format!("widget-{name}-{pct}.bmp")));
            }
            if let Some(mut c) = draw_pill(&mut fonts, v, false, scale)? {
                draw_cat_into(&mut c, Form::Pill, pose);
                let _ = paint::save_bmp(&c, &dir.join(format!("pill-{name}-{pct}.bmp")));
            }
        }
        // Аркуш кадрів атласу: обидва вигляди, усі кадри «Жвавого» режиму.
        for form in [Form::Full, Form::Pill] {
            if let Some(a) = Atlas::build(form, (96.0 * scale) as u32, CatMotion::Lively) {
                let (fw, fh) = (a.rect.2, a.rect.3);
                let n = a.frames.len() as i32;
                if let Some(mut sheet) = Canvas::new((fw * n) as u32, fh as u32, 1.0) {
                    sheet.round_rect(0.0, 0.0, (fw * n) as f32, fh as f32, 0.0, BG);
                    let mut px = sheet.bgra_premul();
                    let mut under = Vec::new();
                    paint::copy_rect(&px, fw * n, (0, 0, fw, fh), &mut under);
                    for (i, &f) in a.frames.iter().enumerate() {
                        a.blit(&mut px, fw * n, (i as i32 * fw, 0), &under, a.entry(f), (0, 0, fw, fh));
                    }
                    let name = if form == Form::Full { "full" } else { "pill" };
                    let _ = paint::save_bgra_bmp(&px, fw * n, fh, &dir.join(format!("cat-frames-{name}-{pct}.bmp")));
                }
            }
        }
        if let Some(mut c) = draw(&mut fonts, &states[0].1, Hot::Collapse, scale)? {
            draw_cat_into(&mut c, Form::Full, Frame::Awake);
            let _ = paint::save_bmp(&c, &dir.join(format!("widget-hover-collapse-{pct}.bmp")));
        }
    }
    crate::menu::preview(&mut fonts, dir)?;
    let _ = crate::tray::preview_sheet(&dir.join("tray-icons.bmp"));
    for (theme, bg, tname) in
        [(Theme::Evening, 0x14232B, "evening"), (Theme::Shelf, 0x6B4A2E, "shelf"), (Theme::Day, 0xEFE6D2, "day")]
    {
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
    fn atlas_sizes() {
        // Атлас малюється один раз; однакові кадри зберігаються один раз.
        for form in [Form::Full, Form::Pill] {
            for dpi in [96, 144, 192] {
                for mode in [CatMotion::Still, CatMotion::Calm, CatMotion::Lively] {
                    let a = Atlas::build(form, dpi, mode).expect("атлас");
                    let (w, h) = (a.rect.2, a.rect.3);
                    let s = dpi as f32 / 96.0;
                    let bases = a.entries.iter().enumerate().filter(|(i, e)| e.base == *i).count();
                    println!(
                        "{form:?} {dpi} {mode:?}: {} кадрів, {} записів, {} повних, {} КБ (без стиснення {} КБ)",
                        a.frames.len(),
                        a.entries.len(),
                        bases,
                        a.px.len() / 1024,
                        a.frames.len() * (w * h * 4) as usize / 1024
                    );
                    assert_eq!(a.slot.len(), a.frames.len());
                    assert!(a.px.len() <= 3 << 20);
                    // Кадр, зібраний з атласу, точно збігається з намальованим наново.
                    for &f in &a.frames {
                        let mut c = Canvas::new(w as u32, h as u32, s).unwrap();
                        c.ts = tiny_skia::Transform::from_row(s, 0.0, 0.0, s, -a.rect.0 as f32, -a.rect.1 as f32);
                        draw_cat_into(&mut c, form, f);
                        let want = c.bgra_premul();
                        let mut got = vec![0u8; want.len()];
                        let clear = vec![0u8; want.len()];
                        a.blit(&mut got, w, (0, 0), &clear, a.entry(f), (0, 0, w, h));
                        assert!(got == want, "{form:?} {dpi} {mode:?} {f:?}");
                        assert!(want.iter().skip(3).step_by(4).any(|&al| al > 0), "{f:?}");
                    }
                    // Ділянка оновлення накриває всі пікселі, що змінилися.
                    for (i, &fa) in a.frames.iter().enumerate() {
                        for &fb in &a.frames[i + 1..] {
                            let (ea, eb) = (a.entry(fa), a.entry(fb));
                            let r = a.dirty(ea, eb);
                            for y in 0..h {
                                for x in 0..w {
                                    if a.px_at(ea, x, y) != a.px_at(eb, x, y) {
                                        assert!(x >= r.0 && x < r.0 + r.2 && y >= r.1 && y < r.1 + r.3, "{fa:?}→{fb:?}");
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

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
