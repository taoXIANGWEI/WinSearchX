use crate::models::{SearchAction, SearchCategory, SearchResult};
use crate::native::win32;
use std::sync::Arc;

#[derive(Debug, Clone, PartialEq)]
pub struct ColorInfo {
    pub normalized_hex: String,
    pub a: u8,
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub rgb_text: String,
    pub hsl_text: String,
    pub is_light: bool,
}

pub fn search(query: &str) -> Vec<SearchResult> {
    let trimmed = query.trim();
    if trimmed.chars().count() < 2 {
        return Vec::new();
    }

    if let Some(info) = try_parse_color(trimmed) {
        return vec![build_color_result(trimmed, info)];
    }

    if !looks_like_math(trimmed) {
        return Vec::new();
    }
    let Some((value, formatted)) = try_evaluate(trimmed) else {
        return Vec::new();
    };

    let hex_val = try_to_hex(value);
    let bin_val = try_to_bin(value);
    let oct_val = try_to_oct(value);
    let copy_val = formatted.clone();
    let expr_owned = trimmed.to_string();
    let copy_expr = format!("{trimmed} = {formatted}");

    let mut actions = vec![SearchAction::new(
        "复制表达式与结果",
        "\u{E8C8}",
        "Ctrl+Enter",
        true,
        move || {
            win32::copy_text_to_clipboard(&copy_expr);
            true
        },
    )];
    if hex_val != "不适用" {
        let h = hex_val.clone();
        actions.push(SearchAction::new(
            format!("复制十六进制 ({hex_val})"),
            "\u{E8EF}",
            "",
            true,
            move || {
                win32::copy_text_to_clipboard(&h);
                true
            },
        ));
    }
    if bin_val != "不适用" {
        let b = bin_val.clone();
        actions.push(SearchAction::new(
            format!("复制二进制 ({bin_val})"),
            "\u{E943}",
            "",
            false,
            move || {
                win32::copy_text_to_clipboard(&b);
                true
            },
        ));
    }

    let mut detail_fields = vec![
        ("表达式".to_string(), expr_owned.clone()),
        ("十进制结果".to_string(), formatted.clone()),
        ("十六进制".to_string(), hex_val.clone()),
    ];
    if bin_val != "不适用" {
        detail_fields.push(("二进制".to_string(), bin_val.clone()));
    }
    if oct_val != "不适用" {
        detail_fields.push(("八进制".to_string(), oct_val));
    }

    vec![SearchResult {
        id: format!("calc:{trimmed}"),
        title: format!("= {formatted}"),
        subtitle: format!("{trimmed}  （按 Enter 复制计算结果到剪贴板）"),
        category: SearchCategory::Calculator,
        score: 1250,
        glyph: "\u{E8EF}",
        icon_key: None,
        icon_target: None,
        icon_is_uwp: false,
        target_path: Some(formatted.clone()),
        arguments: Some(format!("CALC|{trimmed}|{formatted}|{hex_val}|{bin_val}")),
        detail_fields,
        primary_action: Arc::new(move || {
            win32::copy_text_to_clipboard(&copy_val);
            true
        }),
        secondary_actions: actions,
        relative_time_text: String::new(),
        is_quick_action: false,
        highlight_query: None,
        group_header: None,
    }]
}

fn build_color_result(raw_query: &str, info: ColorInfo) -> SearchResult {
    let hex_copy = info.normalized_hex.clone();
    let rgb_copy = info.rgb_text.clone();
    let hsl_copy = info.hsl_text.clone();

    SearchResult {
        id: format!("color:{}", info.normalized_hex),
        title: format!("颜色 {}", info.normalized_hex),
        subtitle: format!("{} · {}（按 Enter 复制 HEX）", info.rgb_text, info.hsl_text),
        category: SearchCategory::Calculator,
        score: 1240,
        glyph: "\u{E790}",
        icon_key: None,
        icon_target: None,
        icon_is_uwp: false,
        target_path: Some(info.normalized_hex.clone()),
        arguments: Some(format!(
            "COLOR|{}|{}|{}|{}|{},{},{},{}",
            info.normalized_hex,
            info.rgb_text,
            info.hsl_text,
            if info.is_light { 1 } else { 0 },
            info.a,
            info.r,
            info.g,
            info.b
        )),
        detail_fields: vec![
            ("输入值".to_string(), raw_query.to_string()),
            ("HEX".to_string(), info.normalized_hex.clone()),
            ("RGB".to_string(), info.rgb_text.clone()),
            ("HSL".to_string(), info.hsl_text.clone()),
        ],
        primary_action: Arc::new(move || {
            win32::copy_text_to_clipboard(&hex_copy);
            true
        }),
        secondary_actions: vec![
            SearchAction::new(
                format!("复制 RGB ({})", info.rgb_text),
                "\u{E8C8}",
                "Ctrl+Enter",
                true,
                move || {
                    win32::copy_text_to_clipboard(&rgb_copy);
                    true
                },
            ),
            SearchAction::new(
                format!("复制 HSL ({})", info.hsl_text),
                "\u{E790}",
                "",
                true,
                move || {
                    win32::copy_text_to_clipboard(&hsl_copy);
                    true
                },
            ),
        ],
        relative_time_text: String::new(),
        is_quick_action: false,
        highlight_query: None,
        group_header: None,
    }
}

/// 解析 `#RGB`、`#RRGGBB`、`#AARRGGBB` 或 `rgb(r,g,b)` / `rgba(r,g,b,a)`。
pub fn try_parse_color(input: &str) -> Option<ColorInfo> {
    let s = input.trim();
    let (a, r, g, b) = if let Some(hex) = s.strip_prefix('#') {
        if !hex.chars().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        match hex.len() {
            3 => {
                let bytes = hex.as_bytes();
                let parse_dup = |ch: u8| {
                    let pair = [ch, ch];
                    u8::from_str_radix(std::str::from_utf8(&pair).ok()?, 16).ok()
                };
                (255, parse_dup(bytes[0])?, parse_dup(bytes[1])?, parse_dup(bytes[2])?)
            }
            6 => (
                255,
                u8::from_str_radix(&hex[0..2], 16).ok()?,
                u8::from_str_radix(&hex[2..4], 16).ok()?,
                u8::from_str_radix(&hex[4..6], 16).ok()?,
            ),
            8 => (
                u8::from_str_radix(&hex[0..2], 16).ok()?,
                u8::from_str_radix(&hex[2..4], 16).ok()?,
                u8::from_str_radix(&hex[4..6], 16).ok()?,
                u8::from_str_radix(&hex[6..8], 16).ok()?,
            ),
            _ => return None,
        }
    } else {
        let low = s.to_ascii_lowercase();
        let inner = low
            .strip_prefix("rgba(")
            .or_else(|| low.strip_prefix("rgb("))?
            .strip_suffix(')')?;
        let parts: Vec<&str> = inner.split(',').map(|p| p.trim()).collect();
        if parts.len() != 3 && parts.len() != 4 {
            return None;
        }
        let r = parts[0].parse::<u8>().ok()?;
        let g = parts[1].parse::<u8>().ok()?;
        let b = parts[2].parse::<u8>().ok()?;
        let a = if parts.len() == 4 {
            let af = parts[3].parse::<f64>().ok()?;
            if !(0.0..=1.0).contains(&af) {
                return None;
            }
            (af * 255.0).round() as u8
        } else {
            255
        };
        (a, r, g, b)
    };

    let normalized_hex = if a == 255 {
        format!("#{r:02X}{g:02X}{b:02X}")
    } else {
        format!("#{a:02X}{r:02X}{g:02X}{b:02X}")
    };
    let rgb_text = if a == 255 {
        format!("rgb({r}, {g}, {b})")
    } else {
        format!("rgba({r}, {g}, {b}, {:.2})", a as f64 / 255.0)
    };
    let hsl_text = rgb_to_hsl_string(r, g, b);
    let luminance = 0.299 * r as f64 + 0.587 * g as f64 + 0.114 * b as f64;
    Some(ColorInfo {
        normalized_hex,
        a,
        r,
        g,
        b,
        rgb_text,
        hsl_text,
        is_light: luminance >= 150.0,
    })
}

fn rgb_to_hsl_string(r: u8, g: u8, b: u8) -> String {
    let rf = r as f64 / 255.0;
    let gf = g as f64 / 255.0;
    let bf = b as f64 / 255.0;
    let max = rf.max(gf).max(bf);
    let min = rf.min(gf).min(bf);
    let delta = max - min;
    let l = (max + min) / 2.0;
    let (h, s) = if delta.abs() < 1e-9 {
        (0.0, 0.0)
    } else {
        let s = delta / (1.0 - (2.0 * l - 1.0).abs());
        let h = if (max - rf).abs() < 1e-9 {
            60.0 * (((gf - bf) / delta).rem_euclid(6.0))
        } else if (max - gf).abs() < 1e-9 {
            60.0 * ((bf - rf) / delta + 2.0)
        } else {
            60.0 * ((rf - gf) / delta + 4.0)
        };
        (h, s)
    };
    format!(
        "hsl({:.0}°, {:.0}%, {:.0}%)",
        h.round(),
        (s * 100.0).round(),
        (l * 100.0).round()
    )
}

fn looks_like_math(s: &str) -> bool {
    let low = s.to_ascii_lowercase();
    if low.starts_with("0x") {
        return true;
    }
    let has_digit = s.chars().any(|c| c.is_ascii_digit());
    let has_op = s
        .chars()
        .any(|c| matches!(c, '+' | '-' | '*' | '/' | '^' | '%' | '(' | ')'));
    let has_fn = ["sqrt", "sin", "cos", "tan", "abs", "log", "ln", "round", "floor", "ceil", "pi"]
        .iter()
        .any(|f| low.contains(f));
    has_digit && (has_op || has_fn)
}

/// 递归下降安全计算算术表达式。
pub fn try_evaluate(input: &str) -> Option<(f64, String)> {
    let mut parser = Parser {
        bytes: input.as_bytes(),
        pos: 0,
    };
    let val = parser.parse_expr()?;
    parser.skip_ws();
    if parser.pos != parser.bytes.len() || !val.is_finite() {
        return None;
    }
    // 消除浮点微小误差（如 0.1 + 0.2 = 0.30000000000000004）
    let cleaned = if (val - val.round()).abs() < 1e-11 {
        val.round()
    } else {
        (val * 1e10).round() / 1e10
    };
    let formatted = if cleaned.fract().abs() < 1e-12 && cleaned.abs() < 1e15 {
        format!("{:.0}", cleaned)
    } else {
        let s = format!("{cleaned:.10}");
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    };
    Some((cleaned, formatted))
}

fn try_to_hex(val: f64) -> String {
    if val.is_finite() && val.fract().abs() < 1e-12 && val >= 0.0 && val <= u64::MAX as f64 {
        format!("0x{:X}", val as u64)
    } else {
        "不适用".to_string()
    }
}

fn try_to_bin(val: f64) -> String {
    if val.is_finite() && val.fract().abs() < 1e-12 && (0.0..=65535.0).contains(&val) {
        format!("0b{:b}", val as u64)
    } else {
        "不适用".to_string()
    }
}

fn try_to_oct(val: f64) -> String {
    if val.is_finite() && val.fract().abs() < 1e-12 && val >= 0.0 && val <= u64::MAX as f64 {
        format!("0o{:o}", val as u64)
    } else {
        "不适用".to_string()
    }
}

struct Parser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Parser<'a> {
    fn skip_ws(&mut self) {
        while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_whitespace() {
            self.pos += 1;
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn parse_expr(&mut self) -> Option<f64> {
        let mut left = self.parse_term()?;
        loop {
            self.skip_ws();
            match self.peek() {
                Some(b'+') => {
                    self.pos += 1;
                    left += self.parse_term()?;
                }
                Some(b'-') => {
                    self.pos += 1;
                    left -= self.parse_term()?;
                }
                _ => break,
            }
        }
        Some(left)
    }

    fn parse_term(&mut self) -> Option<f64> {
        let mut left = self.parse_power()?;
        loop {
            self.skip_ws();
            match self.peek() {
                Some(b'*') => {
                    self.pos += 1;
                    left *= self.parse_power()?;
                }
                Some(b'/') => {
                    self.pos += 1;
                    let r = self.parse_power()?;
                    if r.abs() < 1e-18 {
                        return None;
                    }
                    left /= r;
                }
                Some(b'%') => {
                    self.pos += 1;
                    let r = self.parse_power()?;
                    if r.abs() < 1e-18 {
                        return None;
                    }
                    left %= r;
                }
                _ => break,
            }
        }
        Some(left)
    }

    fn parse_power(&mut self) -> Option<f64> {
        let base = self.parse_unary()?;
        self.skip_ws();
        if self.peek() == Some(b'^') {
            self.pos += 1;
            let exp = self.parse_power()?;
            Some(base.powf(exp))
        } else {
            Some(base)
        }
    }

    fn parse_unary(&mut self) -> Option<f64> {
        self.skip_ws();
        match self.peek() {
            Some(b'+') => {
                self.pos += 1;
                self.parse_unary()
            }
            Some(b'-') => {
                self.pos += 1;
                Some(-self.parse_unary()?)
            }
            _ => self.parse_primary(),
        }
    }

    fn parse_primary(&mut self) -> Option<f64> {
        self.skip_ws();
        let ch = self.peek()?;
        if ch == b'(' {
            self.pos += 1;
            let v = self.parse_expr()?;
            self.skip_ws();
            if self.peek() != Some(b')') {
                return None;
            }
            self.pos += 1;
            return Some(v);
        }
        // 十六进制字面量 0xFF
        if ch == b'0'
            && self
                .bytes
                .get(self.pos + 1)
                .is_some_and(|&c| c == b'x' || c == b'X')
        {
            self.pos += 2;
            let start = self.pos;
            while self
                .peek()
                .is_some_and(|c| c.is_ascii_hexdigit())
            {
                self.pos += 1;
            }
            if self.pos == start {
                return None;
            }
            let s = std::str::from_utf8(&self.bytes[start..self.pos]).ok()?;
            return u64::from_str_radix(s, 16).ok().map(|v| v as f64);
        }
        // 数字
        if ch.is_ascii_digit() || ch == b'.' {
            let start = self.pos;
            while self
                .peek()
                .is_some_and(|c| c.is_ascii_digit() || c == b'.')
            {
                self.pos += 1;
            }
            let s = std::str::from_utf8(&self.bytes[start..self.pos]).ok()?;
            return s.parse::<f64>().ok();
        }
        // 函数 / 常量
        if ch.is_ascii_alphabetic() {
            let start = self.pos;
            while self.peek().is_some_and(|c| c.is_ascii_alphanumeric()) {
                self.pos += 1;
            }
            let ident = std::str::from_utf8(&self.bytes[start..self.pos])
                .ok()?
                .to_ascii_lowercase();
            match ident.as_str() {
                "pi" => return Some(std::f64::consts::PI),
                "e" => return Some(std::f64::consts::E),
                _ => {}
            }
            self.skip_ws();
            if self.peek() != Some(b'(') {
                return None;
            }
            self.pos += 1;
            let arg = self.parse_expr()?;
            self.skip_ws();
            if self.peek() != Some(b')') {
                return None;
            }
            self.pos += 1;
            return match ident.as_str() {
                "sqrt" => (arg >= 0.0).then(|| arg.sqrt()),
                "abs" => Some(arg.abs()),
                "sin" => Some(arg.sin()),
                "cos" => Some(arg.cos()),
                "tan" => Some(arg.tan()),
                "log" => (arg > 0.0).then(|| arg.log10()),
                "ln" => (arg > 0.0).then(|| arg.ln()),
                "round" => Some(arg.round()),
                "floor" => Some(arg.floor()),
                "ceil" => Some(arg.ceil()),
                _ => None,
            };
        }
        None
    }
}
