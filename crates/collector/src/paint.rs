//! Малювання без Direct2D: фігури й кіт растеризуються tiny-skia (чистий Rust),
//! текст — покриття гліфів від DirectWrite (IDWriteGlyphRunAnalysis).
//!
//! Чому не Direct2D: його програмний режим тягне d3d11, dxgi і WARP, а це
//! ~10 МБ робочого набору лише щоб раз на хвилину оновити картинку 240×120.

use crate::catmotion::{Frame, TAIL_DEG};
use crate::svgpath::{self, Cmd};
use std::mem::ManuallyDrop;
use tiny_skia::{BlendMode, FillRule, LineCap, LineJoin, Paint, Path, PathBuilder, Pixmap, Rect, Stroke, Transform};
use windows::core::{Interface, Result, PCWSTR};
use windows::Win32::Foundation::{BOOL, E_FAIL, RECT};
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Gdi::*;

/// Файли шрифтів з дизайну (Google Fonts ділить їх за письмами). Порядок у
/// списку — порядок пошуку гліфа: спершу основна латинка, далі кирилиця, далі розширення.
const FONT_FILES: &[(&str, &[u8])] = &[
    ("Nunito", include_bytes!("../../../assets/fonts/nunito-latin.woff2")),
    ("Nunito", include_bytes!("../../../assets/fonts/nunito-cyrillic.woff2")),
    ("Nunito", include_bytes!("../../../assets/fonts/nunito-latin-ext.woff2")),
    ("Nunito", include_bytes!("../../../assets/fonts/nunito-cyrillic-ext.woff2")),
    ("Podkova", include_bytes!("../../../assets/fonts/podkova-latin.woff2")),
    ("Podkova", include_bytes!("../../../assets/fonts/podkova-cyrillic.woff2")),
    ("Podkova", include_bytes!("../../../assets/fonts/podkova-latin-ext.woff2")),
    ("Podkova", include_bytes!("../../../assets/fonts/podkova-cyrillic-ext.woff2")),
];

pub fn parse_hex(s: &str) -> u32 {
    u32::from_str_radix(s.trim_start_matches('#'), 16).unwrap_or(0xA3AFBA)
}

fn paint(hex: u32) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color_rgba8((hex >> 16) as u8, (hex >> 8) as u8, hex as u8, 255);
    p.anti_alias = true;
    p
}

fn stroke(width: f32, round_cap: bool) -> Stroke {
    Stroke {
        width,
        line_cap: if round_cap { LineCap::Round } else { LineCap::Butt },
        line_join: LineJoin::Round,
        ..Default::default()
    }
}

/// SVG-контур із дизайну → контур tiny-skia.
pub fn svg(d: &str) -> Option<Path> {
    let mut pb = PathBuilder::new();
    for c in svgpath::parse(d) {
        match c {
            Cmd::Move(x, y) => pb.move_to(x, y),
            Cmd::Line(x, y) => pb.line_to(x, y),
            Cmd::Quad(x1, y1, x, y) => pb.quad_to(x1, y1, x, y),
            Cmd::Cubic(x1, y1, x2, y2, x, y) => pb.cubic_to(x1, y1, x2, y2, x, y),
            Cmd::Close => pb.close(),
        }
    }
    pb.finish()
}

pub fn ellipse(cx: f32, cy: f32, rx: f32, ry: f32) -> Option<Path> {
    PathBuilder::from_oval(Rect::from_xywh(cx - rx, cy - ry, 2.0 * rx, 2.0 * ry)?)
}

fn round_rect(l: f32, t: f32, r: f32, b: f32, rad: f32) -> Option<Path> {
    let rad = rad.min((r - l) / 2.0).min((b - t) / 2.0);
    let k = rad * (1.0 - 0.552_284_8);
    let mut pb = PathBuilder::new();
    pb.move_to(l + rad, t);
    pb.line_to(r - rad, t);
    pb.cubic_to(r - k, t, r, t + k, r, t + rad);
    pb.line_to(r, b - rad);
    pb.cubic_to(r, b - k, r - k, b, r - rad, b);
    pb.line_to(l + rad, b);
    pb.cubic_to(l + k, b, l, b - k, l, b - rad);
    pb.line_to(l, t + rad);
    pb.cubic_to(l, t + k, l + k, t, l + rad, t);
    pb.close();
    pb.finish()
}

/// Полотно з перетворенням «координати дизайну → пікселі».
pub struct Canvas {
    pub pm: Pixmap,
    pub ts: Transform,
}

impl Canvas {
    pub fn new(w: u32, h: u32, scale: f32) -> Option<Canvas> {
        Some(Canvas { pm: Pixmap::new(w.max(1), h.max(1))?, ts: Transform::from_scale(scale, scale) })
    }

    fn at(&self, dx: f32, dy: f32, s: f32) -> Transform {
        self.ts.pre_concat(Transform::from_row(s, 0.0, 0.0, s, dx, dy))
    }

    pub fn fill(&mut self, p: Option<Path>, hex: u32, ts: Transform) {
        if let Some(p) = p {
            self.pm.fill_path(&p, &paint(hex), FillRule::Winding, ts, None);
        }
    }

    pub fn line(&mut self, p: Option<Path>, hex: u32, width: f32, round_cap: bool, ts: Transform) {
        if let Some(p) = p {
            self.pm.stroke_path(&p, &paint(hex), &stroke(width, round_cap), ts, None);
        }
    }

    /// Заливка й обведення однією фігурою (обведення поверх, по центру лінії, як у SVG).
    fn fill_outlined(&mut self, d: &str, fill: u32, outline: u32, width: f32, ts: Transform) {
        if let Some(p) = svg(d) {
            self.pm.fill_path(&p, &paint(fill), FillRule::Winding, ts, None);
            self.pm.stroke_path(&p, &paint(outline), &stroke(width, true), ts, None);
        }
    }

    pub fn round_rect(&mut self, l: f32, t: f32, r: f32, b: f32, rad: f32, hex: u32) {
        let ts = self.ts;
        self.fill(round_rect(l, t, r, b, rad), hex, ts);
    }

    /// Заокруглений прямокутник з прозорістю (для тіні).
    #[allow(clippy::too_many_arguments)] // координати як у CSS: l, t, r, b
    pub fn round_rect_alpha(&mut self, l: f32, t: f32, r: f32, b: f32, rad: f32, hex: u32, alpha: u8) {
        if let Some(p) = round_rect(l, t, r, b, rad) {
            let mut pt = paint(hex);
            pt.set_color_rgba8((hex >> 16) as u8, (hex >> 8) as u8, hex as u8, alpha);
            self.pm.fill_path(&p, &pt, FillRule::Winding, self.ts, None);
        }
    }

    /// Обведений заокруглений прямокутник: рамка `border` товщиною `bw` усередину, тло `fill`.
    #[allow(clippy::too_many_arguments)]
    pub fn round_rect_bordered(&mut self, l: f32, t: f32, r: f32, b: f32, rad: f32, bw: f32, border: u32, fill: u32) {
        self.round_rect(l, t, r, b, rad, border);
        self.round_rect(l + bw, t + bw, r - bw, b - bw, (rad - bw).max(0.0), fill);
    }

    /// Вирізати форму до прозорості (очі й риски іконки трею).
    pub fn erase(&mut self, p: Option<Path>, stroke_width: Option<f32>, ts: Transform) {
        let Some(p) = p else { return };
        let mut pt = paint(0);
        pt.blend_mode = BlendMode::Clear;
        match stroke_width {
            Some(w) => self.pm.stroke_path(&p, &pt, &stroke(w, false), ts, None),
            None => self.pm.fill_path(&p, &pt, FillRule::Winding, ts, None),
        }
    }

    pub fn svg_fill(&mut self, d: &str, hex: u32, dx: f32, dy: f32) {
        let ts = self.at(dx, dy, 1.0);
        self.fill(svg(d), hex, ts);
    }

    pub fn svg_line(&mut self, d: &str, hex: u32, width: f32, dx: f32, dy: f32) {
        let ts = self.at(dx, dy, 1.0);
        self.line(svg(d), hex, width, true, ts);
    }

    /// Контур із сітки іконки (напр. 24×24), зсунутий на (dx, dy) і масштабований `s`; товщина — у сітці.
    #[allow(clippy::too_many_arguments)]
    pub fn svg_line_scaled(&mut self, d: &str, hex: u32, width: f32, round_cap: bool, dx: f32, dy: f32, s: f32) {
        let ts = self.at(dx, dy, s);
        self.line(svg(d), hex, width, round_cap, ts);
    }

    /// Пікселі BGRA з перемноженою альфою — формат для UpdateLayeredWindow.
    pub fn bgra_premul(&self) -> Vec<u8> {
        let mut out = self.pm.data().to_vec();
        for px in out.as_chunks_mut::<4>().0 {
            px.swap(0, 2);
        }
        out
    }

    /// Пікселі BGRA з неперемноженою альфою — формат .ico.
    pub fn bgra_straight(&self) -> Vec<u8> {
        let mut out = self.bgra_premul();
        for px in out.as_chunks_mut::<4>().0 {
            let a = px[3] as u32;
            if a > 0 && a < 255 {
                for c in &mut px[..3] {
                    *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8;
                }
            }
        }
        out
    }
}

// ---------------------------------------------------------------- кіт

pub const FUR: u32 = 0x231F28;
pub const WHITE: u32 = 0xF8F4EA;
pub const EYES: u32 = 0xFFD36B;
pub const NOSE: u32 = 0xE58F86;

/// Колір контуру кота залежить від тла.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Theme {
    /// Вечірня кімната й темний віджет.
    Evening,
    /// Полиця тижня.
    Shelf,
    /// Денна кімната.
    Day,
}

impl Theme {
    pub fn outline(self) -> u32 {
        match self {
            Theme::Evening => 0xD5DEDA,
            Theme::Shelf => 0xE3CDA6,
            Theme::Day => 0x5F5868,
        }
    }
}

/// Видима товщина контуру на екрані за масштабу 100%, px. З масштабом екрана
/// росте разом із котом (усе полотно множиться на DPI-коефіцієнт).
pub const OUTLINE_PX: f32 = 1.6;
/// Кіт у дизайні намальований у групі scale(.68).
const CAT_SCALE: f32 = 0.68;

/// Чорно-білий кіт на подушці (полотно 76×64 у точці dx, dy, масштаб s): сидить або спить.
pub fn draw_cat(c: &mut Canvas, dx: f32, dy: f32, s: f32, awake: bool, theme: Theme) {
    draw_cat_frame(c, dx, dy, s, if awake { Frame::Awake } else { Frame::Sleep(0) }, theme);
}

/// Перетворення `m` навколо точки (ox, oy) — як transform-origin у CSS.
fn about(ox: f32, oy: f32, m: Transform) -> Transform {
    Transform::from_translate(ox, oy).pre_concat(m).pre_translate(-ox, -oy)
}

/// Кадр кота на подушці за макетом «Анімації кота» (v.0.4). Геометрія й точки обертання —
/// з макета: transform-box: fill-box і transform-origin кожної частини переведено в координати групи.
pub fn draw_cat_frame(c: &mut Canvas, dx: f32, dy: f32, s: f32, f: Frame, theme: Theme) {
    let base = c.at(dx, dy, s);
    c.fill(ellipse(38.0, 50.0, 34.0, 13.0), 0x2F6F78, base);
    c.fill(ellipse(38.0, 47.0, 30.0, 10.0), 0x418C95, base);
    let t = base.pre_concat(Transform::from_row(CAT_SCALE, 0.0, 0.0, CAT_SCALE, 38.0, 46.0));
    let o = theme.outline();
    // Товщина контуру в одиницях групи: на 100% та на полотні 1:1 дає OUTLINE_PX.
    let ow = OUTLINE_PX / CAT_SCALE;
    let pose = Pose::default();
    match f {
        // Дихання (cm-breath): до scale(1.03, 1.07) від низу по центру, три кроки.
        Frame::Sleep(i) => {
            let k = i as f32 / 3.0;
            sleeping(c, t.pre_concat(about(0.0, 9.0, Transform::from_scale(1.0 + 0.03 * k, 1.0 + 0.07 * k))), o, ow)
        }
        // Засинання й пробудження (cm-a / cm-b): стискання від лінії лап.
        Frame::FallAsleep(2) => sleeping(c, t.pre_concat(Transform::from_scale(1.0, 1.08)), o, ow),
        Frame::FallAsleep(i) => {
            sitting(c, t.pre_concat(Transform::from_scale(1.0, if i == 0 { 0.88 } else { 0.72 })), o, ow, pose)
        }
        Frame::WakeUp(0) => sitting(c, t.pre_concat(Transform::from_scale(1.0, 0.72)), o, ow, pose),
        Frame::WakeUp(_) => sitting(c, t.pre_concat(Transform::from_scale(0.96, 1.08)), o, ow, pose),
        Frame::Awake => sitting(c, t, o, ow, pose),
        Frame::Blink(i) => sitting(c, t, o, ow, Pose { blink: if i == 1 { 0.45 } else { 0.1 }, ..pose }),
        Frame::Ear => sitting(c, t, o, ow, Pose { ear: 16.0, ..pose }),
        Frame::Tail(i) => sitting(c, t, o, ow, Pose { tail: TAIL_DEG[i as usize % TAIL_DEG.len()], ..pose }),
        Frame::Paw(i) => sitting(c, t, o, ow, Pose { paw: Some(i), ..pose }),
        Frame::Joy(i) => sitting(c, t.pre_translate(0.0, if i == 1 { -3.0 } else { 0.0 }), o, ow, Pose { joy: true, ..pose }),
    }
}

#[derive(Clone, Copy)]
struct Pose {
    /// Висота очей: 1 — розплющені.
    blink: f32,
    /// Кут вуха, градуси.
    ear: f32,
    tail: f32,
    /// Яка лапа піднята.
    paw: Option<u8>,
    /// З книгою й радісними очима.
    joy: bool,
}

impl Default for Pose {
    fn default() -> Self {
        Pose { blink: 1.0, ear: 0.0, tail: 0.0, paw: None, joy: false }
    }
}

fn sleeping(c: &mut Canvas, t: Transform, o: u32, ow: f32) {
    c.fill_outlined("M-34 -4Q-36 -32 0 -33Q36 -32 35 -6Q30 8 0 8Q-30 8 -34 -4z", FUR, o, ow, t);
    let tail = "M30 -8Q38 10 8 9Q-10 9 -14 2";
    c.line(svg(tail), o, 9.0 + 2.0 * ow, true, t);
    c.line(svg(tail), FUR, 9.0, true, t);
    c.line(svg("M0 8.5Q-10 7.5 -14 2"), WHITE, 9.0, true, t);
    c.fill_outlined("M-33 -22L-31 -34L-21 -27L-13 -34L-9 -21Q-7 -4 -21 -3Q-36 -4 -33 -22z", FUR, o, ow, t);
    c.fill(
        svg("M-21.5 -25Q-20.5 -17 -18.5 -14Q-12.5 -12 -14 -7.5Q-21 -2.5 -28 -7.5Q-30.5 -12 -24.5 -14Q-22.5 -17 -21.5 -25z"),
        WHITE,
        t,
    );
    c.line(svg("M-30.5 -16q2.5 3 5.5 0M-18 -16q2.5 3 5.5 0"), WHITE, 2.0, true, t);
    c.fill(svg("M-23 -11h3.5l-1.75 2.2z"), NOSE, t);
}

fn sitting(c: &mut Canvas, t: Transform, o: u32, ow: f32, p: Pose) {
    // Хвіст (cm-tail): обертання навколо основи, 10 % / 95 % рамки контуру.
    let tt = t.pre_concat(Transform::from_rotate_at(p.tail, 21.7, 0.7));
    let tail = "M20 2Q42 -2 36 -24";
    c.line(svg(tail), o, 8.0 + 2.0 * ow, true, tt);
    c.line(svg(tail), FUR, 8.0, true, tt);
    c.line(svg("M37 -17Q37 -21 36 -24"), WHITE, 8.0, true, tt);
    c.fill_outlined("M-18 4Q-20 -30 -4 -38H6Q22 -28 20 4z", FUR, o, ow, t);
    c.fill(svg("M-7 -33Q1 -29 9 -33Q12 -18 6 -9Q1 -5 -4 -9Q-10 -18 -7 -33z"), WHITE, t);
    if p.joy {
        c.fill(svg("M-12 -14h26v13h-26z"), 0xE8AE35, t);
        c.line(svg("M-12 -14h26v13h-26z"), 0x7A5310, 1.5, false, t);
        c.fill(svg("M-12 -14h26v3h-26z"), 0xF3E6C6, t);
        c.line(svg("M-7 -6h16"), 0x7A5310, 2.0, false, t);
    }
    // Лапи (cm-p1 / cm-p2): по черзі на 4 вгору.
    let up = |i: u8| if p.paw == Some(i) { -4.0 } else { 0.0 };
    c.fill(ellipse(-7.0, 2.5 + up(0), 7.0, 4.0), WHITE, t);
    c.fill(ellipse(9.0, 2.5 + up(1), 7.0, 4.0), WHITE, t);
    // Праве вухо окремо, щоб смикалося (cm-ear: 16° навколо основи).
    let te = t.pre_concat(Transform::from_rotate_at(p.ear, 8.6, -50.7));
    c.fill_outlined("M6 -54L18 -66L19 -49z", FUR, o, ow, te);
    c.fill(svg("M12 -57l3.5 -4.5l.5 5z"), NOSE, te);
    c.fill_outlined("M-17 -48L-16 -66L-5 -57H7Q17 -56 19 -48Q18 -32 1 -32Q-16 -32 -17 -48z", FUR, o, ow, t);
    c.fill(svg("M9 -55L17 -57L17.5 -50z"), FUR, t);
    c.fill(svg("M-13 -57l-.5 -4.5l4 3.5z"), NOSE, t);
    c.fill(svg("M1 -56Q2.5 -47 4 -44Q11 -41 8 -36.5Q1 -32 -6 -36.5Q-9 -41 -2 -44Q-.5 -47 1 -56z"), WHITE, t);
    if p.joy {
        c.line(svg("M-12 -47q4 -5 8 0M6 -47q4 -5 8 0"), WHITE, 2.2, true, t);
    } else {
        // Кліпання (cm-blink): очі стискаються по вертикалі навколо свого центру.
        let ty = t.pre_concat(about(1.0, -48.0, Transform::from_scale(1.0, p.blink)));
        c.fill(ellipse(-8.0, -48.0, 3.8, 4.5), EYES, ty);
        c.fill(ellipse(10.0, -48.0, 3.8, 4.5), EYES, ty);
        c.line(svg("M-8 -51v6M10 -51v6"), FUR, 2.0, false, ty);
    }
    c.fill(svg("M-1 -42.5h4l-2 2.5z"), NOSE, t);
}

/// Голова кота для згорнутого віджета (сітка 24, показ 28×28 у точці cx, cy).
/// Хвоста й лап тут немає: хвіст — нахил голови (cm-tilt), лапи — кивок (cm-nod).
pub fn draw_cat_head(c: &mut Canvas, cx: f32, cy: f32, f: Frame, theme: Theme) {
    let k = 28.0 / 24.0;
    let base = c.at(cx, cy, k);
    let tilt = [5.0, 10.0, 10.0, 10.0, 10.0, 10.0, 5.0];
    let m = match f {
        Frame::Tail(i) => Transform::from_rotate_at(tilt[i as usize % tilt.len()], 12.0, 17.6),
        Frame::Paw(0) => Transform::from_translate(0.0, 1.0),
        Frame::Joy(1) => Transform::from_translate(0.0, -3.0),
        Frame::FallAsleep(0) => about(12.0, 21.0, Transform::from_scale(1.0, 0.88)),
        Frame::FallAsleep(1) | Frame::WakeUp(0) => about(12.0, 21.0, Transform::from_scale(1.0, 0.72)),
        Frame::FallAsleep(_) => about(12.0, 21.0, Transform::from_scale(1.0, 1.08)),
        Frame::WakeUp(_) => about(12.0, 21.0, Transform::from_scale(0.96, 1.08)),
        _ => Transform::identity(),
    };
    let t = base.pre_concat(m);
    c.fill_outlined("M3 4l6 4h6l6-4v10a7 7 0 0 1-7 7h-4a7 7 0 0 1-7-7z", FUR, theme.outline(), 1.3, t);
    c.fill(svg("M12 8.5Q12.7 13 13.6 14.5Q18 16 16.3 18.6Q12 21.3 7.7 18.6Q6 16 10.4 14.5Q11.3 13 12 8.5z"), WHITE, t);
    c.fill(svg("M10.8 15.5h2.4l-1.2 1.5z"), NOSE, t);
    match f {
        Frame::Sleep(_) | Frame::FallAsleep(2) => c.line(svg("M5.5 12q1.7 1.9 3.6 0M14.9 12q1.7 1.9 3.6 0"), WHITE, 1.6, true, t),
        Frame::Joy(_) => c.line(svg("M5.5 13q1.7 -2.5 3.6 0M14.9 13q1.7 -2.5 3.6 0"), WHITE, 1.6, true, t),
        _ => {
            let blink = match f {
                Frame::Blink(1) => 0.45,
                Frame::Blink(_) => 0.1,
                _ => 1.0,
            };
            let ty = t.pre_concat(about(12.0, 12.3, Transform::from_scale(1.0, blink)));
            c.fill(ellipse(7.3, 12.3, 2.0, 2.6), EYES, ty);
            c.fill(ellipse(16.7, 12.3, 2.0, 2.6), EYES, ty);
            c.line(svg("M7.3 10.3v4M16.7 10.3v4"), FUR, 1.3, false, ty);
        }
    }
}

// ---------------------------------------------------------------- текст

/// Гарнітура потрібної ваги: по одній на кожен файл сімейства (латинка, кирилиця…).
struct Face {
    faces: Vec<IDWriteFontFace>,
    upem: f32,
    ascent: f32,
    descent: f32,
}

pub struct Fonts {
    dw: IDWriteFactory2,
    /// (сімейство, файл як ресурс зі змінними осями).
    files: Vec<(&'static str, IDWriteFontResource)>,
    cache: Vec<((&'static str, i32), Face)>,
}

#[derive(Clone, Copy)]
pub struct TextStyle {
    pub family: &'static str,
    pub weight: i32,
    /// Розмір у px дизайну (CSS font-size).
    pub size: f32,
    /// CSS line-height у px дизайну; базова лінія ставиться як у браузері.
    pub line_height: f32,
    pub color: u32,
}

impl Fonts {
    pub fn new() -> Result<Fonts> {
        unsafe {
            let dw: IDWriteFactory2 = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let files = match load_fonts(&dw) {
                Ok(f) => f,
                Err(e) => {
                    crate::logf!("шрифти не завантажилися, буде Segoe UI: {e}");
                    Vec::new()
                }
            };
            Ok(Fonts { dw, files, cache: Vec::new() })
        }
    }

    fn face(&mut self, family: &'static str, weight: i32) -> Result<&Face> {
        if let Some(i) = self.cache.iter().position(|(k, _)| *k == (family, weight)) {
            return Ok(&self.cache[i].1);
        }
        unsafe {
            // Змінні шрифти: вага задається віссю wght, а не окремим файлом.
            let axis = [DWRITE_FONT_AXIS_VALUE { axisTag: DWRITE_FONT_AXIS_TAG_WEIGHT, value: weight as f32 }];
            let mut faces: Vec<IDWriteFontFace> = Vec::new();
            for (fam, res) in &self.files {
                if *fam == family {
                    if let Ok(f) = res.CreateFontFace(DWRITE_FONT_SIMULATIONS_NONE, &axis).and_then(|f| f.cast()) {
                        faces.push(f);
                    }
                }
            }
            if faces.is_empty() {
                faces.push(system_face(&self.dw, if family == "Podkova" { "Georgia" } else { "Segoe UI" }, weight)?);
            }
            let mut m = DWRITE_FONT_METRICS::default();
            faces[0].GetMetrics(&mut m);
            let face = Face { faces, upem: m.designUnitsPerEm as f32, ascent: m.ascent as f32, descent: m.descent as f32 };
            self.cache.push(((family, weight), face));
            Ok(&self.cache.last().unwrap().1)
        }
    }

    /// Розкласти рядок на гліфи: (номер файла шрифту, гліф, ширина в px дизайну).
    /// Без шейпінгу й кернінгу: для латинки й кирилиці в один рядок цього досить.
    fn shape(&mut self, st: &TextStyle, text: &str) -> Result<Vec<(usize, u16, f32)>> {
        let face = self.face(st.family, st.weight)?;
        let cps: Vec<u32> = text.chars().map(|c| c as u32).collect();
        let n = cps.len();
        let mut per_face = Vec::with_capacity(face.faces.len());
        unsafe {
            for f in &face.faces {
                let mut g = vec![0u16; n];
                f.GetGlyphIndices(cps.as_ptr(), n as u32, g.as_mut_ptr())?;
                per_face.push(g);
            }
            let mut out = Vec::with_capacity(n);
            for i in 0..n {
                let which = (0..face.faces.len()).find(|&k| per_face[k][i] != 0).unwrap_or(0);
                let g = per_face[which][i];
                let mut gm = DWRITE_GLYPH_METRICS::default();
                face.faces[which].GetDesignGlyphMetrics(&g, 1, &mut gm, false)?;
                out.push((which, g, gm.advanceWidth as f32 * st.size / face.upem));
            }
            Ok(out)
        }
    }

    pub fn measure(&mut self, st: &TextStyle, text: &str) -> f32 {
        self.shape(st, text).map(|g| g.iter().map(|x| x.2).sum()).unwrap_or(0.0)
    }

    /// Обрізати з «…», щоб рядок вліз у `max` px дизайну (як CSS text-overflow: ellipsis).
    pub fn ellipsize(&mut self, st: &TextStyle, text: &str, max: f32) -> String {
        if self.measure(st, text) <= max {
            return text.to_string();
        }
        let chars: Vec<char> = text.chars().collect();
        for n in (0..chars.len()).rev() {
            let mut s: String = chars[..n].iter().collect::<String>().trim_end().to_string();
            s.push('…');
            if self.measure(st, &s) <= max {
                return s;
            }
        }
        "…".to_string()
    }

    /// Намалювати рядок: `x` — лівий край, `top` — верх рядка CSS-висотою `line_height`.
    /// Усе, що правіше `clip_right` (px дизайну), відсікається.
    pub fn draw(&mut self, c: &mut Canvas, st: &TextStyle, text: &str, x: f32, top: f32, clip_right: f32) -> Result<()> {
        let glyphs = self.shape(st, text)?;
        let scale = c.ts.sx;
        let (faces, baseline) = {
            let f = self.face(st.family, st.weight)?;
            let a = f.ascent * st.size / f.upem;
            let d = f.descent * st.size / f.upem;
            // Як у браузері: півінтерліньяжу над і під вмістом рядка.
            (f.faces.clone(), top + (st.line_height - (a + d)) / 2.0 + a)
        };
        // Зсув полотна (наприклад, поля під тінь у меню) — як для фігур.
        let (ox, oy) = (c.ts.tx, c.ts.ty);
        let clip_px = (clip_right * scale + ox).round() as i32;
        let mut pen = x;
        let mut i = 0;
        while i < glyphs.len() {
            // Суцільний відрізок гліфів з одного файла шрифту.
            let which = glyphs[i].0;
            let start_pen = pen;
            let mut idx = Vec::new();
            let mut adv = Vec::new();
            while i < glyphs.len() && glyphs[i].0 == which {
                idx.push(glyphs[i].1);
                adv.push(glyphs[i].2 * scale);
                pen += glyphs[i].2;
                i += 1;
            }
            let mut run = DWRITE_GLYPH_RUN {
                fontFace: ManuallyDrop::new(Some(faces[which].clone())),
                fontEmSize: st.size * scale,
                glyphCount: idx.len() as u32,
                glyphIndices: idx.as_ptr(),
                glyphAdvances: adv.as_ptr(),
                glyphOffsets: std::ptr::null(),
                isSideways: BOOL(0),
                bidiLevel: 0,
            };
            let res = unsafe {
                self.dw.CreateGlyphRunAnalysis(
                    &run,
                    None,
                    DWRITE_RENDERING_MODE_NATURAL_SYMMETRIC,
                    DWRITE_MEASURING_MODE_NATURAL,
                    DWRITE_GRID_FIT_MODE_DEFAULT,
                    DWRITE_TEXT_ANTIALIAS_MODE_GRAYSCALE,
                    start_pen * scale + ox,
                    baseline * scale + oy,
                )
            };
            unsafe { ManuallyDrop::drop(&mut run.fontFace) };
            blit_coverage(c, &res?, st.color, clip_px)?;
        }
        Ok(())
    }
}

/// Покриття від DirectWrite → колір у полотні (перемножена альфа, «джерело поверх»).
fn blit_coverage(c: &mut Canvas, a: &IDWriteGlyphRunAnalysis, hex: u32, clip_px: i32) -> Result<()> {
    unsafe {
        // Для згладжених режимів DirectWrite віддає текстуру 3×1 (у сірому режимі канали рівні).
        let (tt, bpp) = {
            let b = a.GetAlphaTextureBounds(DWRITE_TEXTURE_CLEARTYPE_3x1)?;
            if b.right > b.left && b.bottom > b.top {
                (DWRITE_TEXTURE_CLEARTYPE_3x1, 3usize)
            } else {
                (DWRITE_TEXTURE_ALIASED_1x1, 1usize)
            }
        };
        let b: RECT = a.GetAlphaTextureBounds(tt)?;
        let (bw, bh) = ((b.right - b.left) as usize, (b.bottom - b.top) as usize);
        if bw == 0 || bh == 0 {
            return Ok(());
        }
        let mut buf = vec![0u8; bw * bh * bpp];
        a.CreateAlphaTexture(tt, &b, &mut buf)?;
        let (pw, ph) = (c.pm.width() as i32, c.pm.height() as i32);
        let (sr, sg, sb) = ((hex >> 16) & 0xFF, (hex >> 8) & 0xFF, hex & 0xFF);
        let data = c.pm.data_mut();
        for row in 0..bh {
            let y = b.top + row as i32;
            if y < 0 || y >= ph {
                continue;
            }
            for col in 0..bw {
                let x = b.left + col as i32;
                if x < 0 || x >= pw || x >= clip_px {
                    continue;
                }
                let k = (row * bw + col) * bpp;
                let cov = if bpp == 3 { (buf[k] as u32 + buf[k + 1] as u32 + buf[k + 2] as u32) / 3 } else { buf[k] as u32 };
                if cov == 0 {
                    continue;
                }
                let o = ((y * pw + x) * 4) as usize;
                let inv = 255 - cov;
                data[o] = ((sr * cov + data[o] as u32 * inv) / 255) as u8;
                data[o + 1] = ((sg * cov + data[o + 1] as u32 * inv) / 255) as u8;
                data[o + 2] = ((sb * cov + data[o + 2] as u32 * inv) / 255) as u8;
                data[o + 3] = (cov + data[o + 3] as u32 * inv / 255) as u8;
            }
        }
    }
    Ok(())
}

/// Запасний шрифт із системи, якщо вбудовані не завантажилися.
unsafe fn system_face(dw: &IDWriteFactory2, family: &str, weight: i32) -> Result<IDWriteFontFace> {
    let mut sys = None;
    dw.GetSystemFontCollection(&mut sys, false)?;
    let coll = sys.ok_or(windows::core::Error::from(E_FAIL))?;
    let name = crate::win::wide(family);
    let mut idx = 0u32;
    let mut exists = BOOL(0);
    coll.FindFamilyName(PCWSTR(name.as_ptr()), &mut idx, &mut exists)?;
    if !exists.as_bool() {
        idx = 0;
    }
    coll.GetFontFamily(idx)?
        .GetFirstMatchingFont(DWRITE_FONT_WEIGHT(weight), DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL)?
        .CreateFontFace()
}

/// Шрифти, вбудовані в exe (woff2), → ресурси DirectWrite у пам'яті.
unsafe fn load_fonts(dw: &IDWriteFactory2) -> Result<Vec<(&'static str, IDWriteFontResource)>> {
    let f6: IDWriteFactory6 = dw.cast()?;
    let loader = f6.CreateInMemoryFontFileLoader()?;
    f6.RegisterFontFileLoader(&loader)?;
    let mut out = Vec::new();
    for (family, data) in FONT_FILES {
        let stream = f6.UnpackFontFile(DWRITE_CONTAINER_TYPE_WOFF2, data.as_ptr() as *const _, data.len() as u32)?;
        let size = stream.GetFileSize()?;
        let mut frag: *mut std::ffi::c_void = std::ptr::null_mut();
        let mut ctx: *mut std::ffi::c_void = std::ptr::null_mut();
        stream.ReadFileFragment(&mut frag as *mut _, 0, size, &mut ctx)?;
        // owner = None: завантажувач робить власну копію даних.
        let file = loader.CreateInMemoryFontFileReference(&f6, frag as *const _, size as u32, None)?;
        stream.ReleaseFileFragment(ctx);
        out.push((*family, f6.CreateFontResource(&file, 0)?));
    }
    Ok(out)
}

// ---------------------------------------------------------------- вивід у вікно

/// Показати полотно в шарованому вікні (UpdateLayeredWindow, альфа на піксель).
pub fn present_layered(hwnd: windows::Win32::Foundation::HWND, c: &Canvas, x: i32, y: i32) -> Result<()> {
    use windows::Win32::Foundation::{COLORREF, POINT, SIZE};
    use windows::Win32::UI::WindowsAndMessaging::{UpdateLayeredWindow, ULW_ALPHA};
    let (w, h) = (c.pm.width() as i32, c.pm.height() as i32);
    unsafe {
        let screen = GetDC(None);
        let dc = CreateCompatibleDC(screen);
        ReleaseDC(None, screen);
        let bi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
        let bmp = match CreateDIBSection(dc, &bi, DIB_RGB_COLORS, &mut bits, None, 0) {
            Ok(b) => b,
            Err(e) => {
                let _ = DeleteDC(dc);
                return Err(e);
            }
        };
        let px = c.bgra_premul();
        std::ptr::copy_nonoverlapping(px.as_ptr(), bits as *mut u8, px.len());
        let old = SelectObject(dc, bmp);
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        let r = UpdateLayeredWindow(
            hwnd,
            None,
            Some(&POINT { x, y }),
            Some(&SIZE { cx: w, cy: h }),
            dc,
            Some(&POINT { x: 0, y: 0 }),
            COLORREF(0),
            Some(&blend),
            ULW_ALPHA,
        );
        SelectObject(dc, old);
        let _ = DeleteObject(bmp);
        let _ = DeleteDC(dc);
        r
    }
}

/// Постійна поверхня шарованого вікна: DIB, що живе між кадрами. Повне оновлення —
/// UpdateLayeredWindow; кадр кота — лише його прямокутник (UpdateLayeredWindowIndirect з
/// prcDirty), без перемальовування решти віджета й без нових об'єктів GDI.
pub struct LayeredSurface {
    dc: HDC,
    bmp: HBITMAP,
    old: HGDIOBJ,
    bits: *mut u8,
    pub w: i32,
    pub h: i32,
}

impl LayeredSurface {
    pub fn new(w: i32, h: i32) -> Result<LayeredSurface> {
        unsafe {
            let screen = GetDC(None);
            let dc = CreateCompatibleDC(screen);
            ReleaseDC(None, screen);
            let bi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
            let bmp = match CreateDIBSection(dc, &bi, DIB_RGB_COLORS, &mut bits, None, 0) {
                Ok(b) => b,
                Err(e) => {
                    let _ = DeleteDC(dc);
                    return Err(e);
                }
            };
            let old = SelectObject(dc, bmp);
            Ok(LayeredSurface { dc, bmp, old, bits: bits as *mut u8, w, h })
        }
    }

    /// Пікселі BGRA з перемноженою альфою, рядок за рядком згори.
    pub fn pixels(&mut self) -> &mut [u8] {
        unsafe { std::slice::from_raw_parts_mut(self.bits, (self.w * self.h * 4) as usize) }
    }

    fn blend() -> BLENDFUNCTION {
        BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 }
    }

    /// Усе вікно: розмір і позиція разом із пікселями.
    pub fn present(&self, hwnd: windows::Win32::Foundation::HWND, x: i32, y: i32) -> Result<()> {
        use windows::Win32::Foundation::{COLORREF, POINT, SIZE};
        use windows::Win32::UI::WindowsAndMessaging::{UpdateLayeredWindow, ULW_ALPHA};
        unsafe {
            UpdateLayeredWindow(
                hwnd,
                None,
                Some(&POINT { x, y }),
                Some(&SIZE { cx: self.w, cy: self.h }),
                self.dc,
                Some(&POINT { x: 0, y: 0 }),
                COLORREF(0),
                Some(&Self::blend()),
                ULW_ALPHA,
            )
        }
    }

    /// Лише прямокутник (x, y, w, h): DWM оновлює тільки його.
    pub fn present_dirty(&self, hwnd: windows::Win32::Foundation::HWND, r: (i32, i32, i32, i32)) -> Result<()> {
        use windows::Win32::Foundation::{COLORREF, POINT, SIZE};
        use windows::Win32::UI::WindowsAndMessaging::{UpdateLayeredWindowIndirect, ULW_ALPHA, UPDATELAYEREDWINDOWINFO};
        let size = SIZE { cx: self.w, cy: self.h };
        let src = POINT { x: 0, y: 0 };
        let blend = Self::blend();
        let dirty = RECT { left: r.0, top: r.1, right: r.0 + r.2, bottom: r.1 + r.3 };
        let info = UPDATELAYEREDWINDOWINFO {
            cbSize: std::mem::size_of::<UPDATELAYEREDWINDOWINFO>() as u32,
            hdcDst: HDC::default(),
            pptDst: std::ptr::null(),
            psize: &size,
            hdcSrc: self.dc,
            pptSrc: &src,
            crKey: COLORREF(0),
            pblend: &blend,
            dwFlags: ULW_ALPHA,
            prcDirty: &dirty,
        };
        unsafe { UpdateLayeredWindowIndirect(hwnd, &info).ok() }
    }
}

impl Drop for LayeredSurface {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = DeleteObject(self.bmp);
            let _ = DeleteDC(self.dc);
        }
    }
}

/// Скопіювати прямокутник (x, y, w, h) з `src` (рядок `src_w` пікселів) у суцільний буфер.
pub fn copy_rect(src: &[u8], src_w: i32, r: (i32, i32, i32, i32), out: &mut Vec<u8>) {
    out.clear();
    for row in r.1..r.1 + r.3 {
        let a = ((row * src_w + r.0) * 4) as usize;
        out.extend_from_slice(&src[a..a + (r.2 * 4) as usize]);
    }
}

/// Один піксель: кадр (BGRA з перемноженою альфою) поверх того, що під ним:
/// результат = кадр + під ним × (1 − альфа кадру).
#[inline]
pub fn blend_px(d: &mut [u8], under: &[u8], s: &[u8]) {
    let sa = s[3] as u32;
    if sa == 255 {
        d.copy_from_slice(s);
    } else if sa == 0 {
        d.copy_from_slice(under);
    } else {
        for k in 0..4 {
            d[k] = (s[k] as u32 + (under[k] as u32 * (255 - sa) + 127) / 255) as u8;
        }
    }
}

/// Зберегти полотно у 32-бітний BMP (для перевірки малювання).
pub fn save_bmp(c: &Canvas, path: &std::path::Path) -> std::io::Result<()> {
    save_bgra_bmp(&c.bgra_straight(), c.pm.width() as i32, c.pm.height() as i32, path)
}

/// Зберегти пікселі BGRA (непрозоре тло) у 32-бітний BMP.
pub fn save_bgra_bmp(px: &[u8], w: i32, h: i32, path: &std::path::Path) -> std::io::Result<()> {
    let mut out = Vec::with_capacity(54 + px.len());
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&(54 + px.len() as u32).to_le_bytes());
    out.extend_from_slice(&[0, 0, 0, 0]);
    out.extend_from_slice(&54u32.to_le_bytes());
    for v in [40u32, w as u32, (-h) as u32] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    for _ in 0..6 {
        out.extend_from_slice(&0u32.to_le_bytes());
    }
    out.extend_from_slice(px);
    std::fs::write(path, out)
}
