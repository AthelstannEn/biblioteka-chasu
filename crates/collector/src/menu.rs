//! Меню в треї за макетом DesktopTray: панель 324×374, шароване вікно
//! (tiny-skia + DirectWrite, як віджет).
//!
//! На відміну від віджета меню бере фокус: так воно закривається кліком поза
//! ним. Час у меню не записується: збирач пропускає власні вікна, а після
//! закриття повертає фокус вікну, з яким ви працювали.

use crate::paint::{self, Canvas, Fonts, TextStyle};
use windows::core::{w, Result, PCWSTR};
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromPoint, MonitorFromRect, HMONITOR, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Shell::{Shell_NotifyIconGetRect, NOTIFYICONIDENTIFIER};
use windows::Win32::UI::WindowsAndMessaging::*;

pub const CLASS: PCWSTR = w!("BibliotekaChasuMenu");

/// Панель у px дизайну.
pub const W: f32 = 324.0;
pub const H: f32 = 374.2;
/// Поля довкола панелі під тінь (тінь падає вниз).
const PAD_X: f32 = 28.0;
const PAD_T: f32 = 16.0;
const PAD_B: f32 = 44.0;

const BG: u32 = 0x14232B;
const PANEL: u32 = 0x20363F;
const TEXT: u32 = 0xF6EAD2;
const TEXT2: u32 = 0xB9C6C2;
const ACCENT: u32 = 0xF0B64A;
const ACCENT_HOVER: u32 = 0xF5C566;
const OUTLINE: u32 = 0x5D7378;
const HOVER_FILL: u32 = 0x1D333C;
const DIVIDER: u32 = 0x33505A;
const DANGER: u32 = 0xFFCDBC;
const DANGER_HOVER: u32 = 0xFFE4DA;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Act {
    OpenRoom,
    WidgetFull,
    WidgetPill,
    WidgetHide,
    Pause15,
    Pause60,
    PauseTomorrow,
    Resume,
    Settings,
    Exit,
}

/// Вигляд віджета, як його вибрано в меню (а не як він зараз на екрані: під повноекранною
/// програмою віджет ховається сам, але вибір лишається).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum WidgetChoice {
    Full,
    Pill,
    Hidden,
}

#[derive(Clone, PartialEq, Debug)]
pub struct MenuView {
    /// «Записую: Документи і ТЗ», «На паузі до 14:05, активно сьогодні»…
    pub status: String,
    /// «3 год 37 хв»
    pub total: String,
    pub paused: bool,
    pub widget: WidgetChoice,
}

type Box4 = (f32, f32, f32, f32);

/// Кнопки й посилання в координатах панелі (як у макеті).
fn items(paused: bool) -> Vec<(Act, Box4)> {
    let mut v = vec![
        (Act::OpenRoom, (18.0, 87.4, 306.0, 131.4)),
        (Act::WidgetFull, (21.0, 176.3, 113.0, 212.3)),
        (Act::WidgetPill, (116.0, 176.3, 208.0, 212.3)),
        (Act::WidgetHide, (211.0, 176.3, 303.0, 212.3)),
    ];
    if paused {
        v.push((Act::Resume, (18.0, 257.2, 306.0, 295.2)));
    } else {
        v.push((Act::Pause15, (18.0, 257.2, 108.7, 295.2)));
        v.push((Act::Pause60, (116.7, 257.2, 207.4, 295.2)));
        v.push((Act::PauseTomorrow, (215.3, 257.2, 306.0, 295.2)));
    }
    v.push((Act::Settings, (18.0, 324.2, 121.6, 356.2)));
    v.push((Act::Exit, (138.3, 324.2, 306.0, 356.2)));
    v
}

fn canvas_size(s: f32) -> (u32, u32) {
    (((W + 2.0 * PAD_X) * s).ceil() as u32, ((H + PAD_T + PAD_B) * s).ceil() as u32)
}

/// Намалювати меню з масштабом `s` (1.0 = 96 DPI).
pub fn draw(fonts: &mut Fonts, v: &MenuView, hover: Option<Act>, s: f32) -> Result<Option<Canvas>> {
    let (cw, ch) = canvas_size(s);
    let Some(mut c) = Canvas::new(cw, ch, s) else { return Ok(None) };
    c.ts = c.ts.pre_translate(PAD_X, PAD_T);

    // Тінь «0 14px 40px rgba(0,0,0,.45)»: кілька прозорих шарів, що розширюються.
    // Шари по 1,5 px, щоб на світлому тлі не було видно сходинок.
    for i in 0..22 {
        let d = -8.0 + i as f32 * 1.5;
        c.round_rect_alpha(-d, 10.0 - d, W + d, H + 10.0 + d, 14.0 + d.max(0.0), 0x000000, 7);
    }
    c.round_rect(0.0, 0.0, W, H, 14.0, BG);

    let status = TextStyle { family: "Nunito", weight: 700, size: 14.0, line_height: 18.9, color: TEXT2 };
    let big = TextStyle { family: "Podkova", weight: 700, size: 30.0, line_height: 34.5, color: TEXT };
    let label = TextStyle { family: "Nunito", weight: 800, size: 14.0, line_height: 18.9, color: TEXT };
    let cta = TextStyle { family: "Nunito", weight: 800, size: 15.0, line_height: 20.25, color: 0x241708 };

    let line = fonts.ellipsize(&status, &v.status, 288.0);
    fonts.draw(&mut c, &status, &line, 18.0, 18.0, 306.0)?;
    fonts.draw(&mut c, &big, &v.total, 18.0, 36.9, 306.0)?;

    fn centered(c: &mut Canvas, fonts: &mut Fonts, st: &TextStyle, text: &str, b: Box4) -> Result<()> {
        let w = fonts.measure(st, text);
        let x = (b.0 + b.2) / 2.0 - w / 2.0;
        fonts.draw(c, st, text, x, (b.1 + b.3) / 2.0 - st.line_height / 2.0, b.2)
    }

    for (act, b) in items(v.paused) {
        let hot = hover == Some(act);
        match act {
            Act::OpenRoom => {
                c.round_rect(b.0, b.1, b.2, b.3, 10.0, if hot { ACCENT_HOVER } else { ACCENT });
                centered(&mut c, fonts, &cta, "Відкрити кімнату", b)?;
            }
            Act::WidgetFull | Act::WidgetPill | Act::WidgetHide => {
                if act == Act::WidgetFull {
                    fonts.draw(&mut c, &label, "Віджет на столі", 18.0, 147.4, 306.0)?;
                    c.round_rect(18.0, 173.3, 306.0, 215.3, 10.0, PANEL);
                }
                let on = match act {
                    Act::WidgetFull => v.widget == WidgetChoice::Full,
                    Act::WidgetPill => v.widget == WidgetChoice::Pill,
                    Act::WidgetHide => v.widget == WidgetChoice::Hidden,
                    _ => false,
                };
                let (fill, fg) = if on {
                    (Some(TEXT), 0x1F2F2E)
                } else if hot {
                    (Some(0x2B4852), TEXT)
                } else {
                    (None, TEXT)
                };
                if let Some(f) = fill {
                    c.round_rect(b.0, b.1, b.2, b.3, 7.0, f);
                }
                let text = match act {
                    Act::WidgetFull => "Повний",
                    Act::WidgetPill => "Згорнутий",
                    _ => "Сховати",
                };
                centered(&mut c, fonts, &TextStyle { color: fg, ..label }, text, b)?;
            }
            Act::Pause15 | Act::Pause60 | Act::PauseTomorrow | Act::Resume => {
                if matches!(act, Act::Pause15 | Act::Resume) {
                    fonts.draw(&mut c, &label, "Пауза запису", 18.0, 231.3, 306.0)?;
                }
                let border = if act == Act::Resume || hot { ACCENT } else { OUTLINE };
                c.round_rect_bordered(b.0, b.1, b.2, b.3, 9.0, 2.0, border, if hot { HOVER_FILL } else { BG });
                let text = match act {
                    Act::Pause15 => "15 хв",
                    Act::Pause60 => "1 година",
                    Act::PauseTomorrow => "До завтра",
                    _ => "Продовжити запис",
                };
                centered(&mut c, fonts, &label, text, b)?;
            }
            Act::Settings => {
                c.round_rect(18.0, 311.2, 306.0, 312.2, 0.0, DIVIDER);
                let st = TextStyle { color: if hot { ACCENT } else { TEXT }, ..label };
                let top = (b.1 + b.3) / 2.0 - st.line_height / 2.0;
                fonts.draw(&mut c, &st, "Налаштування", b.0, top, 306.0)?;
                let w = fonts.measure(&st, "Налаштування");
                c.round_rect(b.0, top + 15.6, b.0 + w, top + 16.6, 0.0, st.color);
            }
            Act::Exit => {
                let st = TextStyle { color: if hot { DANGER_HOVER } else { DANGER }, ..label };
                let text = "Вийти й зупинити запис";
                let w = fonts.measure(&st, text);
                let top = (b.1 + b.3) / 2.0 - st.line_height / 2.0;
                fonts.draw(&mut c, &st, text, b.2 - w, top, b.2 + 1.0)?;
                if hot {
                    c.round_rect(b.2 - w, top + 15.6, b.2, top + 16.6, 0.0, st.color);
                }
            }
        }
    }
    Ok(Some(c))
}

pub enum Anchor {
    /// Біля іконки в треї: кут робочої області з боку панелі завдань.
    Tray(NOTIFYICONIDENTIFIER),
    /// Біля віджета (меню з правого кліку по ньому).
    Rect(RECT),
}

pub struct Menu {
    pub hwnd: HWND,
    pub hover: Option<Act>,
    scale: f32,
    origin: (i32, i32),
    shown: bool,
    last: Option<(MenuView, Option<Act>)>,
}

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

fn monitor_info(mon: HMONITOR) -> (RECT, RECT, f32) {
    let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    let (mut dx, mut dy) = (96u32, 96u32);
    unsafe {
        let _ = GetMonitorInfoW(mon, &mut mi);
        if GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy).is_err() {
            dx = 96;
        }
    }
    (mi.rcMonitor, mi.rcWork, dx.max(96) as f32 / 96.0)
}

/// Лівий верхній кут панелі (у фізичних px) і масштаб.
fn place(anchor: &Anchor) -> ((i32, i32), f32) {
    let px = |v: f32, s: f32| (v * s).round() as i32;
    match anchor {
        Anchor::Tray(id) => {
            let pt = unsafe { Shell_NotifyIconGetRect(id) }
                .map(|r| POINT { x: (r.left + r.right) / 2, y: (r.top + r.bottom) / 2 })
                .unwrap_or_else(|_| {
                    let mut p = POINT::default();
                    unsafe {
                        let _ = GetCursorPos(&mut p);
                    }
                    p
                });
            let (m, wa, s) = monitor_info(unsafe { MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST) });
            let (pw, ph) = (px(W, s), px(H, s));
            let (g12, g16) = (px(12.0, s), px(16.0, s));
            let pos = if wa.bottom < m.bottom {
                (wa.right - g16 - pw, wa.bottom - g12 - ph)
            } else if wa.top > m.top {
                (wa.right - g16 - pw, wa.top + g12)
            } else if wa.left > m.left {
                (wa.left + g12, wa.bottom - g16 - ph)
            } else if wa.right < m.right {
                (wa.right - g12 - pw, wa.bottom - g16 - ph)
            } else {
                // Панель завдань ховається автоматично: як у макеті, 60 px від низу.
                (wa.right - g16 - pw, wa.bottom - px(60.0, s) - ph)
            };
            (pos, s)
        }
        Anchor::Rect(r) => {
            let (_, wa, s) = monitor_info(unsafe { MonitorFromRect(r, MONITOR_DEFAULTTONEAREST) });
            let (pw, ph) = (px(W, s), px(H, s));
            let g = px(12.0, s);
            let x = (r.right - pw).clamp(wa.left + g, (wa.right - g - pw).max(wa.left + g));
            let y = if r.top - g - ph >= wa.top { r.top - g - ph } else { (r.bottom + g).min(wa.bottom - ph) };
            ((x, y), s)
        }
    }
}

impl Menu {
    pub fn create(anchor: &Anchor) -> Result<Menu> {
        let ((x, y), s) = place(anchor);
        let origin = (x - (PAD_X * s).round() as i32, y - (PAD_T * s).round() as i32);
        let (cw, ch) = canvas_size(s);
        unsafe {
            let hinst = GetModuleHandleW(None)?;
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
                CLASS,
                w!("Бібліотека часу: меню"),
                WS_POPUP,
                origin.0,
                origin.1,
                cw as i32,
                ch as i32,
                None,
                None,
                hinst,
                None,
            )?;
            Ok(Menu { hwnd, hover: None, scale: s, origin, shown: false, last: None })
        }
    }

    /// Дія під курсором (координати клієнта в px).
    pub fn hit(&self, x: i32, y: i32, paused: bool) -> Option<Act> {
        let (x, y) = (x as f32 / self.scale - PAD_X, y as f32 / self.scale - PAD_T);
        items(paused)
            .into_iter()
            .find(|(_, b)| x >= b.0 && x <= b.2 && y >= b.1 && y <= b.3)
            .map(|(a, _)| a)
    }

    /// Точка (px клієнта) на самій панелі, а не на тіні довкола.
    pub fn in_panel(&self, x: i32, y: i32) -> bool {
        let (x, y) = (x as f32 / self.scale - PAD_X, y as f32 / self.scale - PAD_T);
        (0.0..=W).contains(&x) && (0.0..=H).contains(&y)
    }

    /// Перемалювати (лише якщо щось змінилося); перший раз — показати й забрати фокус.
    pub fn render(&mut self, fonts: &mut Fonts, view: &MenuView) -> Result<()> {
        let key = (view.clone(), self.hover);
        if self.last.as_ref() == Some(&key) {
            return Ok(());
        }
        let Some(c) = draw(fonts, view, self.hover, self.scale)? else { return Ok(()) };
        paint::present_layered(self.hwnd, &c, self.origin.0, self.origin.1)?;
        self.last = Some(key);
        if !self.shown {
            self.shown = true;
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_SHOW);
                let _ = SetForegroundWindow(self.hwnd);
            }
        }
        Ok(())
    }
}

/// `--preview`: меню в стані запису й паузи на 100 % і 150 %.
pub fn preview(fonts: &mut Fonts, dir: &std::path::Path) -> Result<()> {
    let live = MenuView {
        status: "Записую: Документи і ТЗ".into(),
        total: "3 год 37 хв".into(),
        paused: false,
        widget: WidgetChoice::Full,
    };
    let paused = MenuView {
        status: "На паузі до 14:05, активно сьогодні".into(),
        paused: true,
        widget: WidgetChoice::Pill,
        ..live.clone()
    };
    for s in [1.0f32, 1.5] {
        for (name, v, hover) in [("live", &live, None), ("paused", &paused, Some(Act::Resume)), ("hover", &live, Some(Act::Pause60))] {
            if let Some(c) = draw(fonts, v, hover, s)? {
                let _ = paint::save_bmp(&c, &dir.join(format!("menu-{name}-{}.bmp", (s * 100.0) as i32)));
            }
        }
    }
    Ok(())
}
