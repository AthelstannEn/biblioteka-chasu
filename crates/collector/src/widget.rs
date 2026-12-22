//! Міні-віджет 240×120: шароване вікно (UpdateLayeredWindow), намальоване
//! Direct2D. Не забирає фокус (WS_EX_NOACTIVATE), тож не псує облік вікон.
//! Перетягується за будь-яке місце, крім кнопки.

use crate::gfx::{self, Canvas, Gfx};
use windows::core::{w, Result};
use windows::Win32::Foundation::{COLORREF, HWND, POINT, RECT, SIZE};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromPoint, MonitorFromRect, AC_SRC_ALPHA, AC_SRC_OVER, BLENDFUNCTION, MONITORINFO,
    MONITOR_DEFAULTTONULL, MONITOR_DEFAULTTOPRIMARY,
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
    pub fn render(&mut self, gfx: &Gfx, view: &View) -> Result<()> {
        let dpi = unsafe { GetDpiForWindow(self.hwnd) }.max(96);
        let key = (view.clone(), dpi, self.hover);
        if self.last.as_ref() == Some(&key) {
            return Ok(());
        }
        let (wpx, hpx) = self.size_px();
        let canvas = Canvas::new(gfx, wpx, hpx, dpi as f32)?;
        let rt = &canvas.rt;
        unsafe {
            rt.BeginDraw();
            rt.Clear(Some(&windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));
            rt.SetTransform(&gfx::matrix(1.0, 0.0, 0.0));
            gfx::fill_round(rt, gfx::rect(0.0, 0.0, W, H), 14.0, 0x14232B)?;

            // Кіт: полотно 76×64 у точці (12, 10).
            gfx::draw_cat(gfx, rt, gfx::matrix(1.0, 12.0, 10.0), view.awake)?;
            rt.SetTransform(&gfx::matrix(1.0, 0.0, 0.0));

            // Час і підпис.
            let big = gfx.text_format("Podkova", 700, 32.0)?;
            let small = gfx.text_format("Nunito", 700, 12.0)?;
            gfx::draw_text(rt, &big, &view.time, gfx::rect(96.0, 16.0, 182.0, 52.0), 0xF6EAD2)?;
            gfx::draw_text(rt, &small, "активно", gfx::rect(96.0, 50.0, 182.0, 66.0), 0xB9C6C2)?;

            // Кнопка паузи / продовження.
            let btn_color = if self.hover { 0xF5C566 } else { 0xF0B64A };
            gfx::fill_round(rt, gfx::rect(BTN.0, BTN.1, BTN.2, BTN.3), 12.0, btn_color)?;
            rt.SetTransform(&gfx::matrix(1.0, BTN.0 + 12.0, BTN.1 + 12.0));
            let sym = if view.paused { "M5 3l12 7-12 7z" } else { "M4 3h4v14H4zM12 3h4v14h-4z" };
            gfx::fill_svg(gfx, rt, sym, 0x241708)?;
            rt.SetTransform(&gfx::matrix(1.0, 0.0, 0.0));

            // Рядок стану.
            gfx::fill_round(rt, gfx::rect(12.0, 82.0, 228.0, 110.0), 8.0, 0x20363F)?;
            gfx::fill_round(rt, gfx::rect(20.0, 91.0, 30.0, 101.0), 3.0, view.dot)?;
            let line = gfx.text_format("Nunito", 800, 13.0)?;
            let trimmed = trim_to(&view.line, 26);
            gfx::draw_text(rt, &line, &trimmed, gfx::rect(38.0, 86.0, 222.0, 106.0), 0xF6EAD2)?;

            rt.EndDraw(None, None)?;

            let pos = self.position();
            let pt = POINT { x: pos.0, y: pos.1 };
            let size = SIZE { cx: wpx, cy: hpx };
            let src = POINT { x: 0, y: 0 };
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            UpdateLayeredWindow(
                self.hwnd,
                None,
                Some(&pt),
                Some(&size),
                canvas.dc,
                Some(&src),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            )?;
        }
        self.last = Some(key);
        Ok(())
    }
}

/// Обрізати довгий рядок до `max` символів з «…».
fn trim_to(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let mut t: String = s.chars().take(max - 1).collect();
        t.push('…');
        t
    }
}
