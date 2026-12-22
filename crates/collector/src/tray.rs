//! Іконка в треї й меню.

use crate::gfx::{self, Canvas, Gfx};
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::Graphics::Gdi::{CreateBitmap, DeleteObject, HBITMAP};
use windows::Win32::UI::HiDpi::GetSystemMetricsForDpi;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const WM_TRAY: u32 = WM_APP + 1;

pub mod cmd {
    pub const PAUSE: usize = 101;
    pub const WIDGET: usize = 102;
    pub const SUMMARY: usize = 103;
    pub const FOLDER: usize = 104;
    pub const RELOAD: usize = 105;
    pub const AUTOSTART: usize = 106;
    pub const EXIT: usize = 199;
}

pub struct Tray {
    hwnd: HWND,
    icon_awake: HICON,
    icon_sleep: HICON,
    added: bool,
    showing_awake: Option<bool>,
}

pub struct MenuState {
    pub paused: bool,
    pub widget_visible: bool,
    pub autostart: bool,
}

impl Tray {
    pub fn new(hwnd: HWND, gfx: &Gfx) -> Tray {
        let dpi = unsafe { windows::Win32::UI::HiDpi::GetDpiForSystem() }.max(96);
        let size = unsafe { GetSystemMetricsForDpi(SM_CXSMICON, dpi) }.max(16);
        Tray {
            hwnd,
            icon_awake: make_icon(gfx, size, true).unwrap_or_default(),
            icon_sleep: make_icon(gfx, size, false).unwrap_or_default(),
            added: false,
            showing_awake: None,
        }
    }

    fn data(&self, awake: bool, tip: &str) -> NOTIFYICONDATAW {
        let mut nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.hwnd,
            uID: 1,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            uCallbackMessage: WM_TRAY,
            hIcon: if awake { self.icon_awake } else { self.icon_sleep },
            ..Default::default()
        };
        for (i, c) in tip.encode_utf16().take(nid.szTip.len() - 1).enumerate() {
            nid.szTip[i] = c;
        }
        nid
    }

    /// Додати або оновити іконку. Після перезапуску Провідника викликати з `force`.
    pub fn update(&mut self, awake: bool, tip: &str, force: bool) {
        let nid = self.data(awake, tip);
        unsafe {
            if !self.added || force {
                self.added = Shell_NotifyIconW(NIM_ADD, &nid).as_bool() || self.added;
            } else {
                let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
            }
        }
        self.showing_awake = Some(awake);
    }

    pub fn remove(&mut self) {
        if self.added {
            let nid = self.data(true, "");
            unsafe {
                let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
            }
            self.added = false;
        }
    }

    /// Показати меню і повернути вибрану команду. Викликати поза позиченням App.
    pub fn show_menu(hwnd: HWND, st: &MenuState) -> usize {
        unsafe {
            let Ok(menu) = CreatePopupMenu() else { return 0 };
            let item = |id: usize, text: &str, checked: bool| {
                let wtext = crate::win::wide(text);
                let flags = if checked { MF_STRING | MF_CHECKED } else { MF_STRING };
                let _ = AppendMenuW(menu, flags, id, windows::core::PCWSTR(wtext.as_ptr()));
            };
            item(cmd::PAUSE, if st.paused { "Продовжити запис" } else { "Поставити запис на паузу" }, false);
            item(cmd::WIDGET, if st.widget_visible { "Сховати віджет" } else { "Показати віджет" }, false);
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
            item(cmd::SUMMARY, "Підсумок дня в консолі", false);
            item(cmd::FOLDER, "Відкрити папку даних", false);
            item(cmd::RELOAD, "Перечитати налаштування й правила", false);
            item(cmd::AUTOSTART, "Запускати разом з Windows", st.autostart);
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
            item(cmd::EXIT, "Вийти", false);

            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let _ = SetForegroundWindow(hwnd);
            let id = TrackPopupMenu(
                menu,
                TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY | TPM_BOTTOMALIGN,
                pt.x,
                pt.y,
                0,
                hwnd,
                None,
            );
            let _ = PostMessageW(hwnd, WM_NULL, None, None);
            let _ = DestroyMenu(menu);
            id.0 as usize
        }
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        self.remove();
        unsafe {
            let _ = DestroyIcon(self.icon_awake);
            let _ = DestroyIcon(self.icon_sleep);
        }
    }
}

/// Іконка з кота з дизайну.
fn make_icon(gfx: &Gfx, size: i32, awake: bool) -> windows::core::Result<HICON> {
    let canvas = Canvas::new(gfx, size, size, 96.0)?;
    unsafe {
        let rt = &canvas.rt;
        rt.BeginDraw();
        rt.Clear(Some(&windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));
        // Полотно кота 76×64; беремо область 4..72 × 2..66 (квадрат 68×64).
        let s = size as f32 / 68.0;
        gfx::draw_cat(gfx, rt, gfx::matrix(s, -4.0 * s, (size as f32 - 64.0 * s) / 2.0 - 2.0 * s), awake)?;
        rt.EndDraw(None, None)?;

        let pixels = canvas.straight_alpha_pixels();
        let color: HBITMAP = CreateBitmap(size, size, 1, 32, Some(pixels.as_ptr() as *const _));
        let mask_bytes = vec![0u8; (((size + 15) / 16) * 2 * size) as usize];
        let mask: HBITMAP = CreateBitmap(size, size, 1, 1, Some(mask_bytes.as_ptr() as *const _));
        let info = ICONINFO { fIcon: true.into(), xHotspot: 0, yHotspot: 0, hbmMask: mask, hbmColor: color };
        let icon = CreateIconIndirect(&info);
        let _ = DeleteObject(color);
        let _ = DeleteObject(mask);
        icon
    }
}
