//! Direct2D drawing surface. Exists only while the panel is open.

use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::core::{Result, w};
use windows_numerics::Vector2;

pub type Color = D2D1_COLOR_F;

pub fn rgb(hex: u32, a: f32) -> Color {
    let c = |shift: u32| (hex >> shift & 0xff) as f32 / 255.0;
    Color { r: c(16), g: c(8), b: c(0), a }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { x, y, w, h }
    }
    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
    pub fn inset(&self, d: f32) -> Rect {
        Rect::new(self.x + d, self.y + d, self.w - 2.0 * d, self.h - 2.0 * d)
    }
    fn raw(&self) -> D2D_RECT_F {
        D2D_RECT_F { left: self.x, top: self.y, right: self.x + self.w, bottom: self.y + self.h }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Align {
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy)]
pub enum Font {
    Text,
    Strong,
    Icon,
}

pub struct Canvas {
    factory: ID2D1Factory,
    write: IDWriteFactory,
    target: ID2D1HwndRenderTarget,
    brush: ID2D1SolidColorBrush,
    round: ID2D1StrokeStyle,
}

impl Canvas {
    pub fn new(hwnd: HWND, width: u32, height: u32, dpi: f32) -> Result<Canvas> {
        unsafe {
            let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let write: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            // Software rendering: this panel is tiny, and loading the GPU driver into
            // the process would cost far more memory than the whole app.
            let properties = D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: dpi,
                dpiY: dpi,
                ..Default::default()
            };
            let window = D2D1_HWND_RENDER_TARGET_PROPERTIES {
                hwnd,
                pixelSize: D2D_SIZE_U { width, height },
                presentOptions: D2D1_PRESENT_OPTIONS_NONE,
            };
            let target = factory.CreateHwndRenderTarget(&properties, &window)?;
            // ClearType needs an opaque background.
            target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let brush = target.CreateSolidColorBrush(&rgb(0, 1.0), None)?;
            let style = D2D1_STROKE_STYLE_PROPERTIES {
                startCap: D2D1_CAP_STYLE_ROUND,
                endCap: D2D1_CAP_STYLE_ROUND,
                ..Default::default()
            };
            let round = factory.CreateStrokeStyle(&style, None)?;
            Ok(Canvas { factory, write, target, brush, round })
        }
    }

    pub fn resize(&self, width: u32, height: u32) {
        unsafe { _ = self.target.Resize(&D2D_SIZE_U { width, height }) };
    }

    pub fn begin(&self, background: Color) {
        let c = background;
        let premultiplied = Color { r: c.r * c.a, g: c.g * c.a, b: c.b * c.a, a: c.a };
        unsafe {
            self.target.BeginDraw();
            self.target.Clear(Some(&premultiplied));
        }
    }

    /// Fails when the surface is lost and must be recreated.
    pub fn end(&self) -> Result<()> {
        unsafe { self.target.EndDraw(None, None) }
    }

    pub fn clip(&self, r: Rect) {
        unsafe { self.target.PushAxisAlignedClip(&r.raw(), D2D1_ANTIALIAS_MODE_ALIASED) };
    }

    pub fn unclip(&self) {
        unsafe { self.target.PopAxisAlignedClip() };
    }

    fn paint(&self, c: Color) -> &ID2D1SolidColorBrush {
        unsafe { self.brush.SetColor(&c) };
        &self.brush
    }

    pub fn fill(&self, r: Rect, radius: f32, c: Color) {
        let shape = D2D1_ROUNDED_RECT { rect: r.raw(), radiusX: radius, radiusY: radius };
        unsafe { self.target.FillRoundedRectangle(&shape, self.paint(c)) };
    }

    pub fn stroke(&self, r: Rect, radius: f32, c: Color, width: f32) {
        let shape = D2D1_ROUNDED_RECT { rect: r.raw(), radiusX: radius, radiusY: radius };
        unsafe { self.target.DrawRoundedRectangle(&shape, self.paint(c), width, None) };
    }

    /// Clockwise arc from the top; `turn` is the fraction of the circle covered.
    pub fn arc(&self, cx: f32, cy: f32, radius: f32, turn: f32, c: Color, width: f32) {
        if turn <= 0.0 {
            return;
        }
        if turn >= 0.999 {
            let circle = D2D1_ELLIPSE { point: Vector2 { x: cx, y: cy }, radiusX: radius, radiusY: radius };
            unsafe { self.target.DrawEllipse(&circle, self.paint(c), width, None) };
            return;
        }
        let angle = turn * std::f32::consts::TAU;
        let segment = D2D1_ARC_SEGMENT {
            point: Vector2 { x: cx + radius * angle.sin(), y: cy - radius * angle.cos() },
            size: D2D_SIZE_F { width: radius, height: radius },
            rotationAngle: 0.0,
            sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
            arcSize: if turn > 0.5 { D2D1_ARC_SIZE_LARGE } else { D2D1_ARC_SIZE_SMALL },
        };
        let draw = || -> Result<()> {
            unsafe {
                let path = self.factory.CreatePathGeometry()?;
                let sink = path.Open()?;
                sink.BeginFigure(Vector2 { x: cx, y: cy - radius }, D2D1_FIGURE_BEGIN_HOLLOW);
                sink.AddArc(&segment);
                sink.EndFigure(D2D1_FIGURE_END_OPEN);
                sink.Close()?;
                self.target.DrawGeometry(&path, self.paint(c), width, &self.round);
            }
            Ok(())
        };
        _ = draw();
    }

    fn layout(&self, text: &str, r: Rect, size: f32, font: Font, align: Align) -> Result<IDWriteTextLayout> {
        let (family, weight) = match font {
            Font::Text => (w!("Segoe UI Variable Text"), DWRITE_FONT_WEIGHT_NORMAL),
            Font::Strong => (w!("Segoe UI Variable Display"), DWRITE_FONT_WEIGHT_SEMI_BOLD),
            Font::Icon => (w!("Segoe Fluent Icons"), DWRITE_FONT_WEIGHT_NORMAL),
        };
        let units: Vec<u16> = text.encode_utf16().collect();
        unsafe {
            let format = self.write.CreateTextFormat(
                family, None, weight, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size, w!("en-us"),
            )?;
            format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            format.SetTextAlignment(match align {
                Align::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
                Align::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
                Align::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
            })?;
            let trimming = DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, ..Default::default() };
            let ellipsis = self.write.CreateEllipsisTrimmingSign(&format)?;
            format.SetTrimming(&trimming, &ellipsis)?;
            self.write.CreateTextLayout(&units, &format, r.w, r.h)
        }
    }

    pub fn text(&self, text: &str, r: Rect, size: f32, font: Font, align: Align, c: Color) {
        if let Ok(layout) = self.layout(text, r, size, font, align) {
            let origin = Vector2 { x: r.x, y: r.y };
            unsafe { self.target.DrawTextLayout(origin, &layout, self.paint(c), D2D1_DRAW_TEXT_OPTIONS_NONE) };
        }
    }

    pub fn text_width(&self, text: &str, size: f32, font: Font) -> f32 {
        let mut m = DWRITE_TEXT_METRICS::default();
        if let Ok(layout) = self.layout(text, Rect::new(0.0, 0.0, 4000.0, 100.0), size, font, Align::Left) {
            unsafe { _ = layout.GetMetrics(&mut m) };
        }
        m.widthIncludingTrailingWhitespace
    }
}
