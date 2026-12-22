//! Малювання віджета й іконки трею: Direct2D з програмним рендером
//! (без драйвера відеокарти, щоб тримати пам'ять у межах) + DirectWrite
//! зі шрифтами Podkova і Nunito, вбудованими в exe.

use crate::svgpath::{self, Cmd};
use windows::core::{w, Interface, Result, PCWSTR};
use windows::Foundation::Numerics::Matrix3x2;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::*;

const FONT_LATIN: &[&[u8]] = &[
    include_bytes!("../../../assets/fonts/nunito-latin.woff2"),
    include_bytes!("../../../assets/fonts/nunito-latin-ext.woff2"),
    include_bytes!("../../../assets/fonts/podkova-latin.woff2"),
    include_bytes!("../../../assets/fonts/podkova-latin-ext.woff2"),
];
const FONT_CYR: &[&[u8]] = &[
    include_bytes!("../../../assets/fonts/nunito-cyrillic.woff2"),
    include_bytes!("../../../assets/fonts/nunito-cyrillic-ext.woff2"),
    include_bytes!("../../../assets/fonts/podkova-cyrillic.woff2"),
    include_bytes!("../../../assets/fonts/podkova-cyrillic-ext.woff2"),
];

pub fn rgb(hex: u32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: ((hex >> 16) & 0xFF) as f32 / 255.0,
        g: ((hex >> 8) & 0xFF) as f32 / 255.0,
        b: (hex & 0xFF) as f32 / 255.0,
        a: 1.0,
    }
}

pub fn parse_hex(s: &str) -> u32 {
    u32::from_str_radix(s.trim_start_matches('#'), 16).unwrap_or(0xA3AFBA)
}

pub struct Gfx {
    pub d2d: ID2D1Factory,
    /// DirectWrite і шрифти вантажаться лише тоді, коли вперше треба текст.
    text: std::cell::OnceCell<Option<TextRes>>,
    round: ID2D1StrokeStyle,
}

struct TextRes {
    dw: IDWriteFactory,
    latin: Option<IDWriteFontCollection>,
    fallback: Option<IDWriteFontFallback>,
}

impl Gfx {
    pub fn new() -> Result<Gfx> {
        unsafe {
            let d2d: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let round = d2d.CreateStrokeStyle(
                &D2D1_STROKE_STYLE_PROPERTIES {
                    startCap: D2D1_CAP_STYLE_ROUND,
                    endCap: D2D1_CAP_STYLE_ROUND,
                    dashCap: D2D1_CAP_STYLE_ROUND,
                    lineJoin: D2D1_LINE_JOIN_ROUND,
                    miterLimit: 10.0,
                    dashStyle: D2D1_DASH_STYLE_SOLID,
                    dashOffset: 0.0,
                },
                None,
            )?;
            Ok(Gfx { d2d, text: std::cell::OnceCell::new(), round })
        }
    }

    fn text(&self) -> Result<&TextRes> {
        let res = self.text.get_or_init(|| unsafe {
            let dw: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).ok()?;
            let (latin, fallback) = match load_fonts(&dw) {
                Ok((l, f)) => (Some(l), Some(f)),
                Err(e) => {
                    crate::logf!("шрифти не завантажилися, буде Segoe UI: {e}");
                    (None, None)
                }
            };
            Some(TextRes { dw, latin, fallback })
        });
        res.as_ref().ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_FAIL))
    }

    /// Текстовий формат: `family` — "Nunito" або "Podkova".
    pub fn text_format(&self, family: &str, weight: i32, size: f32) -> Result<IDWriteTextFormat> {
        let t = self.text()?;
        unsafe {
            let (fam, coll): (Vec<u16>, Option<&IDWriteFontCollection>) = match &t.latin {
                Some(c) => (crate::win::wide(family), Some(c)),
                None => (crate::win::wide(if family == "Podkova" { "Georgia" } else { "Segoe UI" }), None),
            };
            let f = t.dw.CreateTextFormat(
                PCWSTR(fam.as_ptr()),
                coll,
                DWRITE_FONT_WEIGHT(weight),
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                w!("uk-UA"),
            )?;
            f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            if let (Some(fb), Ok(f1)) = (&t.fallback, f.cast::<IDWriteTextFormat1>()) {
                f1.SetFontFallback(fb)?;
            }
            Ok(f)
        }
    }

    pub fn geometry(&self, d: &str, filled: bool) -> Result<ID2D1PathGeometry> {
        unsafe {
            let geo = self.d2d.CreatePathGeometry()?;
            let sink = geo.Open()?;
            let begin = if filled { D2D1_FIGURE_BEGIN_FILLED } else { D2D1_FIGURE_BEGIN_HOLLOW };
            let mut open = false;
            let p = |x: f32, y: f32| D2D_POINT_2F { x, y };
            for c in svgpath::parse(d) {
                match c {
                    Cmd::Move(x, y) => {
                        if open {
                            sink.EndFigure(D2D1_FIGURE_END_OPEN);
                        }
                        sink.BeginFigure(p(x, y), begin);
                        open = true;
                    }
                    Cmd::Line(x, y) => sink.AddLine(p(x, y)),
                    Cmd::Quad(x1, y1, x, y) => {
                        sink.AddQuadraticBezier(&D2D1_QUADRATIC_BEZIER_SEGMENT { point1: p(x1, y1), point2: p(x, y) })
                    }
                    Cmd::Cubic(x1, y1, x2, y2, x, y) => sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                        point1: p(x1, y1),
                        point2: p(x2, y2),
                        point3: p(x, y),
                    }),
                    Cmd::Close => {
                        if open {
                            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                            open = false;
                        }
                    }
                }
            }
            if open {
                sink.EndFigure(D2D1_FIGURE_END_OPEN);
            }
            sink.Close()?;
            Ok(geo)
        }
    }

    pub fn round_stroke(&self) -> &ID2D1StrokeStyle {
        &self.round
    }
}

/// Шрифти з дизайну розбиті Google Fonts на латинку й кирилицю окремими файлами
/// з однаковою назвою сімейства. Тому: латинка — основна колекція, кирилиця —
/// окрема колекція, підключена через запасні шрифти (font fallback) для
/// кириличних діапазонів Unicode.
unsafe fn load_fonts(dw: &IDWriteFactory) -> Result<(IDWriteFontCollection, IDWriteFontFallback)> {
    let f5: IDWriteFactory5 = dw.cast()?;
    let loader = f5.CreateInMemoryFontFileLoader()?;
    f5.RegisterFontFileLoader(&loader)?;

    let build = |files: &[&[u8]]| -> Result<IDWriteFontCollection1> {
        let builder: IDWriteFontSetBuilder1 = f5.CreateFontSetBuilder()?.cast()?;
        for data in files {
            let stream =
                f5.UnpackFontFile(DWRITE_CONTAINER_TYPE_WOFF2, data.as_ptr() as *const _, data.len() as u32)?;
            let size = stream.GetFileSize()?;
            let mut frag: *mut std::ffi::c_void = std::ptr::null_mut();
            let mut ctx: *mut std::ffi::c_void = std::ptr::null_mut();
            stream.ReadFileFragment(&mut frag as *mut _ as *mut *mut std::ffi::c_void, 0, size, &mut ctx)?;
            // owner = None: завантажувач робить власну копію даних.
            let file = loader.CreateInMemoryFontFileReference(&f5, frag as *const _, size as u32, None)?;
            stream.ReleaseFileFragment(ctx);
            builder.AddFontFile(&file)?;
        }
        let set = builder.CreateFontSet()?;
        f5.CreateFontCollectionFromFontSet(&set)
    };
    let latin = build(FONT_LATIN)?;
    let cyr = build(FONT_CYR)?;

    let fb = f5.CreateFontFallbackBuilder()?;
    let ranges = [
        DWRITE_UNICODE_RANGE { first: 0x0400, last: 0x052F },
        DWRITE_UNICODE_RANGE { first: 0x1C80, last: 0x1C8F },
        DWRITE_UNICODE_RANGE { first: 0x2DE0, last: 0x2DFF },
        DWRITE_UNICODE_RANGE { first: 0xA640, last: 0xA69F },
        DWRITE_UNICODE_RANGE { first: 0x2116, last: 0x2116 },
    ];
    let cyr_base: IDWriteFontCollection = cyr.cast()?;
    for fam in [w!("Nunito"), w!("Podkova")] {
        fb.AddMapping(&ranges, &[fam.as_ptr()], &cyr_base, PCWSTR::null(), fam, 1.0)?;
    }
    let sys = f5.GetSystemFontFallback()?;
    fb.AddMappings(&sys)?;
    let fallback = fb.CreateFontFallback()?;
    Ok((latin.cast()?, fallback))
}

/// Бітмапа 32 bpp у пам'яті + Direct2D-ціль, прив'язана до неї.
pub struct Canvas {
    pub dc: HDC,
    bmp: HBITMAP,
    old: HGDIOBJ,
    pub bits: *mut u8,
    pub w: i32,
    pub h: i32,
    pub rt: ID2D1DCRenderTarget,
}

impl Canvas {
    pub fn new(gfx: &Gfx, w: i32, h: i32, dpi: f32) -> Result<Canvas> {
        unsafe {
            let screen = GetDC(None);
            let dc = CreateCompatibleDC(screen);
            ReleaseDC(None, screen);
            let bi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h, // зверху вниз
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
            let bmp = CreateDIBSection(dc, &bi, DIB_RGB_COLORS, &mut bits, None, 0)?;
            let old = SelectObject(dc, bmp);
            let props = D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: dpi,
                dpiY: dpi,
                usage: D2D1_RENDER_TARGET_USAGE_NONE,
                minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
            };
            let rt = gfx.d2d.CreateDCRenderTarget(&props)?;
            rt.BindDC(dc, &RECT { left: 0, top: 0, right: w, bottom: h })?;
            rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            Ok(Canvas { dc, bmp, old, bits: bits as *mut u8, w, h, rt })
        }
    }

    /// Пікселі з неперемноженою альфою (для іконок).
    pub fn straight_alpha_pixels(&self) -> Vec<u8> {
        let n = (self.w * self.h * 4) as usize;
        let src = unsafe { std::slice::from_raw_parts(self.bits, n) };
        let mut out = src.to_vec();
        for px in out.chunks_exact_mut(4) {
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

impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = DeleteObject(self.bmp);
            let _ = DeleteDC(self.dc);
        }
    }
}

pub fn brush(rt: &ID2D1DCRenderTarget, hex: u32) -> Result<ID2D1SolidColorBrush> {
    unsafe { rt.CreateSolidColorBrush(&rgb(hex), None) }
}

pub fn rect(l: f32, t: f32, r: f32, b: f32) -> D2D_RECT_F {
    D2D_RECT_F { left: l, top: t, right: r, bottom: b }
}

pub fn fill_round(rt: &ID2D1DCRenderTarget, r: D2D_RECT_F, radius: f32, hex: u32) -> Result<()> {
    unsafe {
        let b = brush(rt, hex)?;
        rt.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r, radiusX: radius, radiusY: radius }, &b);
    }
    Ok(())
}

fn fill_ellipse(rt: &ID2D1DCRenderTarget, cx: f32, cy: f32, rx: f32, ry: f32, hex: u32) -> Result<()> {
    unsafe {
        let b = brush(rt, hex)?;
        rt.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx, y: cy }, radiusX: rx, radiusY: ry }, &b);
    }
    Ok(())
}

fn fill_path(gfx: &Gfx, rt: &ID2D1DCRenderTarget, d: &str, hex: u32) -> Result<()> {
    unsafe {
        let g = gfx.geometry(d, true)?;
        rt.FillGeometry(&g, &brush(rt, hex)?, None);
    }
    Ok(())
}

fn stroke_path(gfx: &Gfx, rt: &ID2D1DCRenderTarget, d: &str, hex: u32, width: f32) -> Result<()> {
    unsafe {
        let g = gfx.geometry(d, false)?;
        rt.DrawGeometry(&g, &brush(rt, hex)?, width, gfx.round_stroke());
    }
    Ok(())
}

pub fn matrix(scale: f32, dx: f32, dy: f32) -> Matrix3x2 {
    Matrix3x2 { M11: scale, M12: 0.0, M21: 0.0, M22: scale, M31: dx, M32: dy }
}

/// Кіт на подушці з дизайну (полотно 76×64). `base` — перетворення полотна.
pub fn draw_cat(gfx: &Gfx, rt: &ID2D1DCRenderTarget, base: Matrix3x2, awake: bool) -> Result<()> {
    unsafe {
        rt.SetTransform(&base);
        fill_ellipse(rt, 38.0, 50.0, 34.0, 13.0, 0x2F6F78)?;
        fill_ellipse(rt, 38.0, 47.0, 30.0, 10.0, 0x418C95)?;
        // translate(38 46) scale(.68) усередині полотна
        let inner = mul(matrix(0.68, 38.0, 46.0), base);
        rt.SetTransform(&inner);
        if awake {
            stroke_path(gfx, rt, "M20 2Q42 -2 36 -24", 0x9A93A6, 8.0)?;
            fill_path(gfx, rt, "M-18 4Q-20 -30 -4 -38H6Q22 -28 20 4z", 0x7A7386)?;
            fill_path(gfx, rt, "M-17 -48L-16 -66L-5 -57H7L18 -66L19 -48Q18 -32 1 -32Q-16 -32 -17 -48z", 0x8D8699)?;
            fill_ellipse(rt, -6.0, -47.0, 3.5, 4.5, 0xFFD36B)?;
            fill_ellipse(rt, 9.0, -47.0, 3.5, 4.5, 0xFFD36B)?;
            stroke_path(gfx, rt, "M-6 -50v6M9 -50v6", 0x231F28, 2.0)?;
        } else {
            fill_path(gfx, rt, "M-34 -4Q-36 -32 0 -33Q36 -32 35 -6Q30 8 0 8Q-30 8 -34 -4z", 0x7A7386)?;
            stroke_path(gfx, rt, "M30 -8Q38 10 8 9Q-10 9 -14 2", 0x9A93A6, 9.0)?;
            fill_path(gfx, rt, "M-33 -22L-31 -34L-21 -27L-13 -34L-9 -21Q-7 -4 -21 -3Q-36 -4 -33 -22z", 0x8D8699)?;
            stroke_path(gfx, rt, "M-28 -15q3 3 6 0M-19 -15q3 3 6 0", 0x231F28, 2.2)?;
        }
        rt.SetTransform(&base);
    }
    Ok(())
}

/// a, потім b (як у SVG: зовнішнє перетворення застосовується після внутрішнього).
pub fn mul(a: Matrix3x2, b: Matrix3x2) -> Matrix3x2 {
    Matrix3x2 {
        M11: a.M11 * b.M11 + a.M12 * b.M21,
        M12: a.M11 * b.M12 + a.M12 * b.M22,
        M21: a.M21 * b.M11 + a.M22 * b.M21,
        M22: a.M21 * b.M12 + a.M22 * b.M22,
        M31: a.M31 * b.M11 + a.M32 * b.M21 + b.M31,
        M32: a.M31 * b.M12 + a.M32 * b.M22 + b.M32,
    }
}

pub fn fill_svg(gfx: &Gfx, rt: &ID2D1DCRenderTarget, d: &str, hex: u32) -> Result<()> {
    fill_path(gfx, rt, d, hex)
}

pub fn draw_text(
    rt: &ID2D1DCRenderTarget,
    fmt: &IDWriteTextFormat,
    text: &str,
    r: D2D_RECT_F,
    hex: u32,
) -> Result<()> {
    let w: Vec<u16> = text.encode_utf16().collect();
    unsafe {
        rt.DrawText(&w, fmt, &r, &brush(rt, hex)?, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
    }
    Ok(())
}
