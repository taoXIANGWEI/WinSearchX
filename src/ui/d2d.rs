use crate::native::icons::BgraIcon;
use crate::skins::Rgba;
use std::collections::HashMap;
use windows::core::{Interface, Result, HSTRING};
use windows::Foundation::Numerics::Matrix3x2;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_GRADIENT_STOP, D2D1_PIXEL_FORMAT,
    D2D_POINT_2F, D2D_RECT_F, D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Bitmap, ID2D1Bitmap1, ID2D1Device, ID2D1DeviceContext, ID2D1Factory1,
    ID2D1LinearGradientBrush, ID2D1RadialGradientBrush, ID2D1RenderTarget, ID2D1SolidColorBrush,
    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
    D2D1_BITMAP_OPTIONS_TARGET, D2D1_BITMAP_PROPERTIES, D2D1_BITMAP_PROPERTIES1,
    D2D1_DEVICE_CONTEXT_OPTIONS_NONE, D2D1_DRAW_TEXT_OPTIONS_CLIP,
    D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT, D2D1_ELLIPSE, D2D1_EXTEND_MODE_CLAMP,
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_GAMMA_2_2, D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES,
    D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES, D2D1_ROUNDED_RECT,
};
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP, D3D_FEATURE_LEVEL_10_0, D3D_FEATURE_LEVEL_11_0,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION,
};
use windows::Win32::Graphics::DirectComposition::{
    DCompositionCreateDevice, IDCompositionDevice, IDCompositionTarget, IDCompositionVisual,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, IDWriteTextLayout,
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT, DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_WEIGHT_MEDIUM,
    DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_PARAGRAPH_ALIGNMENT,
    DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_PARAGRAPH_ALIGNMENT_NEAR, DWRITE_TEXT_ALIGNMENT,
    DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING,
    DWRITE_TEXT_METRICS, DWRITE_TEXT_RANGE, DWRITE_TRIMMING, DWRITE_TRIMMING_GRANULARITY_CHARACTER,
    DWRITE_WORD_WRAPPING_NO_WRAP, DWRITE_WORD_WRAPPING_WRAP,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    IDXGIDevice, IDXGIDevice3, IDXGIFactory2, IDXGISurface, IDXGISwapChain1, DXGI_PRESENT,
    DXGI_SCALING_STRETCH, DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_CHAIN_FLAG,
    DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL, DXGI_USAGE_RENDER_TARGET_OUTPUT,
};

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

/// 基于 Direct3D11 + Direct2D + DirectWrite + DirectComposition 的逐像素透明渲染表面。
pub struct D2dSurface {
    _d3d_device: ID3D11Device,
    _d2d_factory: ID2D1Factory1,
    _d2d_device: ID2D1Device,
    pub ctx: ID2D1DeviceContext,
    pub dwrite: IDWriteFactory,
    swap_chain: IDXGISwapChain1,
    _dcomp_device: IDCompositionDevice,
    _dcomp_target: IDCompositionTarget,
    _dcomp_visual: IDCompositionVisual,
    target_bitmap: Option<ID2D1Bitmap1>,
    solid_brush: ID2D1SolidColorBrush,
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
        let dpi = (dpi_scale.max(0.5)) * 96.0;

        unsafe {
            let feature_levels = [D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_10_0];
            let mut d3d_opt: Option<ID3D11Device> = None;
            let hw = D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                None,
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                Some(&feature_levels),
                D3D11_SDK_VERSION,
                Some(&mut d3d_opt),
                None,
                None,
            );
            if hw.is_err() || d3d_opt.is_none() {
                D3D11CreateDevice(
                    None,
                    D3D_DRIVER_TYPE_WARP,
                    None,
                    D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                    Some(&feature_levels),
                    D3D11_SDK_VERSION,
                    Some(&mut d3d_opt),
                    None,
                    None,
                )?;
            }
            let d3d_device = d3d_opt.unwrap();
            let dxgi_device: IDXGIDevice = d3d_device.cast()?;

            let d2d_factory: ID2D1Factory1 =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let d2d_device = d2d_factory.CreateDevice(&dxgi_device)?;
            let ctx = d2d_device.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;

            let dxgi_adapter = dxgi_device.GetAdapter()?;
            let dxgi_factory: IDXGIFactory2 = dxgi_adapter.GetParent()?;

            let desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: w,
                Height: h,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                Stereo: false.into(),
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                Scaling: DXGI_SCALING_STRETCH,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
                Flags: 0,
            };

            let swap_chain = dxgi_factory.CreateSwapChainForComposition(&d3d_device, &desc, None)?;

            let dcomp_device: IDCompositionDevice = DCompositionCreateDevice(&dxgi_device)?;
            let dcomp_target = dcomp_device.CreateTargetForHwnd(hwnd, true)?;
            let dcomp_visual = dcomp_device.CreateVisual()?;
            dcomp_visual.SetContent(&swap_chain)?;
            dcomp_target.SetRoot(&dcomp_visual)?;
            dcomp_device.Commit()?;

            let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let solid_brush = ctx.CreateSolidColorBrush(&to_d2d_color(Rgba::TRANSPARENT), None)?;

            // 检测 Win11 Segoe Fluent Icons 是否可用
            let icon_font_name = if has_font_family(&dwrite, "Segoe Fluent Icons") {
                "Segoe Fluent Icons"
            } else {
                "Segoe MDL2 Assets"
            };

            let mut surface = Self {
                _d3d_device: d3d_device,
                _d2d_factory: d2d_factory,
                _d2d_device: d2d_device,
                ctx,
                dwrite,
                swap_chain,
                _dcomp_device: dcomp_device,
                _dcomp_target: dcomp_target,
                _dcomp_visual: dcomp_visual,
                target_bitmap: None,
                solid_brush,
                bitmap_cache: HashMap::new(),
                format_cache: HashMap::new(),
                width_px: w,
                height_px: h,
                dpi,
                icon_font_name,
            };
            surface.bind_backbuffer()?;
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
        if w == self.width_px && h == self.height_px {
            unsafe {
                self.ctx.SetDpi(dpi, dpi);
            }
            return Ok(());
        }
        unsafe {
            self.ctx.SetTarget(None);
            self.target_bitmap = None;
            self.swap_chain.ResizeBuffers(
                2,
                w,
                h,
                DXGI_FORMAT_B8G8R8A8_UNORM,
                DXGI_SWAP_CHAIN_FLAG(0),
            )?;
        }
        self.width_px = w;
        self.height_px = h;
        self.bind_backbuffer()
    }

    fn bind_backbuffer(&mut self) -> Result<()> {
        unsafe {
            let back: IDXGISurface = self.swap_chain.GetBuffer(0)?;
            let props = D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: self.dpi,
                dpiY: self.dpi,
                bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
                ..Default::default()
            };
            let bmp = self.ctx.CreateBitmapFromDxgiSurface(&back, Some(&props))?;
            self.ctx.SetTarget(&bmp);
            self.ctx.SetDpi(self.dpi, self.dpi);
            self.target_bitmap = Some(bmp);
            Ok(())
        }
    }

    pub fn begin_draw(&self) {
        unsafe {
            self.ctx.BeginDraw();
            self.ctx.SetTransform(&Matrix3x2::identity());
            self.ctx.Clear(Some(&D2D1_COLOR_F {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.0,
            }));
        }
    }

    pub fn end_draw(&self) -> Result<()> {
        unsafe {
            self.ctx.EndDraw(None, None)?;
            self.swap_chain.Present(1, DXGI_PRESENT(0)).ok()?;
            Ok(())
        }
    }

    pub fn set_transform(&self, m: Matrix3x2) {
        unsafe {
            self.ctx.SetTransform(&m);
        }
    }

    pub fn push_clip(&self, rect: RectF) {
        unsafe {
            self.ctx
                .PushAxisAlignedClip(&rect.to_d2d(), windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        }
    }

    pub fn pop_clip(&self) {
        unsafe {
            self.ctx.PopAxisAlignedClip();
        }
    }

    pub fn fill_rect(&self, rect: RectF, color: Rgba) {
        unsafe {
            self.solid_brush.SetColor(&to_d2d_color(color));
            self.ctx.FillRectangle(&rect.to_d2d(), &self.solid_brush);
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
            self.ctx.FillRoundedRectangle(&rr, &self.solid_brush);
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
            self.ctx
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
            let Ok(coll) = ID2D1RenderTarget::CreateGradientStopCollection(
                &self.ctx,
                &d2d_stops,
                D2D1_GAMMA_2_2,
                D2D1_EXTEND_MODE_CLAMP,
            ) else {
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
                self.ctx.CreateLinearGradientBrush(&props, None, &coll)
            else {
                return;
            };
            let rr = D2D1_ROUNDED_RECT {
                rect: rect.to_d2d(),
                radiusX: radius,
                radiusY: radius,
            };
            self.ctx.FillRoundedRectangle(&rr, &brush);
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
            let Ok(coll) = ID2D1RenderTarget::CreateGradientStopCollection(
                &self.ctx,
                &d2d_stops,
                D2D1_GAMMA_2_2,
                D2D1_EXTEND_MODE_CLAMP,
            ) else {
                return;
            };
            let props = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                center: D2D_POINT_2F { x: cx, y: cy },
                gradientOriginOffset: D2D_POINT_2F { x: 0.0, y: 0.0 },
                radiusX: radius,
                radiusY: radius,
            };
            let Ok(brush): Result<ID2D1RadialGradientBrush> =
                self.ctx.CreateRadialGradientBrush(&props, None, &coll)
            else {
                return;
            };
            let ellipse = D2D1_ELLIPSE {
                point: D2D_POINT_2F { x: cx, y: cy },
                radiusX: radius,
                radiusY: radius,
            };
            self.ctx.FillEllipse(&ellipse, &brush);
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
            self.ctx.FillEllipse(&ellipse, &self.solid_brush);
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
        let key = ((size * 10.0).round() as u32, weight as u8, halign as u8, valign as u8, wrap);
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
            self.ctx.DrawText(
                &wide,
                &fmt,
                &rect.to_d2d(),
                &self.solid_brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP | D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }

    /// 绘制带关键词/拼音高亮区间的文本。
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
            if let Ok(hl_brush) = self.ctx.CreateSolidColorBrush(&to_d2d_color(highlight_color), None) {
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
            self.ctx.DrawTextLayout(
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
            self.ctx.DrawText(
                &wide,
                &fmt,
                &rect.to_d2d(),
                &self.solid_brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }

    pub fn draw_bgra_cached(&mut self, key: &str, icon: &BgraIcon, rect: RectF) {
        let bmp = if let Some(existing) = self.bitmap_cache.get(key) {
            existing.clone()
        } else {
            if self.bitmap_cache.len() > 220 {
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
                ID2D1RenderTarget::CreateBitmap(
                    &self.ctx,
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
            ID2D1RenderTarget::DrawBitmap(
                &self.ctx,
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

    /// 窗口隐藏后主动通知 DXGI 回收临时 GPU 显存与驱动缓冲。
    pub fn trim(&self) {
        unsafe {
            if let Ok(dxgi3) = self._d3d_device.cast::<IDXGIDevice3>() {
                dxgi3.Trim();
            }
        }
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
