//! Raw Input: лише лічильники.
//!
//! Миша: кліки, прокрутка (у «клацаннях» коліщатка), перетягування.
//! Клавіатура: з усієї структури читається тільки прапорець «клавішу відпущено».
//! Код клавіші (VKey, MakeCode) не читається і нікуди не потрапляє; рахуємо
//! відпускання, тож утримання клавіші з автоповтором дає одне натискання.

use chas_core::model::InputCounts;
use windows::Win32::Foundation::{HWND, LPARAM, POINT};
use windows::Win32::UI::Input::{
    GetRawInputData, RegisterRawInputDevices, HRAWINPUT, RAWINPUT, RAWINPUTDEVICE, RAWINPUTHEADER,
    RIDEV_INPUTSINK, RIDEV_REMOVE, RID_INPUT,
};
use windows::Win32::UI::WindowsAndMessaging::{GetCursorPos, GetSystemMetrics, SM_CXDRAG, SM_CYDRAG};

const RIM_TYPEMOUSE: u32 = 0;
const RIM_TYPEKEYBOARD: u32 = 1;
const RI_KEY_BREAK: u16 = 0x01;

const LEFT_DOWN: u16 = 0x0001;
const LEFT_UP: u16 = 0x0002;
const OTHER_DOWN: u16 = 0x0004 | 0x0010 | 0x0040 | 0x0100; // права, середня, X1, X2
const WHEEL: u16 = 0x0400;
const HWHEEL: u16 = 0x0800;

/// Результат розбору однієї події.
#[derive(Default)]
pub struct Raw {
    pub counts: Option<InputCounts>,
    /// Подія над нашим віджетом чи меню: не рахується й не виводить з неактивності.
    pub own: bool,
}

#[derive(Default)]
pub struct InputState {
    press_pos: Option<POINT>,
    movesize_during_press: bool,
    pub movesize_active: bool,
    scroll_accum: i32,
    registered: (bool, bool),
}

impl InputState {
    /// Підписатися на мишу й/або клавіатуру (або відписатися).
    pub fn register(&mut self, hwnd: HWND, mouse: bool, keys: bool) {
        let mut devices = Vec::new();
        for (usage, on, was) in [(0x02u16, mouse, self.registered.0), (0x06u16, keys, self.registered.1)] {
            if on {
                devices.push(RAWINPUTDEVICE { usUsagePage: 0x01, usUsage: usage, dwFlags: RIDEV_INPUTSINK, hwndTarget: hwnd });
            } else if was {
                devices.push(RAWINPUTDEVICE {
                    usUsagePage: 0x01,
                    usUsage: usage,
                    dwFlags: RIDEV_REMOVE,
                    hwndTarget: HWND::default(),
                });
            }
        }
        if devices.is_empty() {
            return;
        }
        unsafe {
            match RegisterRawInputDevices(&devices, std::mem::size_of::<RAWINPUTDEVICE>() as u32) {
                Ok(()) => self.registered = (mouse, keys),
                Err(e) => crate::logf!("RegisterRawInputDevices: {e}"),
            }
        }
    }

    pub fn on_movesize_start(&mut self) {
        self.movesize_active = true;
        self.movesize_during_press = true;
    }

    pub fn on_movesize_end(&mut self) -> InputCounts {
        let was = std::mem::replace(&mut self.movesize_active, false);
        InputCounts { moves: was as u32, ..Default::default() }
    }

    /// Розбір одного WM_INPUT. `is_own(keyboard)` каже, чи подія стосується наших вікон
    /// (віджет, меню): така не рахується. Для руху без кнопок вона питається лише з `check_moves`.
    pub fn handle(
        &mut self,
        lparam: LPARAM,
        count_mouse: bool,
        count_keys: bool,
        check_moves: bool,
        is_own: &dyn Fn(bool) -> bool,
    ) -> Raw {
        let mut raw = RAWINPUT::default();
        let mut size = std::mem::size_of::<RAWINPUT>() as u32;
        let got = unsafe {
            GetRawInputData(
                HRAWINPUT(lparam.0 as _),
                RID_INPUT,
                Some(&mut raw as *mut _ as *mut _),
                &mut size,
                std::mem::size_of::<RAWINPUTHEADER>() as u32,
            )
        };
        if got == u32::MAX || got == 0 {
            return Raw::default();
        }
        let mut c = InputCounts::default();
        match raw.header.dwType {
            RIM_TYPEMOUSE => {
                let flags = unsafe { raw.data.mouse.Anonymous.Anonymous.usButtonFlags };
                if flags == 0 {
                    // Просто рух.
                    return Raw { counts: None, own: check_moves && is_own(false) };
                }
                if is_own(false) {
                    if flags & LEFT_UP != 0 {
                        self.press_pos = None;
                    }
                    return Raw { counts: None, own: true };
                }
                if !count_mouse {
                    return Raw::default();
                }
                if flags & LEFT_DOWN != 0 {
                    self.press_pos = cursor();
                    self.movesize_during_press = self.movesize_active;
                }
                if flags & OTHER_DOWN != 0 {
                    c.clicks += (flags & OTHER_DOWN).count_ones();
                }
                if flags & LEFT_UP != 0 {
                    let moved = match (self.press_pos.take(), cursor()) {
                        (Some(a), Some(b)) => {
                            let (dx, dy) = unsafe { (GetSystemMetrics(SM_CXDRAG), GetSystemMetrics(SM_CYDRAG)) };
                            (a.x - b.x).abs() > dx.max(1) || (a.y - b.y).abs() > dy.max(1)
                        }
                        _ => false,
                    };
                    if self.movesize_during_press {
                        // Перетягували вікно: це рахується окремо як переміщення вікна.
                    } else if moved {
                        c.drags += 1;
                    } else {
                        c.clicks += 1;
                    }
                    self.movesize_during_press = false;
                }
                if flags & (WHEEL | HWHEEL) != 0 {
                    let delta = unsafe { raw.data.mouse.Anonymous.Anonymous.usButtonData } as i16 as i32;
                    self.scroll_accum += delta.abs();
                    c.scrolls += (self.scroll_accum / 120) as u32;
                    self.scroll_accum %= 120;
                }
            }
            RIM_TYPEKEYBOARD => {
                if is_own(true) {
                    return Raw { counts: None, own: true };
                }
                if !count_keys {
                    return Raw::default();
                }
                // Лише прапорець відпускання. VKey і MakeCode не читаємо.
                let flags = unsafe { raw.data.keyboard.Flags };
                if flags & RI_KEY_BREAK != 0 {
                    c.keys += 1;
                }
            }
            _ => return Raw::default(),
        }
        Raw { counts: (!c.is_zero()).then_some(c), own: false }
    }
}

fn cursor() -> Option<POINT> {
    let mut p = POINT::default();
    unsafe { GetCursorPos(&mut p).ok().map(|_| p) }
}
