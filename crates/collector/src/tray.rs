//! Іконка в треї: 3 стани (запис, неактивність, пауза) × темна і світла панель
//! завдань — за макетом «Іконка в треї, 16–32». Меню — у menu.rs.

use crate::paint::{self, Canvas};
use tiny_skia::Transform;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::HiDpi::GetSystemMetricsForDpi;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const WM_TRAY: u32 = WM_APP + 1;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TrayState {
    Live,
    Idle,
    Paused,
}

impl TrayState {
    const ALL: [TrayState; 3] = [TrayState::Live, TrayState::Idle, TrayState::Paused];

    fn name(self) -> &'static str {
        match self {
            TrayState::Live => "live",
            TrayState::Idle => "idle",
            TrayState::Paused => "paused",
        }
    }
}

/// Порядок: стан × (темна, світла).
const ICONS: [&[u8]; 6] = [
    include_bytes!("../../../assets/icons/tray-live-dark.ico"),
    include_bytes!("../../../assets/icons/tray-live-light.ico"),
    include_bytes!("../../../assets/icons/tray-idle-dark.ico"),
    include_bytes!("../../../assets/icons/tray-idle-light.ico"),
    include_bytes!("../../../assets/icons/tray-paused-dark.ico"),
    include_bytes!("../../../assets/icons/tray-paused-light.ico"),
];

fn index(state: TrayState, light: bool) -> usize {
    state as usize * 2 + light as usize
}

pub struct Tray {
    hwnd: HWND,
    icons: [HICON; 6],
    light: bool,
    added: bool,
    last: Option<(TrayState, bool, String)>,
}

impl Tray {
    pub fn new(hwnd: HWND, light: bool) -> Tray {
        let dpi = unsafe { windows::Win32::UI::HiDpi::GetDpiForSystem() }.max(96);
        let size = unsafe { GetSystemMetricsForDpi(SM_CXSMICON, dpi) }.max(16);
        let icons = ICONS.map(|ico| load_ico(ico, size).unwrap_or_default());
        Tray { hwnd, icons, light, added: false, last: None }
    }

    /// Змінилася тема панелі завдань. true, якщо іконку треба перемалювати.
    pub fn set_light(&mut self, light: bool) -> bool {
        std::mem::replace(&mut self.light, light) != light
    }

    pub fn rect_id(&self) -> NOTIFYICONIDENTIFIER {
        NOTIFYICONIDENTIFIER {
            cbSize: std::mem::size_of::<NOTIFYICONIDENTIFIER>() as u32,
            hWnd: self.hwnd,
            uID: 1,
            ..Default::default()
        }
    }

    fn data(&self, state: TrayState, tip: &str) -> NOTIFYICONDATAW {
        let mut nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.hwnd,
            uID: 1,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            uCallbackMessage: WM_TRAY,
            hIcon: self.icons[index(state, self.light)],
            ..Default::default()
        };
        for (i, c) in tip.encode_utf16().take(nid.szTip.len() - 1).enumerate() {
            nid.szTip[i] = c;
        }
        nid
    }

    /// Додати або оновити іконку (лише якщо щось змінилося). Після перезапуску Провідника — з `force`.
    pub fn update(&mut self, state: TrayState, tip: &str, force: bool) {
        let key = (state, self.light, tip.to_string());
        if !force && self.added && self.last.as_ref() == Some(&key) {
            return;
        }
        let nid = self.data(state, tip);
        unsafe {
            if !self.added || force {
                self.added = Shell_NotifyIconW(NIM_ADD, &nid).as_bool() || self.added;
                if force {
                    let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
                }
            } else {
                let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
            }
        }
        self.last = Some(key);
    }

    pub fn remove(&mut self) {
        if self.added {
            let nid = self.data(TrayState::Live, "");
            unsafe {
                let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
            }
            self.added = false;
        }
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        self.remove();
        unsafe {
            for i in self.icons {
                let _ = DestroyIcon(i);
            }
        }
    }
}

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
    unsafe { CreateIconFromResourceEx(&ico[off..off + len], true, 0x0003_0000, size, size, LR_DEFAULTCOLOR).ok() }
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
        b.extend(std::iter::repeat_n(0u8, mask_row * s));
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

/// Гліф іконки трею з макета (сітка 24×24): голова кота; очі й риски вирізані до прозорості,
/// тож іконка однаково виглядає на будь-якому тлі панелі.
pub fn draw_glyph(c: &mut Canvas, size: f32, state: TrayState, light: bool) {
    // Макет: "M3 4l6 4h6l6-4v10a7 7 0 0 1-7 7h-4a7 7 0 0 1-7-7z". Дуги — чверті кола r=7,
    // тут записані кубічними кривими (svgpath дуг не розбирає).
    const HEAD: &str = "M3 4L9 8H15L21 4V14C21 17.866 17.866 21 14 21H10C6.134 21 3 17.866 3 14Z";
    let ts = c.ts.pre_concat(Transform::from_scale(size / 24.0, size / 24.0));
    match state {
        TrayState::Live => {
            c.fill(paint::svg(HEAD), if light { 0x8A3E22 } else { 0xF0B64A }, ts);
            c.erase(paint::ellipse(8.5, 13.5, 1.9, 1.9), None, ts);
            c.erase(paint::ellipse(15.5, 13.5, 1.9, 1.9), None, ts);
        }
        TrayState::Idle => {
            c.fill(paint::svg(HEAD), if light { 0x51605E } else { 0xB9C6C2 }, ts);
            c.erase(paint::svg("M6 13.5h5M13 13.5h5"), Some(2.2), ts);
        }
        TrayState::Paused => {
            let col = if light { 0x1F2F2E } else { 0xF6EAD2 };
            c.line(paint::svg(HEAD), col, 2.0, false, ts);
            c.line(paint::svg("M9.5 11v6M14.5 11v6"), col, 2.4, false, ts);
        }
    }
}

/// `collector.exe --export-icons <папка>`: намалювати іконки трею й програми.
/// Запускається під час розробки; результат лежить у assets/icons.
pub fn export_icons(dir: &std::path::Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    for state in TrayState::ALL {
        for (light, theme) in [(false, "dark"), (true, "light")] {
            let mut images = Vec::new();
            for size in ICON_SIZES {
                let mut c = Canvas::new(size as u32, size as u32, 1.0).ok_or(std::io::ErrorKind::Other)?;
                draw_glyph(&mut c, size as f32, state, light);
                images.push((size, c.bgra_straight()));
            }
            write_ico(&dir.join(format!("tray-{}-{theme}.ico", state.name())), &images)?;
        }
    }
    // Іконка програми (exe, ярлики, «Програми й компоненти») — чорно-білий кіт.
    let mut images = Vec::new();
    for size in [16, 20, 24, 32, 40, 48, 64, 128, 256] {
        let mut c = Canvas::new(size as u32, size as u32, 1.0).ok_or(std::io::ErrorKind::Other)?;
        let s = size as f32 / 68.0;
        paint::draw_cat(&mut c, -4.0 * s, (size as f32 - 64.0 * s) / 2.0 - 2.0 * s, s, true, paint::Theme::Evening);
        images.push((size, c.bgra_straight()));
    }
    write_ico(&dir.join("app.ico"), &images)?;
    Ok(())
}

/// Аркуш для перевірки: усі стани на темній і світлій панелі, 16/20/24/32 px.
pub fn preview_sheet(path: &std::path::Path) -> std::io::Result<()> {
    let sizes = [16, 20, 24, 32];
    let (cell, rows) = (44u32, 3u32);
    let w = cell * sizes.len() as u32 * 2;
    let mut c = Canvas::new(w, cell * rows, 1.0).ok_or(std::io::ErrorKind::Other)?;
    c.round_rect(0.0, 0.0, (w / 2) as f32, (cell * rows) as f32, 0.0, 0x1C2529);
    c.round_rect((w / 2) as f32, 0.0, w as f32, (cell * rows) as f32, 0.0, 0xFFFFFF);
    for (r, state) in TrayState::ALL.into_iter().enumerate() {
        for (half, light) in [(0u32, false), (1, true)] {
            for (k, size) in sizes.into_iter().enumerate() {
                let x = (half * cell * sizes.len() as u32 + k as u32 * cell) as f32 + (cell as f32 - size as f32) / 2.0;
                let y = (r as u32 * cell) as f32 + (cell as f32 - size as f32) / 2.0;
                let mut g = Canvas::new(size, size, 1.0).ok_or(std::io::ErrorKind::Other)?;
                draw_glyph(&mut g, size as f32, state, light);
                c.pm.draw_pixmap(
                    x as i32,
                    y as i32,
                    g.pm.as_ref(),
                    &tiny_skia::PixmapPaint::default(),
                    Transform::identity(),
                    None,
                );
            }
        }
    }
    paint::save_bmp(&c, path)
}
