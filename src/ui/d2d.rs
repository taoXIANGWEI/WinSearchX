use crate::native::icons::BgraIcon;
use crate::skins::Rgba;
use std::collections::HashMap;
use std::ffi::c_void;
use windows::core::{Result, HSTRING};
use windows::Foundation::Numerics::Matrix3x2;
use windows::Win32::Foundation::{COLORREF, HWND, POINT, RECT, SIZE};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_GRADIENT_STOP, D2D1_PIXEL_FORMAT,
    D2D_POINT_2F, D2D_RECT_F, D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Bitmap, ID2D1DCRenderTarget, ID2D1Factory, ID2D1LinearGradientBrush,
    ID2D1RadialGradientBrush, ID2D1SolidColorBrush, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, D2D1_BITMAP_PROPERTIES, D2D1_DRAW_TEXT_OPTIONS_CLIP,
    D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT, D2D1_ELLIPSE, D2D1_EXTEND_MODE_CLAMP,
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_FEATURE_LEVEL_DEFAULT, D2D1_GAMMA_2_2,
    D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES, D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES,
    D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_SOFTWARE,
    D2D1_RENDER_TARGET_USAGE_NONE, D2D1_ROUNDED_RECT, D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, IDWriteTextLayout,
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT, DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_WEIGHT_MEDIUM,
    DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_MEASURING_MODE_NATURAL,
    DWRITE_PARAGRAPH_ALIGNMENT, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_PARAGRAPH_ALIGNMENT_NEAR,
    DWRITE_TEXT_ALIGNMENT, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING,
    DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_TEXT_METRICS, DWRITE_TEXT_RANGE, DWRITE_TRIMMING,
    DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_WORD_WRAPPING_NO_WRAP,
    DWRITE_WORD_WRAPPING_WRAP,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, ReleaseDC, SelectObject,
    AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION,
    DIB_RGB_COLORS, HBITMAP, HDC, HGDIOBJ,
};
use windows::Win32::UI::WindowsAndMessaging::{UpdateLayeredWindow, ULW_ALPHA};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextWeight {
    Normal,
    Medium,
    SemiBold,
    Bold,
}

impl TextWeight {
    fn to_dwrite(self) -> DWRITE_FONT_WEIGHT {
        match self {
            TextWeight::Normal => DWRITE_FONT_WEIGHT_NORMAL,
            TextWeight::Medium => DWRITE_FONT_WEIGHT_MEDIUM,
            TextWeight::SemiBold => DWRITE_FONT_WEIGHT_SEMI_BOLD,
            TextWeight::Bold => DWRITE_FONT_WEIGHT_BOLD,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HAlign {
    Left,
    Center,
    Right,
}

impl HAlign {
    fn to_dwrite(self) -> DWRITE_TEXT_ALIGNMENT {
        match self {
            HAlign::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
            HAlign::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
            HAlign::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VAlign {
    Top,
    Center,
}

impl VAlign {
    fn to_dwrite(self) -> DWRITE_PARAGRAPH_ALIGNMENT {
        match self {
            VAlign::Top => DWRITE_PARAGRAPH_ALIGNMENT_NEAR,
            VAlign::Center => DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct RectF {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl RectF {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn right(self) -> f32 {
        self.x + self.w
    }

    pub fn bottom(self) -> f32 {
        self.y + self.h
    }

    pub fn contains(self, px: f32, py: f32) -> bool {
        px >= self.x && px <= self.x + self.w && py >= self.y && py <= self.y + self.h
    }

    pub fn to_d2d(self) -> D2D_RECT_F {
        D2D_RECT_F {
            left: self.x,
            top: self.y,
            right: self.x + self.w,
            bottom: self.y + self.h,
        }
    }
}

#[inline]
pub fn to_d2d_color(c: Rgba) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: c.r,
        g: c.g,
        b: c.b,
        a: c.a,
    }
}

/// 零 D3D11 / 零 GPU 驱动依赖的轻量级软件 Direct2D + UpdateLayeredWindow 透明渲染表面。
/// 完全不加载 d3d11.dll / dxgi.dll / NVIDIA/AMD/Intel 驱动栈，显著降低常驻内存。
pub struct D2dSurface {
    hwnd: HWND,
    _d2d_factory: ID2D1Factory,
    rt: ID2D1DCRenderTarget,
    pub dwrite: IDWriteFactory,
    solid_brush: ID2D1SolidColorBrush,
    mem_dc: HDC,
    hbmp: HBITMAP,
    old_bmp: HGDIOBJ,
    dib_bits: *mut u8,
    bitmap_cache: HashMap<String, ID2D1Bitmap>,
    format_cache: HashMap<(u32, u8, u8, u8, bool), IDWriteTextFormat>,
    pub width_px: u32,
    pub height_px: u32,
    pub dpi: f32,
    icon_font_name: &'static str,
}

impl D2dSurface {
    pub fn new(hwnd: HWND, width_px: u32, height_px: u32, dpi_scale: f32) -> Result<Self> {
        let w = width_px.max(1);
        let h = height_px.max(1);
        let dpi = dpi_scale.max(0.5) * 96.0;

        unsafe {
            let d2d_factory: ID2D1Factory =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;

            let rt_props = D2D1_RENDER_TARGET_PROPERTIES {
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
            let rt = d2d_factory.CreateDCRenderTarget(&rt_props)?;
            // 透明分层窗口上使用灰度抗锯齿，避免 ClearType RGB 亚像素产生黑边
            rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);

            let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let solid_brush = rt.CreateSolidColorBrush(&to_d2d_color(Rgba::TRANSPARENT), None)?;

            let icon_font_name = if has_font_family(&dwrite, "Segoe Fluent Icons") {
                "Segoe Fluent Icons"
            } else {
                "Segoe MDL2 Assets"
            };

            let mut surface = Self {
                hwnd,
                _d2d_factory: d2d_factory,
                rt,
                dwrite,
                solid_brush,
                mem_dc: HDC::default(),
                hbmp: HBITMAP::default(),
                old_bmp: HGDIOBJ::default(),
                dib_bits: std::ptr::null_mut(),
                bitmap_cache: HashMap::new(),
                format_cache: HashMap::new(),
                width_px: w,
                height_px: h,
                dpi,
                icon_font_name,
            };
            surface.ensure_buffers(w, h)?;
            Ok(surface)
        }
    }

    pub fn dpi_scale(&self) -> f32 {
        self.dpi / 96.0
    }

    pub fn resize(&mut self, width_px: u32, height_px: u32, dpi_scale: f32) -> Result<()> {
        let w = width_px.max(1);
        let h = height_px.max(1);
        let dpi = dpi_scale.max(0.5) * 96.0;
        self.dpi = dpi;
        unsafe {
            self.rt.SetDpi(dpi, dpi);
        }
        if !self.mem_dc.0.is_null() && !self.hbmp.0.is_null() && w == self.width_px && h == self.height_px {
            return Ok(());
        }
        self.width_px = w;
        self.height_px = h;
        self.ensure_buffers(w, h)
    }

    /// 窗口隐藏后主动释放 DIBSection 像素缓冲与 Direct2D 临时位图缓存。
    pub fn release_buffers(&mut self) {
        self.bitmap_cache.clear();
        unsafe {
            if !self.mem_dc.0.is_null() {
                if !self.old_bmp.0.is_null() {
                    SelectObject(self.mem_dc, self.old_bmp);
                    self.old_bmp = HGDIOBJ::default();
                }
                if !self.hbmp.0.is_null() {
                    let _ = DeleteObject(self.hbmp);
                    self.hbmp = HBITMAP::default();
                }
                let _ = DeleteDC(self.mem_dc);
                self.mem_dc = HDC::default();
            }
        }
        self.dib_bits = std::ptr::null_mut();
    }

    /// 兼容旧调用点名称。
    pub fn trim(&mut self) {
        self.release_buffers();
    }

    fn ensure_buffers(&mut self, w: u32, h: u32) -> Result<()> {
        self.release_buffers();
        unsafe {
            let screen_dc = GetDC(None);
            let mem_dc = CreateCompatibleDC(screen_dc);
            let bi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w as i32,
                    biHeight: -(h as i32), // 自上而下 DIB
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits: *mut c_void = std::ptr::null_mut();
            let hbmp = CreateDIBSection(mem_dc, &bi, DIB_RGB_COLORS, &mut bits, None, 0)?;
            ReleaseDC(None, screen_dc);
            let old_bmp = SelectObject(mem_dc, hbmp);

            self.mem_dc = mem_dc;
            self.hbmp = hbmp;
            self.old_bmp = old_bmp;
            self.dib_bits = bits as *mut u8;
            self.width_px = w;
            self.height_px = h;

            let rc = RECT {
                left: 0,
                top: 0,
                right: w as i32,
                bottom: h as i32,
            };
            self.rt.BindDC(self.mem_dc, &rc)?;
            self.rt.SetDpi(self.dpi, self.dpi);
            Ok(())
        }
    }

    pub fn begin_draw(&mut self) {
        if self.mem_dc.0.is_null() || self.hbmp.0.is_null() {
            let _ = self.ensure_buffers(self.width_px.max(1), self.height_px.max(1));
        }
        unsafe {
            if !self.dib_bits.is_null() {
                let len = (self.width_px as usize) * (self.height_px as usize) * 4;
                std::ptr::write_bytes(self.dib_bits, 0, len);
            }
            self.rt.BeginDraw();
            self.rt.SetTransform(&Matrix3x2::identity());
            self.rt.Clear(Some(&D2D1_COLOR_F {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.0,
            }));
        }
    }

    pub fn end_draw(&self) -> Result<()> {
        unsafe {
            self.rt.EndDraw(None, None)?;
            if !self.hwnd.0.is_null() && !self.mem_dc.0.is_null() {
                let size = SIZE {
                    cx: self.width_px as i32,
                    cy: self.height_px as i32,
                };
                let pt_src = POINT { x: 0, y: 0 };
                let blend = BLENDFUNCTION {
                    BlendOp: AC_SRC_OVER as u8,
                    BlendFlags: 0,
                    SourceConstantAlpha: 255,
                    AlphaFormat: AC_SRC_ALPHA as u8,
                };
                let _ = UpdateLayeredWindow(
                    self.hwnd,
                    None,
                    None,
                    Some(&size),
                    self.mem_dc,
                    Some(&pt_src),
                    COLORREF(0),
                    Some(&blend),
                    ULW_ALPHA,
                );
            }
            Ok(())
        }
    }

    pub fn set_transform(&self, m: Matrix3x2) {
        unsafe {
            self.rt.SetTransform(&m);
        }
    }

    pub fn push_clip(&self, rect: RectF) {
        unsafe {
            self.rt
                .PushAxisAlignedClip(&rect.to_d2d(), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        }
    }

    pub fn pop_clip(&self) {
        unsafe {
            self.rt.PopAxisAlignedClip();
        }
    }

    pub fn fill_rect(&self, rect: RectF, color: Rgba) {
        unsafe {
            self.solid_brush.SetColor(&to_d2d_color(color));
            self.rt.FillRectangle(&rect.to_d2d(), &self.solid_brush);
        }
    }

    pub fn fill_rounded_rect(&self, rect: RectF, radius: f32, color: Rgba) {
        unsafe {
            self.solid_brush.SetColor(&to_d2d_color(color));
            let rr = D2D1_ROUNDED_RECT {
                rect: rect.to_d2d(),
                radiusX: radius,
                radiusY: radius,
            };
            self.rt.FillRoundedRectangle(&rr, &self.solid_brush);
        }
    }

    pub fn stroke_rounded_rect(&self, rect: RectF, radius: f32, width: f32, color: Rgba) {
        unsafe {
            self.solid_brush.SetColor(&to_d2d_color(color));
            let rr = D2D1_ROUNDED_RECT {
                rect: rect.to_d2d(),
                radiusX: radius,
                radiusY: radius,
            };
            self.rt
                .DrawRoundedRectangle(&rr, &self.solid_brush, width, None);
        }
    }

    pub fn fill_rounded_linear_grad(
        &self,
        rect: RectF,
        radius: f32,
        start: (f32, f32),
        end: (f32, f32),
        stops: &[(f32, Rgba)],
    ) {
        unsafe {
            let d2d_stops: Vec<D2D1_GRADIENT_STOP> = stops
                .iter()
                .map(|&(pos, c)| D2D1_GRADIENT_STOP {
                    position: pos,
                    color: to_d2d_color(c),
                })
                .collect();
            let Ok(coll) =
                self.rt
                    .CreateGradientStopCollection(&d2d_stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
            else {
                return;
            };
            let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                startPoint: D2D_POINT_2F {
                    x: start.0,
                    y: start.1,
                },
                endPoint: D2D_POINT_2F { x: end.0, y: end.1 },
            };
            let Ok(brush): Result<ID2D1LinearGradientBrush> =
                self.rt.CreateLinearGradientBrush(&props, None, &coll)
            else {
                return;
            };
            let rr = D2D1_ROUNDED_RECT {
                rect: rect.to_d2d(),
                radiusX: radius,
                radiusY: radius,
            };
            self.rt.FillRoundedRectangle(&rr, &brush);
        }
    }

    pub fn fill_radial_glow(&self, cx: f32, cy: f32, radius: f32, c0: Rgba, c1: Rgba) {
        unsafe {
            let d2d_stops = [
                D2D1_GRADIENT_STOP {
                    position: 0.0,
                    color: to_d2d_color(c0),
                },
                D2D1_GRADIENT_STOP {
                    position: 0.5,
                    color: to_d2d_color(c1),
                },
                D2D1_GRADIENT_STOP {
                    position: 1.0,
                    color: to_d2d_color(c1.with_opacity(0.0)),
                },
            ];
            let Ok(coll) =
                self.rt
                    .CreateGradientStopCollection(&d2d_stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
            else {
                return;
            };
            let props = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                center: D2D_POINT_2F { x: cx, y: cy },
                gradientOriginOffset: D2D_POINT_2F { x: 0.0, y: 0.0 },
                radiusX: radius,
                radiusY: radius,
            };
            let Ok(brush): Result<ID2D1RadialGradientBrush> =
                self.rt.CreateRadialGradientBrush(&props, None, &coll)
            else {
                return;
            };
            let ellipse = D2D1_ELLIPSE {
                point: D2D_POINT_2F { x: cx, y: cy },
                radiusX: radius,
                radiusY: radius,
            };
            self.rt.FillEllipse(&ellipse, &brush);
        }
    }

    pub fn fill_circle(&self, cx: f32, cy: f32, r: f32, color: Rgba) {
        unsafe {
            self.solid_brush.SetColor(&to_d2d_color(color));
            let ellipse = D2D1_ELLIPSE {
                point: D2D_POINT_2F { x: cx, y: cy },
                radiusX: r,
                radiusY: r,
            };
            self.rt.FillEllipse(&ellipse, &self.solid_brush);
        }
    }

    fn get_text_format(
        &mut self,
        size: f32,
        weight: TextWeight,
        halign: HAlign,
        valign: VAlign,
        wrap: bool,
    ) -> Option<IDWriteTextFormat> {
        let key = (
            (size * 10.0).round() as u32,
            weight as u8,
            halign as u8,
            valign as u8,
            wrap,
        );
        if let Some(f) = self.format_cache.get(&key) {
            return Some(f.clone());
        }
        unsafe {
            let font = HSTRING::from("Microsoft YaHei UI");
            let locale = HSTRING::from("zh-CN");
            let fmt = self
                .dwrite
                .CreateTextFormat(
                    &font,
                    None,
                    weight.to_dwrite(),
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size,
                    &locale,
                )
                .ok()?;
            let _ = fmt.SetTextAlignment(halign.to_dwrite());
            let _ = fmt.SetParagraphAlignment(valign.to_dwrite());
            let _ = fmt.SetWordWrapping(if wrap {
                DWRITE_WORD_WRAPPING_WRAP
            } else {
                DWRITE_WORD_WRAPPING_NO_WRAP
            });
            let _ = fmt.SetTrimming(
                &DWRITE_TRIMMING {
                    granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                    delimiter: 0,
                    delimiterCount: 0,
                },
                None,
            );
            self.format_cache.insert(key, fmt.clone());
            Some(fmt)
        }
    }

    fn get_icon_format(&mut self, size: f32) -> Option<IDWriteTextFormat> {
        let key = ((size * 10.0).round() as u32, 99, 1, 1, false);
        if let Some(f) = self.format_cache.get(&key) {
            return Some(f.clone());
        }
        unsafe {
            let font = HSTRING::from(self.icon_font_name);
            let locale = HSTRING::from("en-US");
            let fmt = self
                .dwrite
                .CreateTextFormat(
                    &font,
                    None,
                    DWRITE_FONT_WEIGHT_NORMAL,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size,
                    &locale,
                )
                .ok()?;
            let _ = fmt.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER);
            let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
            let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
            self.format_cache.insert(key, fmt.clone());
            Some(fmt)
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw_text(
        &mut self,
        text: &str,
        rect: RectF,
        size: f32,
        weight: TextWeight,
        color: Rgba,
        halign: HAlign,
        valign: VAlign,
        wrap: bool,
    ) {
        if text.is_empty() || rect.w <= 1.0 || rect.h <= 1.0 {
            return;
        }
        let Some(fmt) = self.get_text_format(size, weight, halign, valign, wrap) else {
            return;
        };
        let wide: Vec<u16> = text.encode_utf16().collect();
        unsafe {
            self.solid_brush.SetColor(&to_d2d_color(color));
            self.rt.DrawText(
                &wide,
                &fmt,
                &rect.to_d2d(),
                &self.solid_brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP | D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }

    /// 绘制带关键词/拼音高亮区间的文本。
    #[allow(clippy::too_many_arguments)]
    pub fn draw_text_highlighted(
        &mut self,
        text: &str,
        rect: RectF,
        size: f32,
        weight: TextWeight,
        color: Rgba,
        highlight_color: Rgba,
        ranges_u16: &[(u32, u32)],
    ) {
        if text.is_empty() || rect.w <= 1.0 {
            return;
        }
        if ranges_u16.is_empty() {
            self.draw_text(text, rect, size, weight, color, HAlign::Left, VAlign::Center, false);
            return;
        }
        let Some(fmt) = self.get_text_format(size, weight, HAlign::Left, VAlign::Center, false) else {
            return;
        };
        let wide: Vec<u16> = text.encode_utf16().collect();
        unsafe {
            let Ok(layout): Result<IDWriteTextLayout> =
                self.dwrite.CreateTextLayout(&wide, &fmt, rect.w, rect.h)
            else {
                return;
            };
            if let Ok(hl_brush) = self.rt.CreateSolidColorBrush(&to_d2d_color(highlight_color), None)
            {
                for &(start, len) in ranges_u16 {
                    if len == 0 {
                        continue;
                    }
                    let tr = DWRITE_TEXT_RANGE {
                        startPosition: start,
                        length: len,
                    };
                    let _ = layout.SetFontWeight(DWRITE_FONT_WEIGHT_BOLD, tr);
                    let _ = layout.SetDrawingEffect(&hl_brush, tr);
                }
            }
            self.solid_brush.SetColor(&to_d2d_color(color));
            self.rt.DrawTextLayout(
                D2D_POINT_2F {
                    x: rect.x,
                    y: rect.y,
                },
                &layout,
                &self.solid_brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
            );
        }
    }

    pub fn measure_text_width(&mut self, text: &str, size: f32, weight: TextWeight) -> f32 {
        if text.is_empty() {
            return 0.0;
        }
        let Some(fmt) = self.get_text_format(size, weight, HAlign::Left, VAlign::Center, false) else {
            return 0.0;
        };
        let wide: Vec<u16> = text.encode_utf16().collect();
        unsafe {
            let Ok(layout) = self.dwrite.CreateTextLayout(&wide, &fmt, 4096.0, 100.0) else {
                return 0.0;
            };
            let mut metrics = DWRITE_TEXT_METRICS::default();
            if layout.GetMetrics(&mut metrics).is_ok() {
                metrics.widthIncludingTrailingWhitespace
            } else {
                0.0
            }
        }
    }

    pub fn draw_glyph(&mut self, glyph: &str, rect: RectF, size: f32, color: Rgba) {
        let Some(fmt) = self.get_icon_format(size) else {
            return;
        };
        let wide: Vec<u16> = glyph.encode_utf16().collect();
        unsafe {
            self.solid_brush.SetColor(&to_d2d_color(color));
            self.rt.DrawText(
                &wide,
                &fmt,
                &rect.to_d2d(),
                &self.solid_brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }

    pub fn draw_bgra_cached(&mut self, key: &str, icon: &BgraIcon, rect: RectF) {
        let bmp = if let Some(existing) = self.bitmap_cache.get(key) {
            existing.clone()
        } else {
            if self.bitmap_cache.len() > 160 {
                self.bitmap_cache.clear();
            }
            let props = D2D1_BITMAP_PROPERTIES {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.0,
                dpiY: 96.0,
            };
            let created = unsafe {
                self.rt.CreateBitmap(
                    D2D_SIZE_U {
                        width: icon.width,
                        height: icon.height,
                    },
                    Some(icon.pixels.as_ptr() as *const _),
                    icon.width * 4,
                    &props,
                )
            };
            let Ok(b) = created else {
                return;
            };
            self.bitmap_cache.insert(key.to_string(), b.clone());
            b
        };
        unsafe {
            self.rt.DrawBitmap(
                &bmp,
                Some(&rect.to_d2d()),
                1.0,
                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                None,
            );
        }
    }

    pub fn clear_image_cache_prefix(&mut self, prefix: &str) {
        self.bitmap_cache.retain(|k, _| !k.starts_with(prefix));
    }
}

impl Drop for D2dSurface {
    fn drop(&mut self) {
        self.release_buffers();
    }
}

fn has_font_family(dwrite: &IDWriteFactory, name: &str) -> bool {
    unsafe {
        let mut coll = None;
        if dwrite.GetSystemFontCollection(&mut coll, false).is_err() {
            return false;
        }
        let Some(coll) = coll else {
            return false;
        };
        let wide = HSTRING::from(name);
        let mut idx = 0u32;
        let mut exists = false.into();
        let _ = coll.FindFamilyName(&wide, &mut idx, &mut exists);
        exists.as_bool()
    }
}
