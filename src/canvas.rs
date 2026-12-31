//! Direct2D and DirectWrite, reduced to what the settings window draws. Lengths are in window units.
use crate::controls::R;
use crate::pair::Img;
use crate::win;
use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;
use std::mem::ManuallyDrop;
use windows::core::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows_numerics::{Matrix3x2, Vector2};

pub type Color = D2D1_COLOR_F;

pub const fn color(rgb: u32, a: f32) -> Color {
    Color { r: (rgb >> 16 & 255) as f32 / 255.0, g: (rgb >> 8 & 255) as f32 / 255.0, b: (rgb & 255) as f32 / 255.0, a }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Font {
    Body,
    Strong,
    Small,
    Title,
    Icon,
    /// The clock on the pictured lock screen, and the one on its taskbar.
    Clock,
    Tiny,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Align {
    Left,
    Middle,
    Right,
}

pub struct Canvas {
    dc: ID2D1DeviceContext,
    write: IDWriteFactory,
    brush: ID2D1SolidColorBrush,
    fonts: RefCell<HashMap<Font, IDWriteTextFormat>>,
    /// Text and icon fonts: Windows 11's if there, else Windows 10's.
    names: [PCWSTR; 2],
    pub scale: f32,
}

fn rect(r: R) -> D2D_RECT_F {
    D2D_RECT_F { left: r.x, top: r.y, right: r.right(), bottom: r.bottom() }
}

fn round(r: R, radius: f32) -> D2D1_ROUNDED_RECT {
    D2D1_ROUNDED_RECT { rect: rect(r), radiusX: radius, radiusY: radius }
}

const PIXELS: D2D1_PIXEL_FORMAT = D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED };

// Both DLLs are loaded by hand. Linked normally they would also load into the resident Segue, which never needs them.
type MakeD2d = unsafe extern "system" fn(D2D1_FACTORY_TYPE, *const GUID, *const D2D1_FACTORY_OPTIONS, *mut *mut c_void) -> HRESULT;
type MakeWrite = unsafe extern "system" fn(DWRITE_FACTORY_TYPE, *const GUID, *mut *mut c_void) -> HRESULT;

impl Canvas {
    pub fn new(dev: &ID3D11Device) -> Result<Self> {
        unsafe {
            let mut p = std::ptr::null_mut();
            win::system_fn::<MakeD2d>(w!("d2d1.dll"), s!("D2D1CreateFactory"))?(D2D1_FACTORY_TYPE_SINGLE_THREADED, &ID2D1Factory1::IID, std::ptr::null(), &mut p).ok()?;
            let d2d = ID2D1Factory1::from_raw(p);
            win::system_fn::<MakeWrite>(w!("dwrite.dll"), s!("DWriteCreateFactory"))?(DWRITE_FACTORY_TYPE_SHARED, &IDWriteFactory::IID, &mut p).ok()?;
            let write = IDWriteFactory::from_raw(p);
            let dc = d2d.CreateDevice(&dev.cast::<IDXGIDevice>()?)?.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            dc.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE); // the background shows through
            let brush = dc.CreateSolidColorBrush(&color(0, 1.0), None)?;
            let mut all = None;
            write.GetSystemFontCollection(&mut all, false)?;
            let has = |n: PCWSTR| {
                let (mut i, mut yes) = (0, BOOL(0));
                all.as_ref().is_some_and(|a| a.FindFamilyName(n, &mut i, &mut yes).is_ok()) && yes.as_bool()
            };
            let first = |a: PCWSTR, b: PCWSTR| if has(a) { a } else { b };
            let names = [first(w!("Segoe UI Variable Text"), w!("Segoe UI")), first(w!("Segoe Fluent Icons"), w!("Segoe MDL2 Assets"))];
            Ok(Self { dc, write, brush, fonts: Default::default(), names, scale: 1.0 })
        }
    }

    /// A Direct3D texture as something to draw into (`target`) or from.
    pub fn bitmap(&self, t: &ID3D11Texture2D, target: bool) -> Result<ID2D1Bitmap1> {
        let p = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: PIXELS,
            dpiX: 96.0,
            dpiY: 96.0,
            bitmapOptions: if target { D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW } else { D2D1_BITMAP_OPTIONS_NONE },
            colorContext: ManuallyDrop::new(None),
        };
        unsafe { self.dc.CreateBitmapFromDxgiSurface(&t.cast::<IDXGISurface>()?, Some(&p)) }
    }

    /// The same from pixels.
    pub fn image(&self, i: &Img) -> Result<ID2D1Bitmap1> {
        let p = D2D1_BITMAP_PROPERTIES1 { pixelFormat: PIXELS, dpiX: 96.0, dpiY: 96.0, bitmapOptions: D2D1_BITMAP_OPTIONS_NONE, colorContext: ManuallyDrop::new(None) };
        unsafe { self.dc.CreateBitmap(D2D_SIZE_U { width: i.w, height: i.h }, Some(i.px.as_ptr() as _), i.w * 4, &p) }
    }

    pub fn begin(&self, target: &ID2D1Bitmap1, back: Color) {
        unsafe {
            self.dc.SetTarget(target);
            self.dc.BeginDraw();
            self.dc.SetTransform(&Matrix3x2 { M11: self.scale, M12: 0.0, M21: 0.0, M22: self.scale, M31: 0.0, M32: 0.0 });
            self.dc.Clear(Some(&back));
        }
    }

    pub fn end(&self) -> Result<()> {
        unsafe {
            let r = self.dc.EndDraw(None, None);
            self.dc.SetTarget(None);
            r
        }
    }

    fn paint(&self, c: Color) -> &ID2D1SolidColorBrush {
        unsafe { self.brush.SetColor(&c) };
        &self.brush
    }

    pub fn fill(&self, r: R, radius: f32, c: Color) {
        unsafe { self.dc.FillRoundedRectangle(&round(r, radius), self.paint(c)) };
    }

    /// The line lies inside `r`.
    pub fn frame(&self, r: R, radius: f32, width: f32, c: Color) {
        unsafe { self.dc.DrawRoundedRectangle(&round(r.inset(width / 2.0), radius), self.paint(c), width, None) };
    }

    pub fn line(&self, a: (f32, f32), b: (f32, f32), width: f32, c: Color) {
        unsafe { self.dc.DrawLine(Vector2 { X: a.0, Y: a.1 }, Vector2 { X: b.0, Y: b.1 }, self.paint(c), width, None) };
    }

    pub fn dot(&self, x: f32, y: f32, radius: f32, c: Color) {
        let e = D2D1_ELLIPSE { point: Vector2 { X: x, Y: y }, radiusX: radius, radiusY: radius };
        unsafe { self.dc.FillEllipse(&e, self.paint(c)) };
    }

    pub fn ring(&self, x: f32, y: f32, radius: f32, width: f32, c: Color) {
        let e = D2D1_ELLIPSE { point: Vector2 { X: x, Y: y }, radiusX: radius, radiusY: radius };
        unsafe { self.dc.DrawEllipse(&e, self.paint(c), width, None) };
    }

    /// Soft shadow under something that floats.
    pub fn shadow(&self, r: R, radius: f32, strength: f32) {
        for i in 0..10 {
            let d = 10.0 - i as f32;
            let g = r.inset(-d);
            self.fill(R::new(g.x, g.y + 4.0, g.w, g.h), radius + d, color(0, strength * 0.02));
        }
    }

    pub fn picture(&self, b: &ID2D1Bitmap1, r: R, radius: f32) -> Result<()> {
        self.part(b, r, r, radius)
    }

    /// As much of a picture stretched over `all` as lies in `r`.
    pub fn part(&self, b: &ID2D1Bitmap1, all: R, r: R, radius: f32) -> Result<()> {
        self.veil(b, all, r, radius, 1.0)
    }

    /// The same, `alpha` solid.
    pub fn veil(&self, b: &ID2D1Bitmap1, all: R, r: R, radius: f32, alpha: f32) -> Result<()> {
        unsafe {
            let n = b.GetSize();
            let p = D2D1_BITMAP_BRUSH_PROPERTIES1 { extendModeX: D2D1_EXTEND_MODE_CLAMP, extendModeY: D2D1_EXTEND_MODE_CLAMP, interpolationMode: if all.w * self.scale < n.width * 0.7 { D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC } else { D2D1_INTERPOLATION_MODE_LINEAR } };
            let brush = self.dc.CreateBitmapBrush(b, Some(&p), None)?;
            brush.SetOpacity(alpha);
            brush.SetTransform(&Matrix3x2 { M11: all.w / n.width, M12: 0.0, M21: 0.0, M22: all.h / n.height, M31: all.x, M32: all.y });
            self.dc.FillRoundedRectangle(&round(r, radius), &brush);
        }
        Ok(())
    }

    /// Evenly spaced colours, left to right or top to bottom.
    pub fn blend(&self, r: R, radius: f32, colors: &[Color], down: bool) -> Result<()> {
        let last = (colors.len() - 1).max(1) as f32;
        let stops: Vec<_> = colors.iter().enumerate().map(|(i, c)| D2D1_GRADIENT_STOP { position: i as f32 / last, color: *c }).collect();
        let p = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
            startPoint: Vector2 { X: r.x, Y: r.y },
            endPoint: if down { Vector2 { X: r.x, Y: r.bottom() } } else { Vector2 { X: r.right(), Y: r.y } },
        };
        unsafe {
            let g = self.dc.cast::<ID2D1RenderTarget>()?.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)?;
            let brush = self.dc.CreateLinearGradientBrush(&p, None, &g)?;
            self.dc.FillRoundedRectangle(&round(r, radius), &brush);
        }
        Ok(())
    }

    pub fn clip(&self, r: Option<R>) {
        unsafe {
            match r {
                Some(r) => self.dc.PushAxisAlignedClip(&rect(r), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE),
                None => self.dc.PopAxisAlignedClip(),
            }
        }
    }

    fn font(&self, f: Font) -> Result<IDWriteTextFormat> {
        if let Some(t) = self.fonts.borrow().get(&f) {
            return Ok(t.clone());
        }
        let (size, bold, icon) = match f {
            Font::Body => (14.0, false, false),
            Font::Strong => (14.0, true, false),
            Font::Small => (12.0, false, false),
            Font::Title => (20.0, true, false),
            Font::Icon => (14.0, false, true),
            Font::Clock => (58.0, true, false),
            Font::Tiny => (8.5, false, false),
        };
        unsafe {
            let weight = if bold { DWRITE_FONT_WEIGHT_SEMI_BOLD } else { DWRITE_FONT_WEIGHT_NORMAL };
            let t = self.write.CreateTextFormat(self.names[icon as usize], None, weight, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size, w!(""))?;
            t.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            t.SetTrimming(&DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, ..Default::default() }, &self.write.CreateEllipsisTrimmingSign(&t)?)?;
            self.fonts.borrow_mut().insert(f, t.clone());
            Ok(t)
        }
    }

    /// Centred top to bottom. `wrap`: more than one line if needed.
    pub fn text(&self, s: &str, r: R, f: Font, align: Align, wrap: bool, c: Color) -> Result<()> {
        let t = self.font(f)?;
        let s: Vec<u16> = s.encode_utf16().collect();
        unsafe {
            t.SetTextAlignment(match align {
                Align::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
                Align::Middle => DWRITE_TEXT_ALIGNMENT_CENTER,
                Align::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
            })?;
            t.SetWordWrapping(if wrap { DWRITE_WORD_WRAPPING_WRAP } else { DWRITE_WORD_WRAPPING_NO_WRAP })?;
            self.dc.cast::<ID2D1RenderTarget>()?.DrawText(&s, &t, &rect(r), self.paint(c), D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
        }
        Ok(())
    }

    fn layout(&self, s: &str, f: Font) -> Result<IDWriteTextLayout> {
        let t = self.font(f)?;
        let s: Vec<u16> = s.encode_utf16().collect();
        unsafe {
            t.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING)?;
            t.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            self.write.CreateTextLayout(&s, &t, 1e4, 100.0)
        }
    }

    /// Width of `s`, trailing spaces included.
    pub fn width(&self, s: &str, f: Font) -> f32 {
        let mut m = DWRITE_TEXT_METRICS::default();
        self.layout(s, f).and_then(|l| unsafe { l.GetMetrics(&mut m) }).map_or(0.0, |_| m.widthIncludingTrailingWhitespace)
    }

    /// Characters of `s` left of `x`, to the nearest gap.
    pub fn char_at(&self, s: &str, f: Font, x: f32) -> usize {
        let n = s.chars().count();
        (0..=n).min_by(|a, b| {
            let d = |i: usize| (self.width(&s.chars().take(i).collect::<String>(), f) - x).abs();
            d(*a).total_cmp(&d(*b))
        })
        .unwrap_or(n)
    }
}
