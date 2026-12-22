//! Міні-віджет 240×120: шароване вікно (UpdateLayeredWindow), намальоване
//! tiny-skia + DirectWrite (див. paint.rs). Не забирає фокус (WS_EX_NOACTIVATE), тож не псує облік вікон.
//! Перетягується за будь-яке місце, крім кнопки.

use crate::paint::{self, Canvas, Fonts, TextStyle, Theme};
use windows::core::{w, Result};
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromPoint, MonitorFromRect, MONITORINFO, MONITOR_DEFAULTTONULL, MONITOR_DEFAULTTOPRIMARY,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const W: f32 = 240.0;
pub const H: f32 = 120.0;
const MARGIN: i32 = 16;

// Кнопка в координатах дизайну.
const BTN: (f32, f32, f32, f32) = (184.0, 20.0, 228.0, 64.0);

#[derive(Clone, Debug, PartialEq)]
pub struct View {
    pub time: String,
    pub awake: bool,
    pub paused: bool,
    pub line: String,
    pub dot: u32,
}

pub struct Widget {
    pub hwnd: HWND,
    pub hover: bool,
    last: Option<(View, u32, bool)>,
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

impl Widget {
    pub fn create(pos: Option<(i32, i32)>) -> Result<Widget> {
        unsafe {
            let hinst = GetModuleHandleW(None)?;
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
                CLASS,
                w!("Бібліотека часу"),
                WS_POPUP,
                0,
                0,
                W as i32,
                H as i32,
                None,
                None,
                hinst,
                None,
            )?;
            let wdg = Widget { hwnd, hover: false, last: None };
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
        ((W * s).round() as i32, (H * s).round() as i32)
    }

    /// Збережена позиція, якщо вона на наявному моніторі; інакше правий нижній кут основного.
    pub fn valid_position(&self, pos: Option<(i32, i32)>) -> (i32, i32) {
        let (w, h) = self.size_px();
        if let Some((x, y)) = pos {
            let r = RECT { left: x, top: y, right: x + w, bottom: y + h };
            let mon = unsafe { MonitorFromRect(&r, MONITOR_DEFAULTTONULL) };
            if !mon.is_invalid() {
                let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
                if unsafe { GetMonitorInfoW(mon, &mut mi) }.as_bool() {
                    let wa = mi.rcWork;
                    // Щонайменше половина віджета має бути видима.
                    let vis_w = (r.right.min(wa.right) - r.left.max(wa.left)).max(0);
                    let vis_h = (r.bottom.min(wa.bottom) - r.top.max(wa.top)).max(0);
                    if vis_w * 2 >= w && vis_h * 2 >= h {
                        return (x, y);
                    }
                }
            }
        }
        unsafe {
            let mon = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
            let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
            let _ = GetMonitorInfoW(mon, &mut mi);
            let wa = mi.rcWork;
            (wa.right - w - MARGIN, wa.bottom - h - MARGIN)
        }
    }

    pub fn position(&self) -> (i32, i32) {
        let mut r = RECT::default();
        unsafe {
            let _ = GetWindowRect(self.hwnd, &mut r);
        }
        (r.left, r.top)
    }

    /// Після зміни моніторів повернути віджет на видимий екран.
    pub fn ensure_visible(&mut self) {
        let cur = self.position();
        let (x, y) = self.valid_position(Some(cur));
        if (x, y) != cur {
            unsafe {
                let _ = SetWindowPos(self.hwnd, HWND_TOPMOST, x, y, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE);
            }
        }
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

    pub fn in_button(&self, client_x: i32, client_y: i32) -> bool {
        let s = self.scale();
        let (x, y) = (client_x as f32 / s, client_y as f32 / s);
        x >= BTN.0 && x <= BTN.2 && y >= BTN.1 && y <= BTN.3
    }

    pub fn invalidate(&mut self) {
        self.last = None;
    }

    /// Перемалювати, лише якщо щось змінилося.
    pub fn render(&mut self, fonts: &mut Fonts, view: &View) -> Result<()> {
        let dpi = unsafe { GetDpiForWindow(self.hwnd) }.max(96);
        let key = (view.clone(), dpi, self.hover);
        if self.last.as_ref() == Some(&key) {
            return Ok(());
        }
        let Some(c) = draw(fonts, view, self.hover, dpi as f32 / 96.0)? else { return Ok(()) };
        let (x, y) = self.position();
        paint::present_layered(self.hwnd, &c, x, y)?;
        self.last = Some(key);
        Ok(())
    }
}

/// Намалювати віджет у полотно з масштабом `s` (1.0 = 96 DPI).
pub fn draw(fonts: &mut Fonts, view: &View, hover: bool, s: f32) -> Result<Option<Canvas>> {
        let Some(mut c) = Canvas::new((W * s).round() as u32, (H * s).round() as u32, s) else { return Ok(None) };

        // Розміщення — як у макеті «Міні-віджет» (flex, padding 10/12, gap 8).
        c.round_rect(0.0, 0.0, W, H, 14.0, 0x14232B);
        paint::draw_cat(&mut c, 12.0, 10.0, 1.0, view.awake, Theme::Evening);

        let time = TextStyle { family: "Podkova", weight: 700, size: 32.0, line_height: 32.0, color: 0xF6EAD2 };
        let small = TextStyle { family: "Nunito", weight: 700, size: 12.0, line_height: 16.2, color: 0xB9C6C2 };
        // Блок «час + підпис» (32 + 16,2) по центру рядка висотою 64.
        let top = 10.0 + (64.0 - 48.2) / 2.0;
        fonts.draw(&mut c, &time, &view.time, 96.0, top, 182.0)?;
        fonts.draw(&mut c, &small, "активно", 96.0, top + 32.0, 182.0)?;

        let btn_color = if hover { 0xF5C566 } else { 0xF0B64A };
        c.round_rect(BTN.0, BTN.1, BTN.2, BTN.3, 12.0, btn_color);
        let sym = if view.paused { "M5 3l12 7-12 7z" } else { "M4 3h4v14H4zM12 3h4v14h-4z" };
        c.svg_fill(sym, 0x241708, BTN.0 + 12.0, BTN.1 + 12.0);

        // Рядок стану: 82..110, крапка, текст з «…», стрілка згортання (30×28 праворуч).
        c.round_rect(12.0, 82.0, 228.0, 110.0, 8.0, 0x20363F);
        c.round_rect(20.0, 91.0, 30.0, 101.0, 3.0, view.dot);
        let line = TextStyle { family: "Nunito", weight: 800, size: 13.0, line_height: 17.55, color: 0xF6EAD2 };
        let text = fonts.ellipsize(&line, &view.line, 190.0 - 38.0);
        fonts.draw(&mut c, &line, &text, 38.0, 82.0 + (28.0 - 17.55) / 2.0, 190.0)?;
        c.svg_line("M3 5l4 4 4-4", 0xF6EAD2, 2.0, 206.0, 89.0);
        Ok(Some(c))
}

/// `collector.exe --preview <папка>`: віджет у трьох станах на 100% і 150%,
/// меню трею, аркуш іконок трею та кіт у трьох темах — у BMP, для перевірки без запуску збирача.
pub fn preview(dir: &std::path::Path) -> Result<()> {
    let _ = std::fs::create_dir_all(dir);
    let mut fonts = Fonts::new()?;
    let states = [
        ("live", View { time: "3:37".into(), awake: true, paused: false, line: "Документи і ТЗ".into(), dot: 0xE8AE35 }),
        ("idle", View { time: "3:37".into(), awake: false, paused: false, line: "Неактивно 12 хв".into(), dot: 0xA3AFBA }),
        ("paused", View { time: "3:37".into(), awake: false, paused: true, line: "Запис на паузі з 13:15".into(), dot: 0xF6EAD2 }),
        ("long", View { time: "10:05".into(), awake: true, paused: false, line: "Дуже довга назва вікна, що не влазить у рядок".into(), dot: 0x4C98C4 }),
    ];
    for scale in [1.0f32, 1.5] {
        for (name, v) in &states {
            if let Some(c) = draw(&mut fonts, v, false, scale)? {
                let _ = paint::save_bmp(&c, &dir.join(format!("widget-{name}-{}.bmp", (scale * 100.0) as i32)));
            }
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
