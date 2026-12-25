/// RGBA 浮点颜色结构（Direct2D 直接使用，0.0..=1.0）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rgba {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Rgba {
    pub const fn new(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self { r, g, b, a }
    }

    pub const fn from_u8(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self {
            r: r as f32 / 255.0,
            g: g as f32 / 255.0,
            b: b as f32 / 255.0,
            a: a as f32 / 255.0,
        }
    }

    /// 解析 `#RRGGBB` 或 `#AARRGGBB` 字符串。
    pub fn from_hex(hex: &str) -> Self {
        let s = hex.trim().trim_start_matches('#');
        match s.len() {
            6 => {
                let r = u8::from_str_radix(&s[0..2], 16).unwrap_or(0);
                let g = u8::from_str_radix(&s[2..4], 16).unwrap_or(0);
                let b = u8::from_str_radix(&s[4..6], 16).unwrap_or(0);
                Self::from_u8(r, g, b, 255)
            }
            8 => {
                let a = u8::from_str_radix(&s[0..2], 16).unwrap_or(255);
                let r = u8::from_str_radix(&s[2..4], 16).unwrap_or(0);
                let g = u8::from_str_radix(&s[4..6], 16).unwrap_or(0);
                let b = u8::from_str_radix(&s[6..8], 16).unwrap_or(0);
                Self::from_u8(r, g, b, a)
            }
            _ => Self::from_u8(255, 255, 255, 255),
        }
    }

    pub fn with_opacity(self, opacity: f64) -> Self {
        let a = opacity.clamp(0.0, 1.0) as f32;
        Self { a, ..self }
    }

    pub fn surface(hex: &str, base_opacity: f64, factor: f64, min_alpha: f64) -> Self {
        let a = (base_opacity * factor).clamp(min_alpha, 0.96);
        Self::from_hex(hex).with_opacity(a)
    }

    pub fn to_argb_u32(self) -> u32 {
        let a = (self.a.clamp(0.0, 1.0) * 255.0).round() as u32;
        let r = (self.r.clamp(0.0, 1.0) * 255.0).round() as u32;
        let g = (self.g.clamp(0.0, 1.0) * 255.0).round() as u32;
        let b = (self.b.clamp(0.0, 1.0) * 255.0).round() as u32;
        (a << 24) | (r << 16) | (g << 8) | b
    }

    pub const TRANSPARENT: Self = Self::new(0.0, 0.0, 0.0, 0.0);
}

/// 皮肤预设数据模型（完整移植 8 套深浅双色 Windows 11 玻璃皮肤）。
#[derive(Debug, Clone, Copy)]
pub struct SkinPreset {
    pub id: &'static str,
    pub display_name: &'static str,
    pub short_desc: &'static str,
    pub default_opacity: f64,
    pub root_rgb: &'static str,
    pub root_mid_rgb: Option<&'static str>,
    pub root_end_rgb: Option<&'static str>,
    pub preview_swatch: &'static str,
    pub root_border: &'static str,
    pub glass_sheen_opacity: f32,
    pub search_box_rgb: &'static str,
    pub search_box_border: &'static str,
    pub preview_card_rgb: &'static str,
    pub preview_card_border: &'static str,
    pub item_tile_rgb: &'static str,
    pub accent: &'static str,
    pub accent_start: &'static str,
    pub accent_end: &'static str,
    pub dwm_border_bgr: u32,
    pub is_light: bool,
}

/// 根据当前皮肤与不透明度生成的全套语义色板。
#[derive(Debug, Clone, Copy)]
pub struct ThemePalette {
    pub is_light: bool,
    pub root_start: Rgba,
    pub root_mid: Option<Rgba>,
    pub root_end: Option<Rgba>,
    pub root_border: Rgba,
    pub glass_sheen_opacity: f32,
    pub search_box_bg: Rgba,
    pub search_box_border: Rgba,
    pub search_box_focus_border: Rgba,
    pub preview_card_bg: Rgba,
    pub preview_card_border: Rgba,
    pub item_tile_bg: Rgba,
    pub primary_text: Rgba,
    pub secondary_text: Rgba,
    pub muted_text: Rgba,
    pub placeholder: Rgba,
    pub accent: Rgba,
    pub accent_start: Rgba,
    pub accent_end: Rgba,
    pub accent_text: Rgba,
    pub subtle_fill: Rgba,
    pub subtle_hover: Rgba,
    pub subtle_border: Rgba,
    pub separator: Rgba,
    pub hover_bg: Rgba,
    pub hover_border: Rgba,
    pub selected_bg: Rgba,
    pub selected_border: Rgba,
    pub tab_pill_bg: Rgba,
    pub tab_pill_border: Rgba,
    pub kbd_bg: Rgba,
    pub kbd_border: Rgba,
    pub code_bg: Rgba,
    pub code_text: Rgba,
    pub group_header: Rgba,
    pub chip_bg: Rgba,
    pub chip_border: Rgba,
    pub chip_hover_bg: Rgba,
    pub launchpad_tile_bg: Rgba,
    pub launchpad_tile_border: Rgba,
    pub launchpad_tile_hover_bg: Rgba,
    pub launchpad_tile_hover_border: Rgba,
    pub scrollbar_thumb: Rgba,
    pub pointer_glow_0: Rgba,
    pub pointer_glow_1: Rgba,
    pub highlight_bg: Rgba,
    pub highlight_fg: Rgba,
}

impl SkinPreset {
    pub fn build_palette(&self, opacity_override: Option<f64>) -> ThemePalette {
        let op = opacity_override.unwrap_or(self.default_opacity).clamp(0.15, 1.0);
        let box_min = if self.is_light { 0.62 } else { 0.24 };
        let card_min = if self.is_light { 0.56 } else { 0.16 };

        let root_start = Rgba::from_hex(self.root_rgb).with_opacity(op);
        let root_mid = self
            .root_mid_rgb
            .map(|h| Rgba::from_hex(h).with_opacity((op * 0.94).max(0.14)));
        let root_end = self
            .root_end_rgb
            .map(|h| Rgba::from_hex(h).with_opacity(op));

        let search_box_bg =
            Rgba::surface(self.search_box_rgb, op, if self.is_light { 0.96 } else { 1.05 }, box_min);
        let search_box_border = Rgba::from_hex(self.search_box_border);
        let search_box_focus_border = Rgba::from_hex(if self.is_light {
            "#990078D4"
        } else {
            "#774CC2FF"
        });

        let preview_card_bg =
            Rgba::surface(self.preview_card_rgb, op, if self.is_light { 0.92 } else { 0.85 }, card_min);
        let preview_card_border = Rgba::from_hex(self.preview_card_border);

        let item_tile_bg = if self.is_light {
            Rgba::surface("#FFFFFF", op, 0.94, 0.56)
        } else {
            Rgba::surface(self.item_tile_rgb, op, 1.12, 0.28)
        };

        if self.is_light {
            ThemePalette {
                is_light: true,
                root_start,
                root_mid,
                root_end,
                root_border: Rgba::from_hex(self.root_border),
                glass_sheen_opacity: self.glass_sheen_opacity,
                search_box_bg,
                search_box_border,
                search_box_focus_border,
                preview_card_bg,
                preview_card_border,
                item_tile_bg,
                primary_text: Rgba::from_hex("#161B22"),
                secondary_text: Rgba::from_hex("#4B5565"),
                muted_text: Rgba::from_hex("#64748B"),
                placeholder: Rgba::from_hex("#6D7788"),
                accent: Rgba::from_hex(self.accent),
                accent_start: Rgba::from_hex(self.accent_start),
                accent_end: Rgba::from_hex(self.accent_end),
                accent_text: Rgba::from_hex("#005FB8"),
                subtle_fill: Rgba::from_hex("#100F172A"),
                subtle_hover: Rgba::from_hex("#1A0F172A"),
                subtle_border: Rgba::from_hex("#220F172A"),
                separator: Rgba::from_hex("#1C0F172A"),
                hover_bg: Rgba::from_hex("#180078D4"),
                hover_border: Rgba::from_hex("#480078D4"),
                selected_bg: Rgba::from_hex("#220078D4"),
                selected_border: Rgba::from_hex("#660078D4"),
                tab_pill_bg: Rgba::from_hex("#220078D4"),
                tab_pill_border: Rgba::from_hex("#700067C0"),
                kbd_bg: Rgba::from_hex("#140F172A"),
                kbd_border: Rgba::from_hex("#280F172A"),
                code_bg: Rgba::surface("#E6EDF5", op, 0.96, 0.72),
                code_text: Rgba::from_hex("#1E293B"),
                group_header: Rgba::from_hex("#566376"),
                chip_bg: Rgba::surface("#FFFFFF", op, 0.96, 0.62),
                chip_border: Rgba::from_hex("#280F172A"),
                chip_hover_bg: Rgba::from_hex("#1C0078D4"),
                launchpad_tile_bg: Rgba::surface("#FFFFFF", op, 0.92, 0.56),
                launchpad_tile_border: Rgba::from_hex("#200F172A"),
                launchpad_tile_hover_bg: Rgba::from_hex("#180078D4"),
                launchpad_tile_hover_border: Rgba::from_hex("#580078D4"),
                scrollbar_thumb: Rgba::from_hex("#5864748B"),
                pointer_glow_0: Rgba::from_hex("#280078D4"),
                pointer_glow_1: Rgba::from_hex("#1038BDF8"),
                highlight_bg: Rgba::from_hex("#260078D4"),
                highlight_fg: Rgba::from_hex("#005FB8"),
            }
        } else {
            ThemePalette {
                is_light: false,
                root_start,
                root_mid,
                root_end,
                root_border: Rgba::from_hex(self.root_border),
                glass_sheen_opacity: self.glass_sheen_opacity,
                search_box_bg,
                search_box_border,
                search_box_focus_border,
                preview_card_bg,
                preview_card_border,
                item_tile_bg,
                primary_text: Rgba::from_hex("#F5F7FA"),
                secondary_text: Rgba::from_hex("#A4AEBC"),
                muted_text: Rgba::from_hex("#8E98A8"),
                placeholder: Rgba::from_hex("#9AA3B2"),
                accent: Rgba::from_hex(self.accent),
                accent_start: Rgba::from_hex(self.accent_start),
                accent_end: Rgba::from_hex(self.accent_end),
                accent_text: Rgba::from_hex("#7CE0FF"),
                subtle_fill: Rgba::from_hex("#20FFFFFF"),
                subtle_hover: Rgba::from_hex("#34FFFFFF"),
                subtle_border: Rgba::from_hex("#2EFFFFFF"),
                separator: Rgba::from_hex("#2CFFFFFF"),
                hover_bg: Rgba::from_hex("#1EFFFFFF"),
                hover_border: Rgba::from_hex("#4262C8FF"),
                selected_bg: Rgba::from_hex("#30FFFFFF"),
                selected_border: Rgba::from_hex("#48FFFFFF"),
                tab_pill_bg: Rgba::from_hex("#521E527D"),
                tab_pill_border: Rgba::from_hex("#994CC2FF"),
                kbd_bg: Rgba::from_hex("#22FFFFFF"),
                kbd_border: Rgba::from_hex("#3CFFFFFF"),
                code_bg: Rgba::surface("#10141C", op, 1.05, 0.45),
                code_text: Rgba::from_hex("#D6E2F0"),
                group_header: Rgba::from_hex("#8E9AB0"),
                chip_bg: Rgba::from_hex("#24FFFFFF"),
                chip_border: Rgba::from_hex("#34FFFFFF"),
                chip_hover_bg: Rgba::from_hex("#384CC2FF"),
                launchpad_tile_bg: Rgba::surface(self.item_tile_rgb, op, 0.92, 0.22),
                launchpad_tile_border: Rgba::from_hex("#2EFFFFFF"),
                launchpad_tile_hover_bg: Rgba::from_hex("#2A4CC2FF"),
                launchpad_tile_hover_border: Rgba::from_hex("#664CC2FF"),
                scrollbar_thumb: Rgba::from_hex("#55808896"),
                pointer_glow_0: Rgba::from_hex("#244CC2FF"),
                pointer_glow_1: Rgba::from_hex("#1070A8FF"),
                highlight_bg: Rgba::from_hex("#334CC2FF"),
                highlight_fg: Rgba::from_hex("#7CE0FF"),
            }
        }
    }
}

pub const ALL_SKINS: &[SkinPreset] = &[
    SkinPreset {
        id: "Acrylic",
        display_name: "亚克力磨砂",
        short_desc: "默认 · 68%",
        default_opacity: 0.68,
        root_rgb: "#181C24",
        root_mid_rgb: None,
        root_end_rgb: None,
        preview_swatch: "#CC232B38",
        root_border: "#44FFFFFF",
        glass_sheen_opacity: 0.50,
        search_box_rgb: "#232833",
        search_box_border: "#48FFFFFF",
        preview_card_rgb: "#232833",
        preview_card_border: "#38FFFFFF",
        item_tile_rgb: "#2C323E",
        accent: "#4CC2FF",
        accent_start: "#38BDF8",
        accent_end: "#818CF8",
        dwm_border_bgr: 0x4E463E,
        is_light: false,
    },
    SkinPreset {
        id: "Mica",
        display_name: "毛玻璃云母",
        short_desc: "柔融 · 74%",
        default_opacity: 0.74,
        root_rgb: "#1B2028",
        root_mid_rgb: None,
        root_end_rgb: None,
        preview_swatch: "#CC2B313D",
        root_border: "#38FFFFFF",
        glass_sheen_opacity: 0.35,
        search_box_rgb: "#252A34",
        search_box_border: "#3EFFFFFF",
        preview_card_rgb: "#252B36",
        preview_card_border: "#32FFFFFF",
        item_tile_rgb: "#2F3541",
        accent: "#60CDFF",
        accent_start: "#38BDF8",
        accent_end: "#60A5FA",
        dwm_border_bgr: 0x4A443C,
        is_light: false,
    },
    SkinPreset {
        id: "LiquidGlass",
        display_name: "液态透明玻璃",
        short_desc: "高透 · 42%",
        default_opacity: 0.42,
        root_rgb: "#141E2B",
        root_mid_rgb: None,
        root_end_rgb: None,
        preview_swatch: "#AA1D3856",
        root_border: "#66FFFFFF",
        glass_sheen_opacity: 0.88,
        search_box_rgb: "#1B2738",
        search_box_border: "#629CD9FF",
        preview_card_rgb: "#1B2738",
        preview_card_border: "#50FFFFFF",
        item_tile_rgb: "#223146",
        accent: "#70D6FF",
        accent_start: "#67E8F9",
        accent_end: "#A5B4FC",
        dwm_border_bgr: 0x705844,
        is_light: false,
    },
    SkinPreset {
        id: "AuroraGlass",
        display_name: "极光幻彩玻璃",
        short_desc: "流光 · 58%",
        default_opacity: 0.58,
        root_rgb: "#101F36",
        root_mid_rgb: Some("#1F1738"),
        root_end_rgb: Some("#0D2434"),
        preview_swatch: "#CC24204A",
        root_border: "#56B892FF",
        glass_sheen_opacity: 0.68,
        search_box_rgb: "#1A2238",
        search_box_border: "#5C8AB4F8",
        preview_card_rgb: "#182238",
        preview_card_border: "#48B892FF",
        item_tile_rgb: "#222D48",
        accent: "#7CE8FF",
        accent_start: "#38BDF8",
        accent_end: "#C084FC",
        dwm_border_bgr: 0x6E3C56,
        is_light: false,
    },
    SkinPreset {
        id: "FrostedWhite",
        display_name: "冰白磨砂",
        short_desc: "浅色 · 78%",
        default_opacity: 0.78,
        root_rgb: "#F4F8FD",
        root_mid_rgb: Some("#EBF3FC"),
        root_end_rgb: Some("#F8FBFF"),
        preview_swatch: "#EEEDF4FD",
        root_border: "#D8FFFFFF",
        glass_sheen_opacity: 0.82,
        search_box_rgb: "#FFFFFF",
        search_box_border: "#420067C0",
        preview_card_rgb: "#FFFFFF",
        preview_card_border: "#240F172A",
        item_tile_rgb: "#FFFFFF",
        accent: "#0067C0",
        accent_start: "#0078D4",
        accent_end: "#38BDF8",
        dwm_border_bgr: 0xDDD4CC,
        is_light: true,
    },
    SkinPreset {
        id: "LightMica",
        display_name: "浅色云母",
        short_desc: "昼色 · 88%",
        default_opacity: 0.88,
        root_rgb: "#F2F4F8",
        root_mid_rgb: None,
        root_end_rgb: None,
        preview_swatch: "#F2F2F4F8",
        root_border: "#360F172A",
        glass_sheen_opacity: 0.36,
        search_box_rgb: "#FFFFFF",
        search_box_border: "#2A0F172A",
        preview_card_rgb: "#FAFBFD",
        preview_card_border: "#200F172A",
        item_tile_rgb: "#FFFFFF",
        accent: "#0067C0",
        accent_start: "#0067C0",
        accent_end: "#2B88D8",
        dwm_border_bgr: 0xDCD8D4,
        is_light: true,
    },
    SkinPreset {
        id: "PureTransparent",
        display_name: "极简透明",
        short_desc: "透视 · 25%",
        default_opacity: 0.25,
        root_rgb: "#11151D",
        root_mid_rgb: None,
        root_end_rgb: None,
        preview_swatch: "#66182230",
        root_border: "#54FFFFFF",
        glass_sheen_opacity: 0.58,
        search_box_rgb: "#1A202A",
        search_box_border: "#48FFFFFF",
        preview_card_rgb: "#1B212B",
        preview_card_border: "#40FFFFFF",
        item_tile_rgb: "#242B37",
        accent: "#4CC2FF",
        accent_start: "#38BDF8",
        accent_end: "#60A5FA",
        dwm_border_bgr: 0x524B45,
        is_light: false,
    },
    SkinPreset {
        id: "SolidDark",
        display_name: "深邃暗夜",
        short_desc: "高对比 · 96%",
        default_opacity: 0.96,
        root_rgb: "#1B1D22",
        root_mid_rgb: None,
        root_end_rgb: None,
        preview_swatch: "#FF1B1D22",
        root_border: "#36FFFFFF",
        glass_sheen_opacity: 0.14,
        search_box_rgb: "#282B31",
        search_box_border: "#3C414B",
        preview_card_rgb: "#24272D",
        preview_card_border: "#353A44",
        item_tile_rgb: "#2A2E35",
        accent: "#4CC2FF",
        accent_start: "#38BDF8",
        accent_end: "#60A5FA",
        dwm_border_bgr: 0x3D3D3D,
        is_light: false,
    },
];

pub fn get_skin(id: &str) -> &'static SkinPreset {
    ALL_SKINS
        .iter()
        .find(|s| s.id.eq_ignore_ascii_case(id))
        .unwrap_or(&ALL_SKINS[0])
}

pub fn next_skin_id(current_id: &str) -> &'static str {
    if let Some(idx) = ALL_SKINS
        .iter()
        .position(|s| s.id.eq_ignore_ascii_case(current_id))
    {
        ALL_SKINS[(idx + 1) % ALL_SKINS.len()].id
    } else {
        ALL_SKINS[0].id
    }
}
