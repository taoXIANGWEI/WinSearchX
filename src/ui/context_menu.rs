use crate::native::win32;
use crate::skins::{Rgba, ThemePalette};
use crate::ui::d2d::{D2dSurface, HAlign, RectF, TextWeight, VAlign};
use std::sync::OnceLock;
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::ValidateRect;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_DOWN, VK_ESCAPE, VK_RETURN, VK_UP};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetWindowLongPtrW, LoadCursorW, PostMessageW,
    RegisterClassW, SetForegroundWindow, SetWindowLongPtrW, SetWindowPos, ShowWindow,
    CREATESTRUCTW, CS_HREDRAW, CS_VREDRAW, GWLP_USERDATA, HWND_TOPMOST, IDC_ARROW, SW_SHOWNOACTIVATE,
    SWP_NOACTIVATE, WM_ACTIVATE, WM_APP, WM_DESTROY, WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MOUSEMOVE, WM_NCCREATE, WM_PAINT, WNDCLASSW, WS_EX_LAYERED, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_POPUP,
};

pub const WM_CTX_MENU_SELECT: u32 = WM_APP + 510;
pub const WM_CTX_MENU_CLOSED: u32 = WM_APP + 511;
const WM_CTX_MENU_ACTIVATE: u32 = WM_APP + 512;

const ITEM_HEIGHT: f32 = 34.0;
const SEP_HEIGHT: f32 = 9.0;
const PAD_Y: f32 = 6.0;
const PAD_X: f32 = 6.0;

#[derive(Clone)]
pub struct ContextMenuItem {
    pub cmd_id: usize,
    pub title: String,
    pub glyph: &'static str,
    pub shortcut_hint: String,
    pub is_danger: bool,
    pub separator_before: bool,
}

/// 零嵌套消息循环的自绘 Fluent 悬浮操作菜单窗口（支持溢出主窗口边界、深浅皮肤自适应与键盘导航）。
pub struct ContextMenuWindow {
    hwnd: HWND,
    owner: HWND,
    row_idx: usize,
    pal: ThemePalette,
    items: Vec<ContextMenuItem>,
    item_rects: Vec<RectF>,
    hover_idx: Option<usize>,
    closing: bool,
    surface: Option<D2dSurface>,
    width_dip: f32,
    height_dip: f32,
}

static CTX_MENU_CLASS_INIT: OnceLock<()> = OnceLock::new();

impl ContextMenuWindow {
    pub fn open(
        owner: HWND,
        row_idx: usize,
        anchor_screen_px: POINT,
        pal: ThemePalette,
        items: Vec<ContextMenuItem>,
    ) -> Option<HWND> {
        if items.is_empty() {
            return None;
        }
        unsafe {
            let hinst = GetModuleHandleW(None).unwrap_or_default();
            let class_name = HSTRING::from("WinSearchX_CtxMenuWnd");
            CTX_MENU_CLASS_INIT.get_or_init(|| {
                let wc = WNDCLASSW {
                    style: CS_HREDRAW | CS_VREDRAW,
                    lpfnWndProc: Some(ctx_menu_wndproc),
                    hInstance: hinst.into(),
                    hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                    lpszClassName: PCWSTR(class_name.as_ptr()),
                    ..Default::default()
                };
                let _ = RegisterClassW(&wc);
            });

            let state = Box::new(Self {
                hwnd: HWND::default(),
                owner,
                row_idx,
                pal,
                items,
                item_rects: Vec::new(),
                hover_idx: None,
                closing: false,
                surface: None,
                width_dip: 212.0,
                height_dip: 100.0,
            });
            let raw = Box::into_raw(state);

            let Ok(hwnd) = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                PCWSTR(class_name.as_ptr()),
                PCWSTR::null(),
                WS_POPUP,
                anchor_screen_px.x,
                anchor_screen_px.y,
                220,
                160,
                owner,
                None,
                hinst,
                Some(raw as *const _),
            ) else {
                drop(Box::from_raw(raw));
                return None;
            };

            let this = &mut *raw;
            this.hwnd = hwnd;

            let dpi = win32::get_window_dpi_scale(owner).max(0.75);
            let mut surf = match D2dSurface::new(hwnd, 240, 200, dpi) {
                Ok(s) => s,
                Err(_) => {
                    let _ = DestroyWindow(hwnd);
                    return None;
                }
            };

            // 动态计算菜单宽高（DIP）
            let mut max_row_w = 180.0f32;
            let mut total_h = PAD_Y * 2.0;
            for item in &this.items {
                if item.separator_before {
                    total_h += SEP_HEIGHT;
                }
                let tw = surf.measure_text_width(&item.title, 12.8, TextWeight::Normal);
                let hw = if item.shortcut_hint.is_empty() {
                    0.0
                } else {
                    surf.measure_text_width(&item.shortcut_hint, 10.5, TextWeight::Normal) + 20.0
                };
                // 左内边距 + 图标区(36) + 标题 + 快捷键 + 右内边距(16)
                max_row_w = max_row_w.max(PAD_X * 2.0 + 36.0 + tw + hw + 18.0);
                total_h += ITEM_HEIGHT;
            }
            this.width_dip = max_row_w.clamp(204.0, 280.0);
            this.height_dip = total_h.max(46.0);

            let w_px = (this.width_dip * dpi).round().max(1.0) as i32;
            let h_px = (this.height_dip * dpi).round().max(1.0) as i32;
            let _ = surf.resize(w_px as u32, h_px as u32, dpi);
            this.surface = Some(surf);

            // 按当前显示器工作区贴边防溢出
            let wa = win32::cursor_monitor_work_area();
            let mut x = anchor_screen_px.x;
            let mut y = anchor_screen_px.y;
            if x + w_px > wa.right - 6 {
                x = (wa.right - w_px - 6).max(wa.left + 6);
            }
            if x < wa.left + 6 {
                x = wa.left + 6;
            }
            if y + h_px > wa.bottom - 6 {
                y = (anchor_screen_px.y - h_px - 36).max(wa.top + 6);
            }
            if y < wa.top + 6 {
                y = wa.top + 6;
            }

            let _ = SetWindowPos(hwnd, HWND_TOPMOST, x, y, w_px, h_px, SWP_NOACTIVATE);
            // 先绘后显且暂不抢焦点，避免同步触发主窗口 WM_ACTIVATE 时 menu_hwnd 尚未赋值
            this.render();
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            let _ = PostMessageW(hwnd, WM_CTX_MENU_ACTIVATE, WPARAM(0), LPARAM(0));
            Some(hwnd)
        }
    }

    fn render(&mut self) {
        let Some(mut surf) = self.surface.take() else {
            return;
        };
        let w = self.width_dip;
        let h = self.height_dip;
        let pal = self.pal;

        self.item_rects.clear();
        surf.begin_draw();

        // 高不透明度深/浅 Fluent 圆角卡片背景 + 柔和顶光与 1px 边框
        let root = RectF::new(0.5, 0.5, w - 1.0, h - 1.0);
        let bg = if pal.is_light {
            Rgba::from_hex("#F8F8FAFC")
        } else {
            Rgba::from_hex("#F51E222A")
        };
        let border = if pal.is_light {
            Rgba::from_hex("#22000000")
        } else {
            Rgba::from_hex("#2CFFFFFF")
        };
        let sep_color = if pal.is_light {
            Rgba::from_hex("#18000000")
        } else {
            Rgba::from_hex("#1FFFFFFF")
        };
        let hover_bg = if pal.is_light {
            Rgba::from_hex("#12000000")
        } else {
            Rgba::from_hex("#1CFFFFFF")
        };
        let danger_fg = if pal.is_light {
            Rgba::from_hex("#FFC42B1C")
        } else {
            Rgba::from_hex("#FFFF8A80")
        };

        surf.fill_rounded_rect(root, 10.0, bg);
        surf.fill_rounded_linear_grad(
            root,
            10.0,
            (0.0, 0.0),
            (0.0, 26.0),
            &[
                (
                    0.0,
                    Rgba::new(1.0, 1.0, 1.0, if pal.is_light { 0.35 } else { 0.08 }),
                ),
                (1.0, Rgba::TRANSPARENT),
            ],
        );
        surf.stroke_rounded_rect(root, 10.0, 1.0, border);

        let mut y = PAD_Y;
        for (i, item) in self.items.iter().enumerate() {
            if item.separator_before {
                let sy = y + SEP_HEIGHT * 0.5;
                surf.fill_rect(RectF::new(12.0, sy, w - 24.0, 1.0), sep_color);
                y += SEP_HEIGHT;
            }
            let rr = RectF::new(PAD_X, y, w - PAD_X * 2.0, ITEM_HEIGHT);
            self.item_rects.push(rr);

            if self.hover_idx == Some(i) {
                surf.fill_rounded_rect(rr, 6.0, hover_bg);
            }

            let fg = if item.is_danger {
                danger_fg
            } else {
                pal.primary_text
            };
            let icon_fg = if item.is_danger {
                danger_fg
            } else {
                pal.secondary_text
            };

            let icon_r = RectF::new(rr.x + 8.0, rr.y, 24.0, rr.h);
            surf.draw_glyph(item.glyph, icon_r, 13.5, icon_fg);

            let shortcut_w = if item.shortcut_hint.is_empty() {
                0.0
            } else {
                surf.measure_text_width(&item.shortcut_hint, 10.5, TextWeight::Normal) + 14.0
            };
            let title_r = RectF::new(
                rr.x + 36.0,
                rr.y,
                (rr.w - 46.0 - shortcut_w).max(40.0),
                rr.h,
            );
            surf.draw_text(
                &item.title,
                title_r,
                12.8,
                TextWeight::Normal,
                fg,
                HAlign::Left,
                VAlign::Center,
                false,
            );

            if !item.shortcut_hint.is_empty() {
                let sr = RectF::new(rr.right() - shortcut_w - 8.0, rr.y, shortcut_w, rr.h);
                surf.draw_text(
                    &item.shortcut_hint,
                    sr,
                    10.5,
                    TextWeight::Normal,
                    pal.muted_text,
                    HAlign::Right,
                    VAlign::Center,
                    false,
                );
            }

            y += ITEM_HEIGHT;
        }

        let _ = surf.end_draw();
        self.surface = Some(surf);
    }

    fn hit_test(&self, px_dip: f32, py_dip: f32) -> Option<usize> {
        self.item_rects
            .iter()
            .position(|r| r.contains(px_dip, py_dip))
    }

    fn activate_item(&mut self, idx: usize) {
        if self.closing {
            return;
        }
        let Some(item) = self.items.get(idx) else {
            return;
        };
        let cmd_id = item.cmd_id;
        let owner = self.owner;
        let row_idx = self.row_idx;
        let hwnd = self.hwnd;
        self.closing = true;
        unsafe {
            let _ = PostMessageW(
                owner,
                WM_CTX_MENU_SELECT,
                WPARAM(cmd_id),
                LPARAM(row_idx as isize),
            );
            let _ = DestroyWindow(hwnd);
        }
    }

    fn close_menu(&mut self, keep_owner: bool, refocus_owner: bool) {
        if self.closing {
            return;
        }
        let owner = self.owner;
        let row_idx = self.row_idx;
        let hwnd = self.hwnd;
        self.closing = true;
        unsafe {
            if refocus_owner {
                let _ = SetForegroundWindow(owner);
            }
            let _ = PostMessageW(
                owner,
                WM_CTX_MENU_CLOSED,
                WPARAM(if keep_owner { 1 } else { 0 }),
                LPARAM(row_idx as isize),
            );
            let _ = DestroyWindow(hwnd);
        }
    }
}

unsafe extern "system" fn ctx_menu_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_NCCREATE {
        let cs = &*(lparam.0 as *const CREATESTRUCTW);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }

    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut ContextMenuWindow;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let state = &mut *ptr;

    match msg {
        WM_CTX_MENU_ACTIVATE => {
            if !state.closing {
                let _ = SetForegroundWindow(hwnd);
            }
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            let _ = ValidateRect(hwnd, None);
            state.render();
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let dpi = state.surface.as_ref().map(|s| s.dpi_scale()).unwrap_or(1.0);
            let px = (lparam.0 & 0xFFFF) as i16 as f32 / dpi;
            let py = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / dpi;
            let next = state.hit_test(px, py);
            if next != state.hover_idx {
                state.hover_idx = next;
                state.render();
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN | WM_LBUTTONUP => {
            let dpi = state.surface.as_ref().map(|s| s.dpi_scale()).unwrap_or(1.0);
            let px = (lparam.0 & 0xFFFF) as i16 as f32 / dpi;
            let py = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / dpi;
            if let Some(i) = state.hit_test(px, py) {
                state.activate_item(i);
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            let vk = wparam.0 as u16;
            let count = state.items.len();
            if vk == VK_ESCAPE.0 {
                state.close_menu(true, true);
                return LRESULT(0);
            }
            if vk == VK_DOWN.0 && count > 0 {
                let next = match state.hover_idx {
                    Some(i) => (i + 1) % count,
                    None => 0,
                };
                state.hover_idx = Some(next);
                state.render();
                return LRESULT(0);
            }
            if vk == VK_UP.0 && count > 0 {
                let next = match state.hover_idx {
                    Some(i) => (i + count - 1) % count,
                    None => count - 1,
                };
                state.hover_idx = Some(next);
                state.render();
                return LRESULT(0);
            }
            if vk == VK_RETURN.0 {
                if let Some(i) = state.hover_idx {
                    state.activate_item(i);
                }
                return LRESULT(0);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_ACTIVATE => {
            let active = (wparam.0 & 0xFFFF) != 0;
            if !active && !state.closing {
                let new_fg = HWND(lparam.0 as *mut _);
                let to_owner = !new_fg.0.is_null() && new_fg == state.owner;
                state.close_menu(to_owner, false);
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            drop(Box::from_raw(ptr));
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
