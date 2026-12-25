use crate::native::win32;
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::UI::Input::Ime::{
    ImmGetCompositionStringW, ImmGetContext, ImmReleaseContext, ImmSetCandidateWindow,
    ImmSetCompositionWindow, CANDIDATEFORM, CFS_CANDIDATEPOS, CFS_POINT, COMPOSITIONFORM,
    GCS_COMPSTR, GCS_RESULTSTR,
};

/// 原生自绘输入框状态（完整支持 UTF-16 光标、全选、剪贴板快捷键与 Win32 中文 IME 组合输入）。
#[derive(Debug, Default, Clone)]
pub struct TextInputState {
    pub text: String,
    /// 以 char 索引计的光标位置。
    pub caret: usize,
    /// 选区另一端 char 索引；`None` 表示无选区。
    pub sel_anchor: Option<usize>,
    /// 正在输入的中文 IME 拼音组合串。
    pub ime_comp: String,
}

impl TextInputState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn char_len(&self) -> usize {
        self.text.chars().count()
    }

    pub fn clear(&mut self) {
        self.text.clear();
        self.caret = 0;
        self.sel_anchor = None;
        self.ime_comp.clear();
    }

    pub fn set_text(&mut self, s: &str) {
        self.text = s.to_string();
        self.caret = self.char_len();
        self.sel_anchor = None;
        self.ime_comp.clear();
    }

    pub fn select_all(&mut self) {
        if self.text.is_empty() {
            self.sel_anchor = None;
            self.caret = 0;
        } else {
            self.sel_anchor = Some(0);
            self.caret = self.char_len();
        }
    }

    pub fn selection_range(&self) -> Option<(usize, usize)> {
        let a = self.sel_anchor?;
        if a == self.caret {
            None
        } else if a < self.caret {
            Some((a, self.caret))
        } else {
            Some((self.caret, a))
        }
    }

    pub fn selected_text(&self) -> Option<String> {
        let (s, e) = self.selection_range()?;
        Some(self.text.chars().skip(s).take(e - s).collect())
    }

    pub fn delete_selection(&mut self) -> bool {
        let Some((s, e)) = self.selection_range() else {
            return false;
        };
        let bs = char_to_byte(&self.text, s);
        let be = char_to_byte(&self.text, e);
        self.text.replace_range(bs..be, "");
        self.caret = s;
        self.sel_anchor = None;
        true
    }

    pub fn insert_str(&mut self, s: &str) {
        let clean: String = s.chars().filter(|&c| c != '\r' && c != '\n').collect();
        if clean.is_empty() {
            return;
        }
        self.delete_selection();
        let bpos = char_to_byte(&self.text, self.caret);
        self.text.insert_str(bpos, &clean);
        self.caret += clean.chars().count();
        self.sel_anchor = None;
    }

    pub fn insert_char(&mut self, ch: char) -> bool {
        if ch.is_control() {
            return false;
        }
        let mut buf = [0u8; 4];
        self.insert_str(ch.encode_utf8(&mut buf));
        true
    }

    pub fn backspace(&mut self) -> bool {
        if self.delete_selection() {
            return true;
        }
        if self.caret == 0 {
            return false;
        }
        let prev = self.caret - 1;
        let bs = char_to_byte(&self.text, prev);
        let be = char_to_byte(&self.text, self.caret);
        self.text.replace_range(bs..be, "");
        self.caret = prev;
        true
    }

    pub fn delete_forward(&mut self) -> bool {
        if self.delete_selection() {
            return true;
        }
        if self.caret >= self.char_len() {
            return false;
        }
        let bs = char_to_byte(&self.text, self.caret);
        let be = char_to_byte(&self.text, self.caret + 1);
        self.text.replace_range(bs..be, "");
        true
    }

    pub fn move_left(&mut self, extend_sel: bool) {
        if extend_sel {
            if self.sel_anchor.is_none() {
                self.sel_anchor = Some(self.caret);
            }
            self.caret = self.caret.saturating_sub(1);
        } else if let Some((s, _)) = self.selection_range() {
            self.caret = s;
            self.sel_anchor = None;
        } else {
            self.caret = self.caret.saturating_sub(1);
        }
    }

    pub fn move_right(&mut self, extend_sel: bool) {
        let len = self.char_len();
        if extend_sel {
            if self.sel_anchor.is_none() {
                self.sel_anchor = Some(self.caret);
            }
            self.caret = (self.caret + 1).min(len);
        } else if let Some((_, e)) = self.selection_range() {
            self.caret = e;
            self.sel_anchor = None;
        } else {
            self.caret = (self.caret + 1).min(len);
        }
    }

    pub fn move_home(&mut self, extend_sel: bool) {
        if extend_sel {
            if self.sel_anchor.is_none() {
                self.sel_anchor = Some(self.caret);
            }
        } else {
            self.sel_anchor = None;
        }
        self.caret = 0;
    }

    pub fn move_end(&mut self, extend_sel: bool) {
        if extend_sel {
            if self.sel_anchor.is_none() {
                self.sel_anchor = Some(self.caret);
            }
        } else {
            self.sel_anchor = None;
        }
        self.caret = self.char_len();
    }

    pub fn copy_selection(&self) {
        if let Some(s) = self.selected_text() {
            win32::copy_text_to_clipboard(&s);
        }
    }

    pub fn cut_selection(&mut self) -> bool {
        if let Some(s) = self.selected_text() {
            win32::copy_text_to_clipboard(&s);
            return self.delete_selection();
        }
        false
    }

    pub fn paste(&mut self) -> bool {
        if let Some(s) = win32::read_text_from_clipboard() {
            if !s.is_empty() {
                self.insert_str(&s);
                return true;
            }
        }
        false
    }

    /// 返回包含 IME 组合串的渲染文本，以及光标前文本（用于计算光标 X 坐标）。
    pub fn display_text_and_prefix(&self) -> (String, String) {
        let bpos = char_to_byte(&self.text, self.caret);
        let before = &self.text[..bpos];
        let after = &self.text[bpos..];
        let full = if self.ime_comp.is_empty() {
            self.text.clone()
        } else {
            format!("{before}{}{after}", self.ime_comp)
        };
        let prefix = if self.ime_comp.is_empty() {
            before.to_string()
        } else {
            format!("{before}{}", self.ime_comp)
        };
        (full, prefix)
    }

    /// 处理 `WM_IME_STARTCOMPOSITION` / `WM_IME_COMPOSITION`，将中文候选栏锚定在光标附近而不遮挡输入文字。
    pub fn position_ime_candidate(&self, hwnd: HWND, caret_px_x: i32, caret_px_y: i32) {
        unsafe {
            let himc = ImmGetContext(hwnd);
            if himc.0.is_null() {
                return;
            }
            let comp_form = COMPOSITIONFORM {
                dwStyle: CFS_POINT,
                ptCurrentPos: POINT {
                    x: caret_px_x,
                    y: caret_px_y,
                },
                rcArea: Default::default(),
            };
            let _ = ImmSetCompositionWindow(himc, &comp_form);

            let cand_form = CANDIDATEFORM {
                dwIndex: 0,
                dwStyle: CFS_CANDIDATEPOS,
                ptCurrentPos: POINT {
                    x: caret_px_x,
                    y: caret_px_y + 4,
                },
                rcArea: Default::default(),
            };
            let _ = ImmSetCandidateWindow(himc, &cand_form);
            let _ = ImmReleaseContext(hwnd, himc);
        }
    }

    /// 处理 `WM_IME_COMPOSITION`，返回 `true` 表示主文本内容发生变化需重新搜索。
    pub fn handle_ime_composition(&mut self, hwnd: HWND, lparam: isize) -> bool {
        let flags = lparam as u32;
        let mut changed = false;
        unsafe {
            let himc = ImmGetContext(hwnd);
            if himc.0.is_null() {
                return false;
            }
            if (flags & GCS_RESULTSTR.0) != 0 {
                if let Some(committed) = read_ime_str(himc, GCS_RESULTSTR.0) {
                    self.ime_comp.clear();
                    self.insert_str(&committed);
                    changed = true;
                }
            }
            if (flags & GCS_COMPSTR.0) != 0 {
                self.ime_comp = read_ime_str(himc, GCS_COMPSTR.0).unwrap_or_default();
            }
            let _ = ImmReleaseContext(hwnd, himc);
        }
        changed
    }
}

unsafe fn read_ime_str(himc: windows::Win32::UI::Input::Ime::HIMC, index: u32) -> Option<String> {
    let bytes = ImmGetCompositionStringW(himc, windows::Win32::UI::Input::Ime::IME_COMPOSITION_STRING(index), None, 0);
    if bytes <= 0 {
        return None;
    }
    let mut buf = vec![0u8; bytes as usize];
    let got = ImmGetCompositionStringW(
        himc,
        windows::Win32::UI::Input::Ime::IME_COMPOSITION_STRING(index),
        Some(buf.as_mut_ptr() as *mut _),
        bytes as u32,
    );
    if got <= 0 {
        return None;
    }
    let u16s: Vec<u16> = buf[..got as usize]
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();
    Some(String::from_utf16_lossy(&u16s))
}

fn char_to_byte(s: &str, char_idx: usize) -> usize {
    s.char_indices()
        .nth(char_idx)
        .map(|(b, _)| b)
        .unwrap_or(s.len())
}
