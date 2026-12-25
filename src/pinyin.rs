use windows::Win32::Globalization::WideCharToMultiByte;

/// GB2312 一级汉字拼音首字母区位边界表。
const GB_AREAS: &[(u16, char)] = &[
    (0xB0A1, 'a'),
    (0xB0C5, 'b'),
    (0xB2C1, 'c'),
    (0xB4EE, 'd'),
    (0xB6EA, 'e'),
    (0xB7A2, 'f'),
    (0xB8C1, 'g'),
    (0xB9FE, 'h'),
    (0xBBF7, 'j'),
    (0xBFA6, 'k'),
    (0xC0AC, 'l'),
    (0xC2E8, 'm'),
    (0xC4C3, 'n'),
    (0xC5B6, 'o'),
    (0xC5BE, 'p'),
    (0xC6DA, 'q'),
    (0xC8BB, 'r'),
    (0xC8F6, 's'),
    (0xCBFA, 't'),
    (0xCDDA, 'w'),
    (0xCEF4, 'x'),
    (0xD1B9, 'y'),
    (0xD4D1, 'z'),
];

/// 补充常用二级字及软件名高频汉字拼音首字母。
fn extra_initial(ch: char) -> Option<char> {
    match ch {
        '哔' => Some('b'),
        '哩' | '啰' => Some('l'),
        '讯' | '炫' => Some('x'),
        '钛' => Some('t'),
        '喵' => Some('m'),
        '钉' | '豆' => Some('d'),
        '飞' => Some('f'),
        '剪' => Some('j'),
        '映' | '元' | '曜' => Some('y'),
        '夸' | '克' => Some('k'),
        '搜' => Some('s'),
        '狗' => Some('g'),
        '包' | '宝' => Some('b'),
        '智' => Some('z'),
        '谱' => Some('p'),
        '骁' => Some('x'),
        '龙' => Some('l'),
        '启' => Some('q'),
        _ => None,
    }
}

/// 获取单个字符对应的拼音首字母（ASCII 字母数字返回小写，中文返回首字母，其他返回 None）。
pub fn char_initial(ch: char) -> Option<char> {
    if ch.is_ascii_lowercase() || ch.is_ascii_digit() {
        return Some(ch);
    }
    if ch.is_ascii_uppercase() {
        return Some(ch.to_ascii_lowercase());
    }
    if let Some(m) = extra_initial(ch) {
        return Some(m);
    }
    if ('\u{4E00}'..='\u{9FFF}').contains(&ch) {
        return gb_initial(ch);
    }
    None
}

fn gb_initial(ch: char) -> Option<char> {
    let mut utf16 = [0u16; 2];
    let encoded = ch.encode_utf16(&mut utf16);
    let mut buf = [0u8; 4];
    let len = unsafe { WideCharToMultiByte(936, 0, encoded, Some(&mut buf), None, None) };
    if len != 2 {
        return None;
    }
    let code = ((buf[0] as u16) << 8) | (buf[1] as u16);
    if !(0xB0A1..=0xD7F9).contains(&code) {
        return None;
    }
    let mut res = 'a';
    for &(start, letter) in GB_AREAS {
        if code >= start {
            res = letter;
        } else {
            break;
        }
    }
    Some(res)
}

/// 提取字符串的拼音首字母序列（英文与数字原样保留小写）。
pub fn get_initials(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        if let Some(c) = char_initial(ch) {
            out.push(c);
        }
    }
    out
}

/// 综合计算标题、拼音首字母与附加关键词对查询词的匹配分（0 表示不匹配）。
pub fn match_score(query: &str, title: &str, pinyin_initials: Option<&str>, keywords: Option<&str>) -> i32 {
    let q = query.trim();
    if q.is_empty() {
        return 0;
    }
    let q_lower = q.to_lowercase();
    let title_lower = title.to_lowercase();

    // 1. 标题直接匹配（完全相等 > 前缀 > 子串）
    if title_lower == q_lower {
        return 1000;
    }
    if title_lower.starts_with(&q_lower) {
        return 920 - (title.chars().count().min(100) as i32);
    }
    if let Some(byte_pos) = title_lower.find(&q_lower) {
        let char_pos = title_lower[..byte_pos].chars().count();
        return (760 - (char_pos as i32 * 4) - (title.chars().count() as i32)).max(420);
    }

    // 2. 拼音首字母匹配（仅当查询是纯字母数字时更精准）
    if q.chars().all(|c| c.is_ascii_alphanumeric() || c.is_whitespace()) {
        let q_compact: String = q_lower.chars().filter(|c| !c.is_whitespace()).collect();
        if !q_compact.is_empty() {
            let owned;
            let initials = match pinyin_initials {
                Some(s) if !s.is_empty() => s,
                _ => {
                    owned = get_initials(title);
                    owned.as_str()
                }
            };
            if initials == q_compact {
                return 860;
            }
            if initials.starts_with(&q_compact) {
                return 740 - (initials.len().min(60) as i32);
            }
            if let Some(pos) = initials.find(&q_compact) {
                return (620 - (pos as i32 * 5)).max(360);
            }
        }
    }

    // 3. 附加关键词匹配
    if let Some(kw) = keywords {
        let kw_lower = kw.to_lowercase();
        for token in kw_lower.split_whitespace() {
            if token == q_lower {
                return 700;
            }
            if token.starts_with(&q_lower) {
                return 560;
            }
        }
        if kw_lower.contains(&q_lower) {
            return 440;
        }
    }

    // 4. 多词空格分词全命中
    let tokens: Vec<&str> = q_lower.split_whitespace().collect();
    if tokens.len() > 1 {
        let haystack = match keywords {
            Some(kw) => format!("{title_lower} {}", kw.to_lowercase()),
            None => title_lower.clone(),
        };
        if tokens.iter().all(|t| haystack.contains(t)) {
            return 520;
        }
    }

    // 5. 标题按顺序子序列模糊匹配
    if is_subsequence(&q_lower, &title_lower) && q_lower.chars().count() >= 2 {
        return 300;
    }

    0
}

fn is_subsequence(needle: &str, haystack: &str) -> bool {
    let mut h = haystack.chars();
    for nc in needle.chars() {
        let mut found = false;
        for hc in h.by_ref() {
            if hc == nc {
                found = true;
                break;
            }
        }
        if !found {
            return false;
        }
    }
    true
}

/// 返回标题中需要高亮的 UTF-16 字符区间 `(start_u16, length_u16)`（供 DirectWrite 直接调用）。
/// 同时支持大小写不敏感子串、多词空格分词与拼音首字母定位汉字。
pub fn find_highlight_utf16_ranges(text: &str, query: &str) -> Vec<(u32, u32)> {
    let q = query.trim();
    if text.is_empty() || q.is_empty() {
        return Vec::new();
    }

    let chars: Vec<char> = text.chars().collect();
    let lower_chars: Vec<char> = chars
        .iter()
        .map(|c| c.to_lowercase().next().unwrap_or(*c))
        .collect();

    // 预计算每个 char 对应的 UTF-16 起始偏移
    let mut u16_offsets = Vec::with_capacity(chars.len() + 1);
    let mut acc = 0u32;
    for &c in &chars {
        u16_offsets.push(acc);
        acc += c.len_utf16() as u32;
    }
    u16_offsets.push(acc);

    let mut char_ranges: Vec<(usize, usize)> = Vec::new();

    // 按空格拆词进行直接子串匹配
    for raw_tok in q.split_whitespace() {
        let tok: Vec<char> = raw_tok.to_lowercase().chars().collect();
        if tok.is_empty() {
            continue;
        }
        if tok.len() <= lower_chars.len() {
            let mut i = 0;
            while i + tok.len() <= lower_chars.len() {
                if lower_chars[i..i + tok.len()] == tok[..] {
                    char_ranges.push((i, i + tok.len()));
                    i += tok.len();
                } else {
                    i += 1;
                }
            }
        }
    }

    // 若直接匹配无命中，尝试按拼音首字母序列定位汉字
    if char_ranges.is_empty() && q.chars().all(|c| c.is_ascii_alphanumeric()) {
        let q_low: Vec<char> = q.to_lowercase().chars().collect();
        let mut init_chars: Vec<char> = Vec::with_capacity(chars.len());
        let mut init_to_orig: Vec<usize> = Vec::with_capacity(chars.len());
        for (idx, &ch) in chars.iter().enumerate() {
            if let Some(ic) = char_initial(ch) {
                init_chars.push(ic);
                init_to_orig.push(idx);
            }
        }
        if q_low.len() <= init_chars.len() {
            if let Some(pos) = (0..=init_chars.len() - q_low.len())
                .find(|&p| init_chars[p..p + q_low.len()] == q_low[..])
            {
                let start_c = init_to_orig[pos];
                let end_c = init_to_orig[pos + q_low.len() - 1] + 1;
                char_ranges.push((start_c, end_c));
            }
        }
    }

    if char_ranges.is_empty() {
        return Vec::new();
    }

    // 合并重叠/相邻区间并转为 UTF-16 offset + length
    char_ranges.sort_unstable();
    let mut merged: Vec<(usize, usize)> = Vec::new();
    for (s, e) in char_ranges {
        if let Some(last) = merged.last_mut() {
            if s <= last.1 {
                last.1 = last.1.max(e);
                continue;
            }
        }
        merged.push((s, e));
    }

    merged
        .into_iter()
        .map(|(s, e)| (u16_offsets[s], u16_offsets[e] - u16_offsets[s]))
        .collect()
}
