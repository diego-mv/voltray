//! Direct2D drawing surface. Exists only while something is on screen.

use super::icons::{self, Step};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::core::{Interface, Result, w};
use windows_numerics::{Matrix3x2, Vector2};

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
        self.pad(d, d)
    }
    pub fn pad(&self, x: f32, y: f32) -> Rect {
        Rect::new(self.x + x, self.y + y, self.w - 2.0 * x, self.h - 2.0 * y)
    }
    pub fn right(&self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
    fn raw(&self) -> D2D_RECT_F {
        D2D_RECT_F { left: self.x, top: self.y, right: self.right(), bottom: self.bottom() }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Align {
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy)]
pub enum Weight {
    Normal,
    Medium,
    Strong,
}

pub struct Canvas {
    factory: ID2D1Factory,
    write: IDWriteFactory,
    target: ID2D1RenderTarget,
    window: Option<ID2D1HwndRenderTarget>,
    brush: ID2D1SolidColorBrush,
    round: ID2D1StrokeStyle,
}

/// Software rendering: the panel is small, and loading the graphics driver into the
/// process would cost far more memory than the whole app.
fn properties(dpi: f32) -> D2D1_RENDER_TARGET_PROPERTIES {
    D2D1_RENDER_TARGET_PROPERTIES {
        r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
        pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
        dpiX: dpi,
        dpiY: dpi,
        ..Default::default()
    }
}

impl Canvas {
    pub fn new(hwnd: HWND, width: u32, height: u32, dpi: f32) -> Result<Canvas> {
        unsafe {
            let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let window = D2D1_HWND_RENDER_TARGET_PROPERTIES {
                hwnd,
                pixelSize: D2D_SIZE_U { width, height },
                presentOptions: D2D1_PRESENT_OPTIONS_NONE,
            };
            let window = factory.CreateHwndRenderTarget(&properties(dpi), &window)?;
            let mut canvas = Canvas::on(factory, window.cast()?)?;
            canvas.window = Some(window);
            Ok(canvas)
        }
    }

    /// Draws into a device context, for rendering without a window.
    #[cfg(debug_assertions)]
    pub fn offscreen(dc: windows::Win32::Graphics::Gdi::HDC, width: i32, height: i32, dpi: f32) -> Result<Canvas> {
        unsafe {
            let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let target = factory.CreateDCRenderTarget(&properties(dpi))?;
            let area = windows::Win32::Foundation::RECT { left: 0, top: 0, right: width, bottom: height };
            target.BindDC(dc, &area)?;
            Canvas::on(factory, target.cast()?)
        }
    }

    unsafe fn on(factory: ID2D1Factory, target: ID2D1RenderTarget) -> Result<Canvas> {
        unsafe {
            let write: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            // ClearType needs an opaque background.
            target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let brush = target.CreateSolidColorBrush(&rgb(0, 1.0), None)?;
            let style = D2D1_STROKE_STYLE_PROPERTIES {
                startCap: D2D1_CAP_STYLE_ROUND,
                endCap: D2D1_CAP_STYLE_ROUND,
                lineJoin: D2D1_LINE_JOIN_ROUND,
                ..Default::default()
            };
            let round = factory.CreateStrokeStyle(&style, None)?;
            Ok(Canvas { factory, write, target, window: None, brush, round })
        }
    }

    pub fn resize(&self, width: u32, height: u32) {
        if let Some(window) = &self.window {
            unsafe { _ = window.Resize(&D2D_SIZE_U { width, height }) };
        }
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

    fn geometry(&self, steps: &[Step]) -> Result<ID2D1PathGeometry> {
        unsafe {
            let path = self.factory.CreatePathGeometry()?;
            let sink = path.Open()?;
            let mut open = false;
            for step in steps {
                match *step {
                    Step::Move(x, y) => {
                        if open {
                            sink.EndFigure(D2D1_FIGURE_END_OPEN);
                        }
                        sink.BeginFigure(Vector2 { x, y }, D2D1_FIGURE_BEGIN_FILLED);
                        open = true;
                    }
                    Step::Line(x, y) => sink.AddLine(Vector2 { x, y }),
                    Step::Arc { radius, large, clockwise, x, y } => sink.AddArc(&D2D1_ARC_SEGMENT {
                        point: Vector2 { x, y },
                        size: D2D_SIZE_F { width: radius, height: radius },
                        rotationAngle: 0.0,
                        sweepDirection: if clockwise {
                            D2D1_SWEEP_DIRECTION_CLOCKWISE
                        } else {
                            D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE
                        },
                        arcSize: if large { D2D1_ARC_SIZE_LARGE } else { D2D1_ARC_SIZE_SMALL },
                    }),
                    Step::Close => {
                        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                        open = false;
                    }
                }
            }
            if open {
                sink.EndFigure(D2D1_FIGURE_END_OPEN);
            }
            sink.Close()?;
            Ok(path)
        }
    }

    /// Draws a 24-grid icon in a square of `size`. A `stroke` of 0 fills it instead.
    pub fn icon(&self, data: &str, x: f32, y: f32, size: f32, c: Color, stroke: f32) {
        let Ok(path) = self.geometry(&icons::parse(data)) else { return };
        let k = size / 24.0;
        unsafe {
            self.target.SetTransform(&Matrix3x2 { m11: k, m12: 0.0, m21: 0.0, m22: k, m31: x, m32: y });
            if stroke == 0.0 {
                self.target.FillGeometry(&path, self.paint(c), None);
            } else {
                self.target.DrawGeometry(&path, self.paint(c), stroke, &self.round);
            }
            self.target.SetTransform(&Matrix3x2::identity());
        }
    }

    /// Draws a square of premultiplied BGRA pixels.
    pub fn image(&self, pixels: &[u8], side: u32, r: Rect) {
        let format = D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED };
        let properties = D2D1_BITMAP_PROPERTIES { pixelFormat: format, dpiX: 96.0, dpiY: 96.0 };
        if pixels.len() != (side * side * 4) as usize {
            return;
        }
        unsafe {
            let size = D2D_SIZE_U { width: side, height: side };
            if let Ok(bitmap) = self.target.CreateBitmap(size, Some(pixels.as_ptr() as _), side * 4, &properties) {
                self.target.DrawBitmap(&bitmap, Some(&r.raw()), 1.0, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None);
            }
        }
    }

    pub fn polyline(&self, points: &[(f32, f32)], c: Color, width: f32) {
        let steps: Vec<Step> = points
            .iter()
            .enumerate()
            .map(|(i, &(x, y))| if i == 0 { Step::Move(x, y) } else { Step::Line(x, y) })
            .collect();
        if steps.len() > 1
            && let Ok(path) = self.geometry(&steps)
        {
            unsafe { self.target.DrawGeometry(&path, self.paint(c), width, &self.round) };
        }
    }

    fn layout(&self, text: &str, r: Rect, size: f32, weight: Weight, align: Align, wrap: bool) -> Result<IDWriteTextLayout> {
        let weight = match weight {
            Weight::Normal => DWRITE_FONT_WEIGHT_NORMAL,
            Weight::Medium => DWRITE_FONT_WEIGHT_MEDIUM,
            Weight::Strong => DWRITE_FONT_WEIGHT_SEMI_BOLD,
        };
        let units: Vec<u16> = text.encode_utf16().collect();
        unsafe {
            let format = self.write.CreateTextFormat(
                w!("Segoe UI Variable Text"), None, weight, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size, w!("en-us"),
            )?;
            if !wrap {
                format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            }
            format.SetTextAlignment(match align {
                Align::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
                Align::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
                Align::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
            })?;
            let trimming = DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, ..Default::default() };
            let ellipsis = self.write.CreateEllipsisTrimmingSign(&format)?;
            format.SetTrimming(&trimming, &ellipsis)?;
            self.write.CreateTextLayout(&units, &format, r.w.max(0.0), r.h)
        }
    }

    fn draw(&self, layout: Result<IDWriteTextLayout>, r: Rect, c: Color) -> DWRITE_TEXT_METRICS {
        let mut m = DWRITE_TEXT_METRICS::default();
        if let Ok(layout) = layout {
            unsafe {
                self.target.DrawTextLayout(Vector2 { x: r.x, y: r.y }, &layout, self.paint(c), D2D1_DRAW_TEXT_OPTIONS_CLIP);
                _ = layout.GetMetrics(&mut m);
            }
        }
        m
    }

    /// One line, centered vertically in `r` and cut with an ellipsis if it does not fit.
    pub fn text(&self, text: &str, r: Rect, size: f32, weight: Weight, align: Align, c: Color) {
        self.draw(self.layout(text, r, size, weight, align, false), r, c);
    }

    /// Wrapped text from the top of `r`. Returns the height used.
    pub fn paragraph(&self, text: &str, r: Rect, size: f32, weight: Weight, c: Color) -> f32 {
        self.draw(self.layout(text, r, size, weight, Align::Left, true), r, c).height
    }

    pub fn width(&self, text: &str, size: f32, weight: Weight) -> f32 {
        let mut m = DWRITE_TEXT_METRICS::default();
        if let Ok(layout) = self.layout(text, Rect::new(0.0, 0.0, 4000.0, 100.0), size, weight, Align::Left, false) {
            unsafe { _ = layout.GetMetrics(&mut m) };
        }
        m.widthIncludingTrailingWhitespace
    }
}
