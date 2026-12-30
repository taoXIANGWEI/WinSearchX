use crate::config::ConfigService;
use crate::models::AppConfig;
use crate::native::ntfs::{is_process_elevated, NtfsIndexStatus};
use crate::native::{everything, win32};
use crate::skins::{get_skin, Rgba, ALL_SKINS};
use crate::ui::d2d::{D2dSurface, HAlign, RectF, TextWeight, VAlign};
use std::sync::{Arc, OnceLock};
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::ValidateRect;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, VK_ESCAPE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetWindowLongPtrW, LoadCursorW, PostMessageW,
    RegisterClassW, SendMessageW, SetWindowLongPtrW, ShowWindow, CREATESTRUCTW, CS_HREDRAW,
    CS_VREDRAW, GWLP_USERDATA, HTCAPTION, IDC_ARROW, SW_SHOW, WM_APP, WM_CLOSE, WM_DESTROY,
    WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_NCCREATE, WM_NCLBUTTONDOWN,
    WM_ERASEBKGND, WM_PAINT, WM_SIZE, WNDCLASSW, WS_EX_LAYERED, WS_EX_TOPMOST, WS_POPUP,
};

pub const WM_SETTINGS_CLOSED: u32 = WM_APP + 301;

const WIN_W: f32 = 800.0;
const WIN_H: f32 = 660.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NavTab {
    Appearance,
    Shortcuts,
    Search,
    About,
}

#[derive(Debug, Clone)]
enum HitAction {
    Close,
    Cancel,
    Save,
    Nav(NavTab),
    ToggleLivePreview,
    SelectSkin(usize),
    OpacitySlider,
    OpenPersonalization,
    ToggleAutoAdapt,
    CycleLayoutMode,
    CycleAlignment,
    ToggleInterceptWinS,
    ToggleTakeoverStart,
    ToggleTakeoverTaskbar,
    ToggleStartWithWindows,
    CycleHotkey,
    CycleWebEngine,
    CycleFileEngine,
    CycleMaxFiles,
    RestartElevated,
    RebuildNtfs,
    StartEverything,
    RefreshApps,
    OpenTaskbarSettings,
    CreateShortcuts,
    OpenGitHub,
    OpenConfigDir,
}

struct HitZone {
    rect: RectF,
    action: HitAction,
}

pub struct SettingsCallbacks {
    pub on_applied: Arc<dyn Fn() + Send + Sync>,
    pub on_refresh_apps: Arc<dyn Fn() + Send + Sync>,
    pub on_rebuild_ntfs: Arc<dyn Fn() + Send + Sync>,
    pub ntfs_status: Arc<dyn Fn() -> NtfsIndexStatus + Send + Sync>,
    pub on_restart_elevated: Arc<dyn Fn() + Send + Sync>,
    pub on_live_preview_skin: Arc<dyn Fn(String, f64) + Send + Sync>,
    pub on_toggle_live_preview: Arc<dyn Fn(bool, HWND) + Send + Sync>,
}

pub struct SettingsWindow {
    hwnd: HWND,
    main_hwnd: HWND,
    config: ConfigService,
    callbacks: SettingsCallbacks,
    surface: Option<D2dSurface>,
    draft: AppConfig,
    original_skin: String,
    original_opacity: f64,
    active_tab: NavTab,
    live_preview: bool,
    saved: bool,
    dragging_slider: bool,
    slider_rect: RectF,
    hover_pos: (f32, f32),
    hits: Vec<HitZone>,
}

static SETTINGS_CLASS_INIT: OnceLock<()> = OnceLock::new();

impl SettingsWindow {
    pub fn open(
        main_hwnd: HWND,
        config: ConfigService,
        callbacks: SettingsCallbacks,
    ) -> Option<HWND> {
        unsafe {
            let hinst = GetModuleHandleW(None).unwrap_or_default();
            let class_name = HSTRING::from("WinSearchX_SettingsWnd");
            SETTINGS_CLASS_INIT.get_or_init(|| {
                let wc = WNDCLASSW {
                    style: CS_HREDRAW | CS_VREDRAW,
                    lpfnWndProc: Some(settings_wndproc),
                    hInstance: hinst.into(),
                    hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                    lpszClassName: PCWSTR(class_name.as_ptr()),
                    ..Default::default()
                };
                let _ = RegisterClassW(&wc);
            });

            let wa = win32::cursor_monitor_work_area();
            let dpi_guess = win32::get_window_dpi_scale(main_hwnd);
            let w_px = (WIN_W * dpi_guess).round() as i32;
            let h_px = (WIN_H * dpi_guess).round() as i32;
            let x = wa.left + ((wa.right - wa.left) - w_px) / 2;
            let y = wa.top + ((wa.bottom - wa.top) - h_px) / 2;

            let draft = config.get();
            let original_skin = draft.skin.clone();
            let original_opacity = draft.background_opacity;

            let state = Box::new(Self {
                hwnd: HWND::default(),
                main_hwnd,
                config,
                callbacks,
                surface: None,
                draft,
                original_skin,
                original_opacity,
                active_tab: NavTab::Appearance,
                live_preview: false,
                saved: false,
                dragging_slider: false,
                slider_rect: RectF::new(0.0, 0.0, 1.0, 1.0),
                hover_pos: (-1.0, -1.0),
                hits: Vec::new(),
            });
            let raw = Box::into_raw(state);

            let title = HSTRING::from("WinSearchX 设置");
            let Ok(hwnd) = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOPMOST,
                PCWSTR(class_name.as_ptr()),
                PCWSTR(title.as_ptr()),
                WS_POPUP,
                x,
                y,
                w_px,
                h_px,
                HWND::default(),
                None,
                hinst,
                Some(raw as *const _),
            ) else {
                drop(Box::from_raw(raw));
                return None;
            };

            let dpi = win32::get_window_dpi_scale(hwnd);
            (*raw).hwnd = hwnd;
            (*raw).surface = D2dSurface::new(hwnd, w_px.max(1) as u32, h_px.max(1) as u32, dpi).ok();
            (*raw).render();
            let _ = ShowWindow(hwnd, SW_SHOW);
            win32::force_foreground_window(hwnd);
            Some(hwnd)
        }
    }

    fn render(&mut self) {
        let Some(mut surf) = self.surface.take() else {
            return;
        };
        let dpi = surf.dpi_scale();
        let w = surf.width_px as f32 / dpi;
        let h = surf.height_px as f32 / dpi;

        self.hits.clear();
        surf.begin_draw();

        // 主卡片背景与圆角边框
        let root = RectF::new(1.0, 1.0, w - 2.0, h - 2.0);
        surf.fill_rounded_rect(root, 14.0, Rgba::from_hex("#F6181B21"));
        surf.stroke_rounded_rect(root, 14.0, 1.0, Rgba::from_hex("#3AFFFFFF"));

        // 1. 顶部标题栏
        let title_h = 60.0;
        surf.fill_rounded_rect(RectF::new(1.0, 1.0, w - 2.0, title_h), 14.0, Rgba::from_hex("#FF1D2028"));
        surf.fill_rect(RectF::new(1.0, title_h - 14.0, w - 2.0, 14.0), Rgba::from_hex("#FF1D2028"));
        surf.fill_rect(RectF::new(1.0, title_h, w - 2.0, 1.0), Rgba::from_hex("#24FFFFFF"));

        let icon_box = RectF::new(20.0, 14.0, 32.0, 32.0);
        surf.fill_rounded_rect(icon_box, 8.0, Rgba::from_hex("#FF254C73"));
        surf.stroke_rounded_rect(icon_box, 8.0, 1.0, Rgba::from_hex("#554CC2FF"));
        surf.draw_glyph("\u{E721}", icon_box, 14.0, Rgba::from_hex("#6CD2FF"));

        surf.draw_text("WinSearchX 设置", RectF::new(62.0, 11.0, 140.0, 22.0), 15.0, TextWeight::SemiBold, Rgba::from_hex("#FFFFFF"), HAlign::Left, VAlign::Center, false);
        let badge = RectF::new(192.0, 14.0, 48.0, 17.0);
        surf.fill_rounded_rect(badge, 5.0, Rgba::from_hex("#2D4CC2FF"));
        surf.stroke_rounded_rect(badge, 5.0, 1.0, Rgba::from_hex("#554CC2FF"));
        surf.draw_text("v0.6.0", badge, 10.0, TextWeight::SemiBold, Rgba::from_hex("#7CE0FF"), HAlign::Center, VAlign::Center, false);
        surf.draw_text("纯原生 Rust + 软件 Direct2D + 内置 NTFS MFT/USN · 零 D3D11 驱动依赖", RectF::new(62.0, 33.0, 480.0, 18.0), 11.0, TextWeight::Normal, Rgba::from_hex("#8E97A6"), HAlign::Left, VAlign::Center, false);

        let close_r = RectF::new(w - 48.0, 14.0, 32.0, 32.0);
        if close_r.contains(self.hover_pos.0, self.hover_pos.1) {
            surf.fill_rounded_rect(close_r, 7.0, Rgba::from_hex("#FFC42B1C"));
        }
        surf.draw_glyph("\u{E711}", close_r, 12.0, Rgba::from_hex("#DCE2EC"));
        self.hits.push(HitZone { rect: close_r, action: HitAction::Close });

        // 2. 底部操作栏
        let footer_h = 58.0;
        let footer_y = h - footer_h;
        surf.fill_rounded_rect(RectF::new(1.0, footer_y, w - 2.0, footer_h - 1.0), 14.0, Rgba::from_hex("#FF1D2028"));
        surf.fill_rect(RectF::new(1.0, footer_y, w - 2.0, 14.0), Rgba::from_hex("#FF1D2028"));
        surf.fill_rect(RectF::new(1.0, footer_y, w - 2.0, 1.0), Rgba::from_hex("#26FFFFFF"));

        surf.draw_text(
            "WinSearchX · Rust Native · Open Source (MIT) · taoXIANGWEI",
            RectF::new(20.0, footer_y, 400.0, footer_h),
            11.0,
            TextWeight::Normal,
            Rgba::from_hex("#7A8496"),
            HAlign::Left,
            VAlign::Center,
            false,
        );

        let cancel_r = RectF::new(w - 236.0, footer_y + 12.0, 88.0, 34.0);
        self.draw_btn(&mut surf, cancel_r, "取消", false);
        self.hits.push(HitZone { rect: cancel_r, action: HitAction::Cancel });

        let save_r = RectF::new(w - 138.0, footer_y + 12.0, 118.0, 34.0);
        self.draw_btn(&mut surf, save_r, "保存并应用", true);
        self.hits.push(HitZone { rect: save_r, action: HitAction::Save });

        // 3. 左侧导航栏
        let body_y = title_h + 1.0;
        let body_h = footer_y - body_y;
        let nav_w = 196.0;
        surf.fill_rect(RectF::new(1.0, body_y, nav_w, body_h), Rgba::from_hex("#FF171A21"));
        surf.fill_rect(RectF::new(nav_w + 1.0, body_y, 1.0, body_h), Rgba::from_hex("#20FFFFFF"));

        surf.draw_text("配置导航", RectF::new(20.0, body_y + 16.0, 150.0, 16.0), 11.0, TextWeight::SemiBold, Rgba::from_hex("#788292"), HAlign::Left, VAlign::Center, false);

        let navs = [
            (NavTab::Appearance, "\u{E790}", "外观与皮肤"),
            (NavTab::Shortcuts, "\u{E765}", "入口与快捷键"),
            (NavTab::Search, "\u{E721}", "搜索与引擎"),
            (NavTab::About, "\u{E946}", "关于 WinSearchX"),
        ];
        for (idx, (tab, glyph, label)) in navs.iter().enumerate() {
            let r = RectF::new(12.0, body_y + 42.0 + idx as f32 * 44.0, nav_w - 24.0, 38.0);
            let active = self.active_tab == *tab;
            let hover = r.contains(self.hover_pos.0, self.hover_pos.1);
            if active {
                surf.fill_rounded_rect(r, 8.0, Rgba::from_hex("#2DFFFFFF"));
                surf.fill_rounded_rect(RectF::new(r.x + 2.0, r.y + 11.0, 3.0, 16.0), 1.5, Rgba::from_hex("#FF4CC2FF"));
            } else if hover {
                surf.fill_rounded_rect(r, 8.0, Rgba::from_hex("#1DFFFFFF"));
            }
            let fg = if active || hover { Rgba::from_hex("#FFFFFF") } else { Rgba::from_hex("#B4BECB") };
            surf.draw_glyph(glyph, RectF::new(r.x + 12.0, r.y, 20.0, r.h), 13.5, fg);
            surf.draw_text(label, RectF::new(r.x + 40.0, r.y, r.w - 46.0, r.h), 13.0, if active { TextWeight::SemiBold } else { TextWeight::Normal }, fg, HAlign::Left, VAlign::Center, false);
            self.hits.push(HitZone { rect: r, action: HitAction::Nav(*tab) });
        }

        // 左下角联动预览开关卡片
        let live_card = RectF::new(12.0, body_y + body_h - 86.0, nav_w - 24.0, 72.0);
        surf.fill_rounded_rect(live_card, 10.0, Rgba::from_hex("#FF212630"));
        surf.stroke_rounded_rect(live_card, 10.0, 1.0, Rgba::from_hex("#30FFFFFF"));
        surf.draw_text("预览主窗口", RectF::new(live_card.x + 12.0, live_card.y + 12.0, 96.0, 20.0), 12.0, TextWeight::SemiBold, Rgba::from_hex("#EEF1F6"), HAlign::Left, VAlign::Center, false);
        let toggle_r = RectF::new(live_card.right() - 52.0, live_card.y + 11.0, 42.0, 22.0);
        self.draw_toggle(&mut surf, toggle_r, self.live_preview);
        self.hits.push(HitZone { rect: live_card, action: HitAction::ToggleLivePreview });
        surf.draw_text("桌面实时同步主面板换肤效果", RectF::new(live_card.x + 12.0, live_card.y + 40.0, live_card.w - 24.0, 22.0), 10.2, TextWeight::Normal, Rgba::from_hex("#8892A2"), HAlign::Left, VAlign::Center, true);

        // 4. 右侧分页内容区
        let cx = nav_w + 22.0;
        let cw = w - cx - 20.0;
        let cy = body_y + 16.0;

        match self.active_tab {
            NavTab::Appearance => self.render_appearance(&mut surf, cx, cy, cw),
            NavTab::Shortcuts => self.render_shortcuts(&mut surf, cx, cy, cw),
            NavTab::Search => self.render_search(&mut surf, cx, cy, cw),
            NavTab::About => self.render_about(&mut surf, cx, cy, cw),
        }

        let _ = surf.end_draw();
        self.surface = Some(surf);
    }

    fn render_appearance(&mut self, surf: &mut D2dSurface, x: f32, y: f32, w: f32) {
        let preset = get_skin(&self.draft.skin);
        let op = self.draft.background_opacity.clamp(0.15, 1.0);
        let pal = preset.build_palette(Some(op));

        // 实时迷你预览舞台
        let stage = RectF::new(x, y, w, 108.0);
        surf.fill_rounded_linear_grad(
            stage,
            12.0,
            (stage.x, stage.y),
            (stage.right(), stage.bottom()),
            &[
                (0.0, Rgba::from_hex("#FF164E63")),
                (0.52, Rgba::from_hex("#FF312E81")),
                (1.0, Rgba::from_hex("#FF0F766E")),
            ],
        );
        surf.stroke_rounded_rect(stage, 12.0, 1.0, Rgba::from_hex("#35FFFFFF"));
        surf.draw_text("LIVE PREVIEW · DESKTOP BACKDROP", RectF::new(stage.x, stage.y + 7.0, stage.w - 12.0, 14.0), 9.5, TextWeight::SemiBold, Rgba::from_hex("#66FFFFFF"), HAlign::Right, VAlign::Center, false);

        let mini = RectF::new(stage.x + (stage.w - 310.0) / 2.0, stage.y + 20.0, 310.0, 72.0);
        surf.fill_rounded_linear_grad(
            mini,
            11.0,
            (mini.x, mini.y),
            (mini.right(), mini.bottom()),
            &[
                (0.0, pal.root_start),
                (1.0, pal.root_end.unwrap_or(pal.root_start)),
            ],
        );
        surf.stroke_rounded_rect(mini, 11.0, 1.0, pal.root_border);
        let msb = RectF::new(mini.x + 11.0, mini.y + 9.0, mini.w - 22.0, 24.0);
        surf.fill_rounded_rect(msb, 7.0, pal.search_box_bg);
        surf.stroke_rounded_rect(msb, 7.0, 1.0, pal.search_box_border);
        surf.draw_glyph("\u{E721}", RectF::new(msb.x + 6.0, msb.y, 16.0, msb.h), 10.0, pal.accent);
        surf.draw_text("搜索应用、文件或 #4CC2FF...", RectF::new(msb.x + 25.0, msb.y, msb.w - 30.0, msb.h), 10.5, TextWeight::Normal, pal.placeholder, HAlign::Left, VAlign::Center, false);
        let mrow = RectF::new(mini.x + 11.0, mini.y + 39.0, mini.w - 22.0, 24.0);
        surf.fill_rounded_rect(mrow, 6.0, pal.selected_bg);
        surf.draw_text(
            &format!("{} · {}", preset.display_name, if preset.is_light { "浅色主题" } else { "深色主题" }),
            RectF::new(mrow.x + 8.0, mrow.y, mrow.w - 50.0, mrow.h),
            11.0,
            TextWeight::SemiBold,
            pal.primary_text,
            HAlign::Left,
            VAlign::Center,
            false,
        );
        surf.draw_text(
            &format!("{:.0}%", op * 100.0),
            RectF::new(mrow.right() - 44.0, mrow.y, 38.0, mrow.h),
            10.5,
            TextWeight::SemiBold,
            pal.accent_text,
            HAlign::Right,
            VAlign::Center,
            false,
        );

        // 卡片 A：8 套皮肤 + 透明度滑块
        let card_a = RectF::new(x, y + 120.0, w, 244.0);
        self.draw_card(surf, card_a);
        surf.draw_text("主题材质皮肤（深浅 8 套预设）", RectF::new(card_a.x + 18.0, card_a.y + 12.0, 260.0, 20.0), 13.5, TextWeight::SemiBold, Rgba::from_hex("#4CC2FF"), HAlign::Left, VAlign::Center, false);
        surf.draw_text("点击卡片立即预览", RectF::new(card_a.right() - 140.0, card_a.y + 12.0, 122.0, 20.0), 11.0, TextWeight::Normal, Rgba::from_hex("#8892A2"), HAlign::Right, VAlign::Center, false);

        let gap = 8.0;
        let cw_card = (card_a.w - 36.0 - gap * 3.0) / 4.0;
        let ch_card = 66.0;
        for (i, skin) in ALL_SKINS.iter().enumerate() {
            let col = (i % 4) as f32;
            let row = (i / 4) as f32;
            let sr = RectF::new(
                card_a.x + 18.0 + col * (cw_card + gap),
                card_a.y + 40.0 + row * (ch_card + 8.0),
                cw_card,
                ch_card,
            );
            let selected = self.draft.skin.eq_ignore_ascii_case(skin.id);
            let hover = sr.contains(self.hover_pos.0, self.hover_pos.1);
            let bg = if selected {
                Rgba::from_hex("#FF203E5C")
            } else if hover {
                Rgba::from_hex("#FF323946")
            } else {
                Rgba::from_hex("#FF292E38")
            };
            let bd = if selected {
                Rgba::from_hex("#FF4CC2FF")
            } else {
                Rgba::from_hex("#FF3B4250")
            };
            surf.fill_rounded_rect(sr, 8.0, bg);
            surf.stroke_rounded_rect(sr, 8.0, if selected { 1.4 } else { 1.0 }, bd);
            let swatch = RectF::new(sr.x + 7.0, sr.y + 7.0, sr.w - 14.0, 22.0);
            surf.fill_rounded_rect(swatch, 5.0, Rgba::from_hex(skin.preview_swatch));
            surf.stroke_rounded_rect(swatch, 5.0, 0.8, Rgba::from_hex("#44FFFFFF"));
            surf.draw_text(skin.display_name, RectF::new(sr.x + 7.0, sr.y + 33.0, sr.w - 14.0, 15.0), 11.0, TextWeight::SemiBold, Rgba::from_hex("#F0F4F8"), HAlign::Left, VAlign::Center, false);
            surf.draw_text(skin.short_desc, RectF::new(sr.x + 7.0, sr.y + 49.0, sr.w - 14.0, 13.0), 9.5, TextWeight::Normal, Rgba::from_hex("#8E97A6"), HAlign::Left, VAlign::Center, false);
            self.hits.push(HitZone { rect: sr, action: HitAction::SelectSkin(i) });
        }

        // 不透明度滑块
        let sy = card_a.y + 194.0;
        surf.draw_text("背景不透明度：", RectF::new(card_a.x + 18.0, sy, 98.0, 24.0), 12.2, TextWeight::Normal, Rgba::from_hex("#DCE2EC"), HAlign::Left, VAlign::Center, false);
        let track = RectF::new(card_a.x + 116.0, sy + 9.0, card_a.w - 186.0, 6.0);
        let hit_slider = RectF::new(track.x - 6.0, sy - 4.0, track.w + 12.0, 32.0);
        self.slider_rect = track;
        let t = ((op - 0.15) / 0.85).clamp(0.0, 1.0) as f32;
        surf.fill_rounded_rect(track, 3.0, Rgba::from_hex("#FF3A414E"));
        surf.fill_rounded_rect(RectF::new(track.x, track.y, (track.w * t).max(6.0), track.h), 3.0, Rgba::from_hex("#FF4CC2FF"));
        let thumb_x = track.x + track.w * t;
        surf.fill_circle(thumb_x, track.y + 3.0, 8.5, Rgba::from_hex("#FF4CC2FF"));
        surf.fill_circle(thumb_x, track.y + 3.0, 5.0, Rgba::from_hex("#FFFFFFFF"));
        surf.draw_text(&format!("{:.0}%", op * 100.0), RectF::new(card_a.right() - 62.0, sy, 44.0, 24.0), 12.5, TextWeight::SemiBold, Rgba::from_hex("#7CE0FF"), HAlign::Right, VAlign::Center, false);
        self.hits.push(HitZone { rect: hit_slider, action: HitAction::OpacitySlider });

        if !win32::is_system_transparency_enabled() {
            let hint_r = RectF::new(card_a.x + 18.0, card_a.y + 220.0, card_a.w - 36.0, 18.0);
            surf.draw_text("提示：系统透明效果已关闭，本程序通过 UpdateLayeredWindow 仍支持真逐像素透明。", RectF::new(hint_r.x, hint_r.y, hint_r.w - 92.0, hint_r.h), 10.5, TextWeight::Normal, Rgba::from_hex("#F2D98D"), HAlign::Left, VAlign::Center, false);
            let link_r = RectF::new(hint_r.right() - 88.0, hint_r.y, 88.0, hint_r.h);
            surf.draw_text("打开系统透明 →", link_r, 10.5, TextWeight::SemiBold, Rgba::from_hex("#7CE0FF"), HAlign::Right, VAlign::Center, false);
            self.hits.push(HitZone { rect: link_r, action: HitAction::OpenPersonalization });
        }

        // 卡片 B：布局模式与窗口定位
        let card_b = RectF::new(x, y + 376.0, w, 134.0);
        self.draw_card(surf, card_b);
        surf.draw_text("窗口弹出与布局形态", RectF::new(card_b.x + 18.0, card_b.y + 12.0, 260.0, 20.0), 13.5, TextWeight::SemiBold, Rgba::from_hex("#4CC2FF"), HAlign::Left, VAlign::Center, false);

        self.draw_toggle_row(
            surf,
            RectF::new(card_b.x + 18.0, card_b.y + 38.0, card_b.w - 36.0, 28.0),
            "自动适配开始菜单高度与宽度",
            self.draft.auto_adapt_start_menu_size,
            HitAction::ToggleAutoAdapt,
        );

        let layout_label = if self.draft.layout_mode.eq_ignore_ascii_case("ClassicLaunchpad") {
            "经典启动台模式（5 列应用网格 + 双栏预览）"
        } else {
            "Win11 26H2 双形态极简（底框浮窗 / 开始极简大面板）"
        };
        self.draw_selector_row(
            surf,
            RectF::new(card_b.x + 18.0, card_b.y + 70.0, card_b.w - 36.0, 28.0),
            "界面布局模式：",
            layout_label,
            HitAction::CycleLayoutMode,
        );

        let align_label = match self.draft.panel_alignment.as_str() {
            "Left" => "左下贴合任务栏",
            "Center" => "中下贴合任务栏",
            "ScreenCenter" => "屏幕中央悬浮",
            _ => "自动跟随任务栏（左对齐/居中自适应）",
        };
        self.draw_selector_row(
            surf,
            RectF::new(card_b.x + 18.0, card_b.y + 101.0, card_b.w - 36.0, 28.0),
            "面板弹出位置：",
            align_label,
            HitAction::CycleAlignment,
        );
    }

    fn render_shortcuts(&mut self, surf: &mut D2dSurface, x: f32, y: f32, w: f32) {
        let card = RectF::new(x, y, w, 290.0);
        self.draw_card(surf, card);
        surf.draw_text("系统入口接管与热键", RectF::new(card.x + 18.0, card.y + 14.0, 260.0, 22.0), 14.0, TextWeight::SemiBold, Rgba::from_hex("#4CC2FF"), HAlign::Left, VAlign::Center, false);

        self.draw_toggle_row(surf, RectF::new(card.x + 18.0, card.y + 48.0, card.w - 36.0, 38.0), "接管系统 Win + S 快捷键（零注入，不影响 Win+Shift+S）", self.draft.intercept_win_s, HitAction::ToggleInterceptWinS);
        self.draw_toggle_row(surf, RectF::new(card.x + 18.0, card.y + 92.0, card.w - 36.0, 38.0), "接管开始菜单顶部搜索栏点击（弹出极简大面板）", self.draft.auto_takeover_system_search, HitAction::ToggleTakeoverStart);
        self.draw_toggle_row(surf, RectF::new(card.x + 18.0, card.y + 136.0, card.w - 36.0, 38.0), "接管任务栏原生搜索图标 / 搜索框点击", self.draft.takeover_taskbar_search, HitAction::ToggleTakeoverTaskbar);
        self.draw_toggle_row(surf, RectF::new(card.x + 18.0, card.y + 180.0, card.w - 36.0, 38.0), "随 Windows 登录自动启动", self.draft.start_with_windows, HitAction::ToggleStartWithWindows);

        self.draw_selector_row(
            surf,
            RectF::new(card.x + 18.0, card.y + 232.0, card.w - 36.0, 32.0),
            "备用全局快捷键：",
            &format!("{}   （点击切换）", self.draft.hotkey),
            HitAction::CycleHotkey,
        );
    }

    fn render_search(&mut self, surf: &mut D2dSurface, x: f32, y: f32, w: f32) {
        let card1 = RectF::new(x, y, w, 174.0);
        self.draw_card(surf, card1);
        surf.draw_text("搜索行为与引擎策略", RectF::new(card1.x + 18.0, card1.y + 14.0, 260.0, 22.0), 14.0, TextWeight::SemiBold, Rgba::from_hex("#4CC2FF"), HAlign::Left, VAlign::Center, false);

        let file_engine_label = match self.draft.file_search_engine.as_str() {
            "NtfsBuiltin" => "仅内置 NTFS MFT / USN（管理员零依赖全盘秒搜）",
            "Everything" => "优先 Everything IPC（兼容外部 Everything）",
            "DirectoryIndex" => "仅原生常用目录索引（免管理员轻量模式）",
            _ => "自动（内置 NTFS MFT → Everything → 常用目录）",
        };
        self.draw_selector_row(surf, RectF::new(card1.x + 18.0, card1.y + 46.0, card1.w - 36.0, 32.0), "文件搜索引擎：", file_engine_label, HitAction::CycleFileEngine);
        self.draw_selector_row(surf, RectF::new(card1.x + 18.0, card1.y + 86.0, card1.w - 36.0, 32.0), "默认网页搜索引擎：", &self.draft.web_search_engine.clone(), HitAction::CycleWebEngine);
        self.draw_selector_row(surf, RectF::new(card1.x + 18.0, card1.y + 126.0, card1.w - 36.0, 32.0), "文件最大展示条数：", &format!("{} 条", self.draft.max_file_results), HitAction::CycleMaxFiles);

        // 内置 NTFS MFT / USN 引擎状态卡
        let card_ntfs = RectF::new(x, y + 188.0, w, 122.0);
        self.draw_card(surf, card_ntfs);
        surf.draw_text("内置 NTFS MFT / USN 全盘秒搜（彻底替代 Everything）", RectF::new(card_ntfs.x + 18.0, card_ntfs.y + 14.0, 420.0, 22.0), 13.5, TextWeight::SemiBold, Rgba::from_hex("#4CC2FF"), HAlign::Left, VAlign::Center, false);
        let ntfs_status = (self.callbacks.ntfs_status)();
        let ntfs_text = match ntfs_status {
            NtfsIndexStatus::Ready { volume_count, entry_count } => {
                format!("已就绪：已索引 {volume_count} 个 NTFS 卷，共 {entry_count} 条文件/目录（USN 日志实时同步中）。")
            }
            NtfsIndexStatus::Indexing { volume_count } => {
                format!("正在后台扫描 {volume_count} 个 NTFS 卷的 MFT 主文件表...")
            }
            NtfsIndexStatus::NeedsElevation { volume_count } => {
                format!("检测到 {volume_count} 个 NTFS 卷；读取 MFT/USN 需要管理员权限，可点击下方按钮通过系统 UAC 一键启用。")
            }
            NtfsIndexStatus::Unavailable(reason) => format!("当前不可用：{reason}"),
            NtfsIndexStatus::Idle => "正在初始化 NTFS 卷检测...".to_string(),
        };
        surf.draw_text(&ntfs_text, RectF::new(card_ntfs.x + 18.0, card_ntfs.y + 42.0, card_ntfs.w - 36.0, 34.0), 11.8, TextWeight::Normal, Rgba::from_hex("#C8D0DC"), HAlign::Left, VAlign::Center, true);
        if is_process_elevated() {
            let rn = RectF::new(card_ntfs.x + 18.0, card_ntfs.y + 80.0, 178.0, 30.0);
            self.draw_btn(surf, rn, "重建内置 NTFS 索引", false);
            self.hits.push(HitZone { rect: rn, action: HitAction::RebuildNtfs });
        } else {
            let re = RectF::new(card_ntfs.x + 18.0, card_ntfs.y + 80.0, 268.0, 30.0);
            self.draw_btn(surf, re, "以管理员身份重启并启用全盘秒搜", true);
            self.hits.push(HitZone { rect: re, action: HitAction::RestartElevated });
        }

        let card2 = RectF::new(x, y + 324.0, w, 174.0);
        self.draw_card(surf, card2);
        surf.draw_text("Everything 兼容与任务栏管理", RectF::new(card2.x + 18.0, card2.y + 14.0, 280.0, 22.0), 13.5, TextWeight::SemiBold, Rgba::from_hex("#4CC2FF"), HAlign::Left, VAlign::Center, false);
        let (avail, loaded) = everything::is_available();
        let status = if avail && loaded {
            "已检测到桌面版 Everything IPC，可与内置引擎无缝切换。"
        } else if avail {
            "已检测到 Everything 窗口，数据库正在加载中..."
        } else if everything::find_installed_everything_exe().is_some() {
            "未检测到运行中的 Everything IPC 窗口，可按需后台拉起。"
        } else {
            "未安装 Everything；使用上方内置 NTFS MFT/USN 即可独立完成全盘秒搜。"
        };
        surf.draw_text(status, RectF::new(card2.x + 18.0, card2.y + 42.0, card2.w - 36.0, 34.0), 11.8, TextWeight::Normal, Rgba::from_hex("#C8D0DC"), HAlign::Left, VAlign::Center, true);

        let b1 = RectF::new(card2.x + 18.0, card2.y + 86.0, 178.0, 32.0);
        self.draw_btn(surf, b1, "后台启动 Everything", false);
        self.hits.push(HitZone { rect: b1, action: HitAction::StartEverything });

        let b2 = RectF::new(card2.x + 206.0, card2.y + 86.0, 128.0, 32.0);
        self.draw_btn(surf, b2, "刷新应用索引", false);
        self.hits.push(HitZone { rect: b2, action: HitAction::RefreshApps });

        let b3 = RectF::new(card2.x + 18.0, card2.y + 128.0, 146.0, 32.0);
        self.draw_btn(surf, b3, "打开任务栏设置", false);
        self.hits.push(HitZone { rect: b3, action: HitAction::OpenTaskbarSettings });

        let b4 = RectF::new(card2.x + 174.0, card2.y + 128.0, 198.0, 32.0);
        self.draw_btn(surf, b4, "生成桌面/开始菜单快捷方式", false);
        self.hits.push(HitZone { rect: b4, action: HitAction::CreateShortcuts });
    }

    fn render_about(&mut self, surf: &mut D2dSurface, x: f32, y: f32, w: f32) {
        let card1 = RectF::new(x, y, w, 152.0);
        self.draw_card(surf, card1);
        surf.draw_text("WinSearchX v0.6.0 (纯原生 Rust 超轻量 + 内置 NTFS 版)", RectF::new(card1.x + 18.0, card1.y + 16.0, card1.w - 36.0, 22.0), 15.0, TextWeight::SemiBold, Rgba::from_hex("#4CC2FF"), HAlign::Left, VAlign::Center, false);
        surf.draw_text(
            "专为企业终端安全/加密环境打造的极轻量纯原生 Windows 11 搜索替代品。基于 Rust + Win32 + 软件 Direct2D + UpdateLayeredWindow + 内置 NTFS MFT/USN 构建，零 D3D11 驱动依赖、零 .NET 运行时、零 WebView2、零 explorer.exe DLL 注入。",
            RectF::new(card1.x + 18.0, card1.y + 46.0, card1.w - 36.0, 48.0),
            12.2,
            TextWeight::Normal,
            Rgba::from_hex("#CFD6E0"),
            HAlign::Left,
            VAlign::Center,
            true,
        );
        let b1 = RectF::new(card1.x + 18.0, card1.y + 104.0, 166.0, 32.0);
        self.draw_btn(surf, b1, "访问 GitHub 开源仓库", false);
        self.hits.push(HitZone { rect: b1, action: HitAction::OpenGitHub });
        let b2 = RectF::new(card1.x + 194.0, card1.y + 104.0, 166.0, 32.0);
        self.draw_btn(surf, b2, "打开配置与日志目录", false);
        self.hits.push(HitZone { rect: b2, action: HitAction::OpenConfigDir });

        let card2 = RectF::new(x, y + 166.0, w, 168.0);
        self.draw_card(surf, card2);
        surf.draw_text("快捷键与效率技巧速查", RectF::new(card2.x + 18.0, card2.y + 14.0, 240.0, 22.0), 14.0, TextWeight::SemiBold, Rgba::from_hex("#4CC2FF"), HAlign::Left, VAlign::Center, false);
        let tips = [
            "• Win + S / Alt + S：呼出或隐藏 WinSearchX 紧凑浮窗",
            "• 点击开始菜单顶部搜索栏：自动接管并弹出极简大面板",
            "• Alt + ← 或左上角箭头：返回原 Windows 开始菜单",
            "• Ctrl + Enter：执行右侧推荐副动作（如管理员运行 / 打开目录）",
            "• 输入数学式或 #HEX 色值（如 #4CC2FF / sqrt(144)+8）：即时预览结果",
        ];
        for (i, line) in tips.iter().enumerate() {
            surf.draw_text(line, RectF::new(card2.x + 18.0, card2.y + 44.0 + i as f32 * 22.0, card2.w - 36.0, 20.0), 12.0, TextWeight::Normal, Rgba::from_hex("#DCE2EC"), HAlign::Left, VAlign::Center, false);
        }
    }

    fn draw_card(&self, surf: &mut D2dSurface, rect: RectF) {
        surf.fill_rounded_rect(rect, 12.0, Rgba::from_hex("#FF21252D"));
        surf.stroke_rounded_rect(rect, 12.0, 1.0, Rgba::from_hex("#FF323844"));
    }

    fn draw_btn(&self, surf: &mut D2dSurface, rect: RectF, label: &str, primary: bool) {
        let hover = rect.contains(self.hover_pos.0, self.hover_pos.1);
        if primary {
            let c0 = if hover { "#FF1A8FE8" } else { "#FF0078D4" };
            let c1 = if hover { "#FF3AA5FA" } else { "#FF1A92F0" };
            surf.fill_rounded_linear_grad(
                rect,
                7.0,
                (rect.x, rect.y),
                (rect.right(), rect.bottom()),
                &[(0.0, Rgba::from_hex(c0)), (1.0, Rgba::from_hex(c1))],
            );
            surf.draw_text(label, rect, 12.5, TextWeight::SemiBold, Rgba::from_hex("#FFFFFF"), HAlign::Center, VAlign::Center, false);
        } else {
            let bg = if hover { "#FF3A414E" } else { "#FF2D323C" };
            let bd = if hover { "#FF586478" } else { "#FF404856" };
            surf.fill_rounded_rect(rect, 7.0, Rgba::from_hex(bg));
            surf.stroke_rounded_rect(rect, 7.0, 1.0, Rgba::from_hex(bd));
            surf.draw_text(label, rect, 12.0, TextWeight::Normal, Rgba::from_hex("#F0F4F8"), HAlign::Center, VAlign::Center, false);
        }
    }

    fn draw_toggle(&self, surf: &mut D2dSurface, rect: RectF, on: bool) {
        let bg = if on { "#FF0078D4" } else { "#FF353B47" };
        let bd = if on { "#FF4CC2FF" } else { "#FF4A5262" };
        surf.fill_rounded_rect(rect, rect.h / 2.0, Rgba::from_hex(bg));
        surf.stroke_rounded_rect(rect, rect.h / 2.0, 1.0, Rgba::from_hex(bd));
        let cx = if on { rect.right() - 11.0 } else { rect.x + 11.0 };
        surf.fill_circle(cx, rect.y + rect.h / 2.0, 6.8, Rgba::from_hex(if on { "#FFFFFFFF" } else { "#FFD8DEE9" }));
    }

    fn draw_toggle_row(&mut self, surf: &mut D2dSurface, rect: RectF, label: &str, on: bool, action: HitAction) {
        surf.draw_text(label, RectF::new(rect.x, rect.y, rect.w - 56.0, rect.h), 12.5, TextWeight::Normal, Rgba::from_hex("#EEF1F6"), HAlign::Left, VAlign::Center, false);
        let tr = RectF::new(rect.right() - 42.0, rect.y + (rect.h - 22.0) / 2.0, 42.0, 22.0);
        self.draw_toggle(surf, tr, on);
        self.hits.push(HitZone { rect, action });
    }

    fn draw_selector_row(&mut self, surf: &mut D2dSurface, rect: RectF, label: &str, value: &str, action: HitAction) {
        surf.draw_text(label, RectF::new(rect.x, rect.y, 128.0, rect.h), 12.2, TextWeight::Normal, Rgba::from_hex("#DCE2EC"), HAlign::Left, VAlign::Center, false);
        let box_r = RectF::new(rect.x + 132.0, rect.y, rect.w - 132.0, rect.h);
        let hover = box_r.contains(self.hover_pos.0, self.hover_pos.1);
        surf.fill_rounded_rect(box_r, 6.0, Rgba::from_hex(if hover { "#FF343B48" } else { "#FF2A2F39" }));
        surf.stroke_rounded_rect(box_r, 6.0, 1.0, Rgba::from_hex(if hover { "#FF5C6B82" } else { "#FF3E4656" }));
        surf.draw_text(value, RectF::new(box_r.x + 10.0, box_r.y, box_r.w - 30.0, box_r.h), 12.0, TextWeight::Normal, Rgba::from_hex("#F0F4F8"), HAlign::Left, VAlign::Center, false);
        surf.draw_glyph("\u{E70D}", RectF::new(box_r.right() - 24.0, box_r.y, 20.0, box_r.h), 10.0, Rgba::from_hex("#9AA3B2"));
        self.hits.push(HitZone { rect: box_r, action });
    }

    fn update_slider_from_x(&mut self, px: f32) {
        if self.slider_rect.w <= 1.0 {
            return;
        }
        let t = ((px - self.slider_rect.x) / self.slider_rect.w).clamp(0.0, 1.0) as f64;
        let op = (0.15 + t * 0.85).clamp(0.15, 1.0);
        self.draft.background_opacity = (op * 100.0).round() / 100.0;
        (self.callbacks.on_live_preview_skin)(self.draft.skin.clone(), self.draft.background_opacity);
        self.render();
    }

    fn handle_action(&mut self, action: HitAction, click_x: f32) {
        match action {
            HitAction::Close | HitAction::Cancel => {
                unsafe {
                    let _ = DestroyWindow(self.hwnd);
                }
            }
            HitAction::Save => {
                self.saved = true;
                let enable_startup = self.draft.start_with_windows;
                self.config.replace(self.draft.clone());
                self.config.apply_startup_registry(enable_startup);
                (self.callbacks.on_applied)();
                unsafe {
                    let _ = DestroyWindow(self.hwnd);
                }
            }
            HitAction::Nav(tab) => {
                self.active_tab = tab;
                self.render();
            }
            HitAction::ToggleLivePreview => {
                self.live_preview = !self.live_preview;
                (self.callbacks.on_toggle_live_preview)(self.live_preview, self.hwnd);
                if self.live_preview {
                    (self.callbacks.on_live_preview_skin)(
                        self.draft.skin.clone(),
                        self.draft.background_opacity,
                    );
                }
                self.render();
            }
            HitAction::SelectSkin(i) => {
                if let Some(s) = ALL_SKINS.get(i) {
                    self.draft.skin = s.id.to_string();
                    self.draft.background_opacity = s.default_opacity;
                    (self.callbacks.on_live_preview_skin)(
                        self.draft.skin.clone(),
                        self.draft.background_opacity,
                    );
                    self.render();
                }
            }
            HitAction::OpacitySlider => {
                self.dragging_slider = true;
                unsafe {
                    SetCapture(self.hwnd);
                }
                self.update_slider_from_x(click_x);
            }
            HitAction::OpenPersonalization => {
                win32::shell_open("ms-settings:personalization-colors", None, false);
            }
            HitAction::ToggleAutoAdapt => {
                self.draft.auto_adapt_start_menu_size = !self.draft.auto_adapt_start_menu_size;
                self.render();
            }
            HitAction::CycleLayoutMode => {
                self.draft.layout_mode = if self.draft.layout_mode.eq_ignore_ascii_case("ClassicLaunchpad") {
                    "Win11Adaptive".to_string()
                } else {
                    "ClassicLaunchpad".to_string()
                };
                self.render();
            }
            HitAction::CycleAlignment => {
                let next = match self.draft.panel_alignment.as_str() {
                    "Auto" => "Left",
                    "Left" => "Center",
                    "Center" => "ScreenCenter",
                    _ => "Auto",
                };
                self.draft.panel_alignment = next.to_string();
                self.draft.dock_to_taskbar = next != "ScreenCenter";
                self.render();
            }
            HitAction::ToggleInterceptWinS => {
                self.draft.intercept_win_s = !self.draft.intercept_win_s;
                self.render();
            }
            HitAction::ToggleTakeoverStart => {
                self.draft.auto_takeover_system_search = !self.draft.auto_takeover_system_search;
                self.render();
            }
            HitAction::ToggleTakeoverTaskbar => {
                self.draft.takeover_taskbar_search = !self.draft.takeover_taskbar_search;
                self.render();
            }
            HitAction::ToggleStartWithWindows => {
                self.draft.start_with_windows = !self.draft.start_with_windows;
                self.render();
            }
            HitAction::CycleHotkey => {
                const KEYS: &[&str] = &["Alt + S", "Alt + F", "Alt + D", "Ctrl + Shift + Space", "Alt + Q", "Alt + Space"];
                let idx = KEYS.iter().position(|&k| k.eq_ignore_ascii_case(&self.draft.hotkey)).unwrap_or(0);
                self.draft.hotkey = KEYS[(idx + 1) % KEYS.len()].to_string();
                self.render();
            }
            HitAction::CycleWebEngine => {
                const ENGS: &[&str] = &["Bing", "Baidu", "Google", "GitHub"];
                let idx = ENGS.iter().position(|&k| k.eq_ignore_ascii_case(&self.draft.web_search_engine)).unwrap_or(0);
                self.draft.web_search_engine = ENGS[(idx + 1) % ENGS.len()].to_string();
                self.render();
            }
            HitAction::CycleFileEngine => {
                const MODES: &[&str] = &["Auto", "NtfsBuiltin", "Everything", "DirectoryIndex"];
                let idx = MODES.iter().position(|&k| k.eq_ignore_ascii_case(&self.draft.file_search_engine)).unwrap_or(0);
                self.draft.file_search_engine = MODES[(idx + 1) % MODES.len()].to_string();
                self.render();
            }
            HitAction::RestartElevated => {
                (self.callbacks.on_restart_elevated)();
            }
            HitAction::RebuildNtfs => {
                (self.callbacks.on_rebuild_ntfs)();
                self.render();
            }
            HitAction::CycleMaxFiles => {
                const MAXES: &[usize] = &[20, 50, 80, 120];
                let idx = MAXES.iter().position(|&v| v == self.draft.max_file_results).unwrap_or(1);
                self.draft.max_file_results = MAXES[(idx + 1) % MAXES.len()];
                self.render();
            }
            HitAction::StartEverything => {
                everything::try_start_background();
                self.render();
            }
            HitAction::RefreshApps => {
                (self.callbacks.on_refresh_apps)();
                win32::info_box("刷新索引", "已触发后台重新扫描开始菜单与系统应用索引。");
            }
            HitAction::OpenTaskbarSettings => {
                win32::shell_open("ms-settings:taskbar", None, false);
            }
            HitAction::CreateShortcuts => match self.config.create_shortcuts(true) {
                Ok(p) => win32::info_box("创建成功", &format!("已在开始菜单和桌面生成 WinSearchX 快捷方式：\n{}", p.display())),
                Err(e) => win32::info_box("创建失败", &e),
            },
            HitAction::OpenGitHub => {
                win32::shell_open("https://github.com/taoXIANGWEI/WinSearchX", None, false);
            }
            HitAction::OpenConfigDir => {
                win32::shell_open("explorer.exe", Some(&self.config.config_dir().to_string_lossy()), false);
            }
        }
    }
}

unsafe extern "system" fn settings_wndproc(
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

    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut SettingsWindow;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let state = &mut *ptr;

    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            let _ = ValidateRect(hwnd, None);
            state.render();
            LRESULT(0)
        }
        WM_SIZE => {
            let w = (lparam.0 & 0xFFFF) as u32;
            let h = ((lparam.0 >> 16) & 0xFFFF) as u32;
            let dpi = win32::get_window_dpi_scale(hwnd);
            if let Some(ref mut s) = state.surface {
                let _ = s.resize(w, h, dpi);
            }
            state.render();
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let dpi = state.surface.as_ref().map(|s| s.dpi_scale()).unwrap_or(1.0);
            let px = (lparam.0 & 0xFFFF) as i16 as f32 / dpi;
            let py = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / dpi;
            state.hover_pos = (px, py);
            if state.dragging_slider {
                state.update_slider_from_x(px);
            } else {
                state.render();
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let dpi = state.surface.as_ref().map(|s| s.dpi_scale()).unwrap_or(1.0);
            let px = (lparam.0 & 0xFFFF) as i16 as f32 / dpi;
            let py = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / dpi;

            let hit = state
                .hits
                .iter()
                .rev()
                .find(|h| h.rect.contains(px, py))
                .map(|h| h.action.clone());
            if let Some(action) = hit {
                state.handle_action(action, px);
                return LRESULT(0);
            }

            // 拖动标题栏
            if py <= 60.0 {
                let _ = ReleaseCapture();
                let _ = SendMessageW(hwnd, WM_NCLBUTTONDOWN, WPARAM(HTCAPTION as usize), LPARAM(0));
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            if state.dragging_slider {
                state.dragging_slider = false;
                let _ = ReleaseCapture();
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            if wparam.0 as u16 == VK_ESCAPE.0 {
                let _ = DestroyWindow(hwnd);
                return LRESULT(0);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_CLOSE => {
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => {
            (state.callbacks.on_toggle_live_preview)(false, hwnd);
            if !state.saved {
                (state.callbacks.on_live_preview_skin)(
                    state.original_skin.clone(),
                    state.original_opacity,
                );
            }
            let _ = PostMessageW(state.main_hwnd, WM_SETTINGS_CLOSED, WPARAM(0), LPARAM(0));
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            drop(Box::from_raw(ptr));
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
