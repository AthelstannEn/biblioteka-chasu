//! Іконка в треї й меню.

use crate::gfx::{self, Canvas, Gfx};
use windows::Win32::Foundation::{HWND, POINT};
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
    pub fn new(hwnd: HWND) -> Tray {
        let dpi = unsafe { windows::Win32::UI::HiDpi::GetDpiForSystem() }.max(96);
        let size = unsafe { GetSystemMetricsForDpi(SM_CXSMICON, dpi) }.max(16);
        Tray {
            hwnd,
            icon_awake: load_ico(ICON_AWAKE, size).unwrap_or_default(),
            icon_sleep: load_ico(ICON_SLEEP, size).unwrap_or_default(),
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
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
            item(cmd::SUMMARY, "Підсумок дня в консолі", false);
            item(cmd::FOLDER, "Відкрити папку даних", false);
            item(cmd::RELOAD, "Перечитати налаштування й правила", false);
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
            item(cmd::EXIT, "Вийти й зупинити запис", false);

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

const ICON_AWAKE: &[u8] = include_bytes!("../../../assets/icons/tray-awake.ico");
const ICON_SLEEP: &[u8] = include_bytes!("../../../assets/icons/tray-sleep.ico");
pub const ICON_SIZES: [i32; 6] = [16, 20, 24, 32, 40, 48];

/// Завантажити з .ico зображення потрібного розміру (або найближчого більшого).
/// Лише user32: Direct2D під час роботи для іконок не потрібен.
fn load_ico(ico: &[u8], size: i32) -> Option<HICON> {
    let rd16 = |o: usize| u16::from_le_bytes([ico[o], ico[o + 1]]) as usize;
    let rd32 = |o: usize| u32::from_le_bytes([ico[o], ico[o + 1], ico[o + 2], ico[o + 3]]) as usize;
    let count = rd16(4);
    let mut best: Option<(i32, usize, usize)> = None;
    for k in 0..count {
        let e = 6 + k * 16;
        let w = if ico[e] == 0 { 256 } else { ico[e] as i32 };
        let (len, off) = (rd32(e + 8), rd32(e + 12));
        let better = match best {
            None => true,
            Some((bw, _, _)) => (w >= size && (bw < size || w < bw)) || (bw < size && w > bw),
        };
        if better {
            best = Some((w, off, len));
        }
    }
    let (_, off, len) = best?;
    unsafe {
        CreateIconFromResourceEx(&ico[off..off + len], true, 0x0003_0000, size, size, LR_DEFAULTCOLOR).ok()
    }
}

/// Записати .ico з кількома розмірами: 32 bpp DIB з неперемноженою альфою.
fn write_ico(path: &std::path::Path, images: &[(i32, Vec<u8>)]) -> std::io::Result<()> {
    let mut out: Vec<u8> = Vec::new();
    out.extend_from_slice(&[0, 0, 1, 0]);
    out.extend_from_slice(&(images.len() as u16).to_le_bytes());
    let mut blobs = Vec::new();
    for (size, px) in images {
        let s = *size as usize;
        let mut b = Vec::new();
        let header: [u32; 10] = [40, s as u32, (2 * s) as u32, 1 | (32 << 16), 0, 0, 0, 0, 0, 0];
        for v in header {
            b.extend_from_slice(&v.to_le_bytes());
        }
        for row in (0..s).rev() {
            b.extend_from_slice(&px[row * s * 4..(row + 1) * s * 4]);
        }
        let mask_row = s.div_ceil(32) * 4;
        b.extend(std::iter::repeat(0u8).take(mask_row * s));
        blobs.push(b);
    }
    let mut offset = 6 + 16 * images.len();
    for ((size, _), b) in images.iter().zip(&blobs) {
        let w = if *size >= 256 { 0 } else { *size as u8 };
        out.extend_from_slice(&[w, w, 0, 0]);
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&32u16.to_le_bytes());
        out.extend_from_slice(&(b.len() as u32).to_le_bytes());
        out.extend_from_slice(&(offset as u32).to_le_bytes());
        offset += b.len();
    }
    for b in blobs {
        out.extend_from_slice(&b);
    }
    std::fs::write(path, out)
}

/// `collector.exe --export-icons <папка>`: намалювати іконки трею з кота з дизайну.
/// Запускається під час розробки; результат лежить у assets/icons.
pub fn export_icons(dir: &std::path::Path) -> windows::core::Result<()> {
    let gfx = Gfx::new()?;
    let _ = std::fs::create_dir_all(dir);
    for (name, awake) in [("tray-awake.ico", true), ("tray-sleep.ico", false)] {
        let mut images = Vec::new();
        for size in ICON_SIZES {
            let canvas = Canvas::new(&gfx, size, size, 96.0)?;
            unsafe {
                let rt = &canvas.rt;
                rt.BeginDraw();
                rt.Clear(Some(&windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F {
                    r: 0.0,
                    g: 0.0,
                    b: 0.0,
                    a: 0.0,
                }));
                // Полотно кота 76×64; беремо область 4..72 × 2..66.
                let s = size as f32 / 68.0;
                gfx::draw_cat(&gfx, rt, gfx::matrix(s, -4.0 * s, (size as f32 - 64.0 * s) / 2.0 - 2.0 * s), awake)?;
                rt.EndDraw(None, None)?;
            }
            images.push((size, canvas.straight_alpha_pixels()));
        }
        write_ico(&dir.join(name), &images).map_err(|_| windows::core::Error::from(windows::Win32::Foundation::E_FAIL))?;
    }
    Ok(())
}
