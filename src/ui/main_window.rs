use crate::config::ConfigService;
use crate::engine::SearchEngine;
use crate::history::HistoryService;
use crate::models::{ActiveUiMode, SearchCategory, SearchResult};
use crate::native::icons::IconService;
use crate::native::{hooks, win32};
use crate::pinyin;
use crate::providers::preview::{self, ImagePreview, TextPreview};
use crate::skins::{get_skin, next_skin_id, Rgba, ThemePalette};
use crate::tray::{
    TrayIcon, CMD_TRAY_CONFIG_DIR, CMD_TRAY_EXIT, CMD_TRAY_OPEN, CMD_TRAY_REFRESH,
    CMD_TRAY_SETTINGS, CMD_TRAY_TOGGLE_START, CMD_TRAY_TOGGLE_TASKBAR, WM_TRAY_CALLBACK,
};
use crate::ui::context_menu::{
    ContextMenuItem, ContextMenuWindow, WM_CTX_MENU_CLOSED, WM_CTX_MENU_SELECT,
};
use crate::ui::d2d::{D2dSurface, HAlign, RectF, TextWeight, VAlign};
use crate::ui::settings_window::{SettingsCallbacks, SettingsWindow, WM_SETTINGS_CLOSED};
use crate::ui::text_input::TextInputState;
use std::collections::HashSet;
use std::path::Path;
use std::sync::{Arc, OnceLock};
use std::thread;
use std::time::{Duration, Instant};
use windows::core::{HSTRING, PCWSTR};
use windows::Foundation::Numerics::Matrix3x2;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::{ClientToScreen, ValidateRect};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS, VK_APPS, VK_BACK,
    VK_CONTROL, VK_DELETE, VK_DOWN, VK_END, VK_ESCAPE, VK_F10, VK_HOME, VK_LEFT, VK_MENU,
    VK_RETURN, VK_RIGHT, VK_SHIFT, VK_TAB, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetForegroundWindow, GetWindowLongPtrW,
    KillTimer, LoadCursorW, PostMessageW, PostQuitMessage, RegisterClassW, SetTimer,
    SetWindowLongPtrW, SetWindowPos, ShowWindow, CREATESTRUCTW, CS_HREDRAW, CS_VREDRAW,
    GWLP_USERDATA, HWND_TOPMOST, IDC_ARROW, SW_HIDE, SW_SHOW, SWP_NOACTIVATE, WM_ACTIVATE, WM_APP,
    WM_CHAR, WM_CLOSE, WM_DESTROY, WM_ERASEBKGND, WM_HOTKEY, WM_IME_CHAR, WM_IME_COMPOSITION,
    WM_IME_ENDCOMPOSITION, WM_IME_STARTCOMPOSITION, WM_KEYDOWN, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN,
    WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCCREATE, WM_PAINT, WM_RBUTTONDOWN, WM_SIZE, WM_SYSKEYDOWN,
    WM_TIMER, WNDCLASSW, WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

const HOTKEY_ID: i32 = 0x5758;
const TIMER_ANIM: usize = 1;
const TIMER_CARET: usize = 2;
const TIMER_SEARCH_DEBOUNCE: usize = 3;
const TIMER_TOAST: usize = 4;
const TIMER_HIDE_FINISH: usize = 5;

const WM_WSX_ICON_READY: u32 = WM_APP + 401;
const WM_WSX_PREVIEW_READY: u32 = WM_APP + 402;
const WM_WSX_SEARCH_DONE: u32 = WM_APP + 403;
const WM_WSX_LIVE_SKIN: u32 = WM_APP + 404;
const WM_WSX_LIVE_VISIBLE: u32 = WM_APP + 405;
const WM_WSX_SETTINGS_APPLIED: u32 = WM_APP + 406;
const WM_WSX_DELAYED_START_SHOW: u32 = WM_APP + 407;

#[derive(Clone)]
enum HitTag {
    BackToStart,
    ClearSearch,
    CycleSkin,
    RefreshApps,
    OpenSettings,
    Tab(SearchCategory),
    ListRow(usize),
    RowMoreMenu(usize, RectF),
    RowOpen(usize),
    LaunchpadApp(usize),
    LaunchpadTool(usize),
    RecentChip(String),
    PreviewSecondary(usize),
}

struct HitZone {
    rect: RectF,
    tag: HitTag,
}

#[derive(Clone)]
enum RichPreviewData {
    None,
    Image(ImagePreview),
    Text(TextPreview),
}

struct PendingSearchPayload {
    seq: u64,
    results: Vec<SearchResult>,
}

struct PendingPreviewPayload {
    path: String,
    data: RichPreviewData,
}

/// 主搜索面板（纯原生 Win32 + Direct2D + DirectWrite + DirectComposition 自绘）。
pub struct MainWindow {
    hwnd: HWND,
    config: ConfigService,
    history: HistoryService,
    engine: SearchEngine,
    icons: IconService,
    tray: Option<TrayIcon>,
    surface: Option<D2dSurface>,
    settings_hwnd: HWND,
    menu_hwnd: HWND,
    menu_open_row: Option<usize>,
    last_menu_closed_at: Instant,
    last_menu_closed_row: Option<usize>,
    hotkey_registered: bool,

    // 状态
    visible: bool,
    hiding: bool,
    live_preview_mode: bool,
    opened_from_start_menu: bool,
    ui_mode: ActiveUiMode,
    active_filter: SearchCategory,
    force_results_view: bool,
    input: TextInputState,
    skin_id: String,
    opacity: f64,
    toast_text: Option<String>,
    last_shown_at: Instant,

    // 数据
    results: Vec<SearchResult>,
    launchpad_apps: Vec<SearchResult>,
    launchpad_tools: Vec<SearchResult>,
    recent_chips: Vec<String>,
    selected_idx: i32,
    hover_row: Option<usize>,
    hover_pos: (f32, f32),
    search_seq: u64,
    icon_inflight: HashSet<String>,
    preview_path: Option<String>,
    preview_data: RichPreviewData,

    // 滚动与动画
    scroll_y: f32,
    target_scroll_y: f32,
    max_scroll_y: f32,
    anim_progress: f32,
    anim_start: Instant,
    anim_active: bool,
    tab_pill_x: f32,
    tab_pill_w: f32,
    tab_pill_target_x: f32,
    tab_pill_target_w: f32,
    caret_visible: bool,

    // 几何缓存（DIP）
    search_box_rect: RectF,
    caret_dip_xy: (f32, f32),
    list_viewport_rect: RectF,
    hits: Vec<HitZone>,

    // 跨线程回传队列
    pending_search: Arc<std::sync::Mutex<Option<PendingSearchPayload>>>,
    pending_preview: Arc<std::sync::Mutex<Option<PendingPreviewPayload>>>,
    pending_live_skin: Arc<std::sync::Mutex<Option<(String, f64)>>>,
    pending_live_vis: Arc<std::sync::Mutex<Option<(bool, isize)>>>,
}

static MAIN_CLASS_INIT: OnceLock<()> = OnceLock::new();

impl MainWindow {
    pub fn create(
        config: ConfigService,
        history: HistoryService,
        engine: SearchEngine,
        icons: IconService,
    ) -> Option<HWND> {
        unsafe {
            let hinst = GetModuleHandleW(None).unwrap_or_default();
            let class_name = HSTRING::from("WinSearchX_MainWnd");
            MAIN_CLASS_INIT.get_or_init(|| {
                let wc = WNDCLASSW {
                    style: CS_HREDRAW | CS_VREDRAW,
                    lpfnWndProc: Some(main_wndproc),
                    hInstance: hinst.into(),
                    hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                    lpszClassName: PCWSTR(class_name.as_ptr()),
                    ..Default::default()
                };
                let _ = RegisterClassW(&wc);
            });

            let cfg = config.get();
            let state = Box::new(Self {
                hwnd: HWND::default(),
                config,
                history,
                engine,
                icons,
                tray: None,
                surface: None,
                settings_hwnd: HWND::default(),
                menu_hwnd: HWND::default(),
                menu_open_row: None,
                last_menu_closed_at: Instant::now() - Duration::from_secs(5),
                last_menu_closed_row: None,
                hotkey_registered: false,
                visible: false,
                hiding: false,
                live_preview_mode: false,
                opened_from_start_menu: false,
                ui_mode: ActiveUiMode::CompactMinimal,
                active_filter: SearchCategory::All,
                force_results_view: false,
                input: TextInputState::new(),
                skin_id: cfg.skin,
                opacity: cfg.background_opacity,
                toast_text: None,
                last_shown_at: Instant::now(),
                results: Vec::new(),
                launchpad_apps: Vec::new(),
                launchpad_tools: Vec::new(),
                recent_chips: Vec::new(),
                selected_idx: -1,
                hover_row: None,
                hover_pos: (-1.0, -1.0),
                search_seq: 0,
                icon_inflight: HashSet::new(),
                preview_path: None,
                preview_data: RichPreviewData::None,
                scroll_y: 0.0,
                target_scroll_y: 0.0,
                max_scroll_y: 0.0,
                anim_progress: 1.0,
                anim_start: Instant::now(),
                anim_active: false,
                tab_pill_x: 0.0,
                tab_pill_w: 52.0,
                tab_pill_target_x: 0.0,
                tab_pill_target_w: 52.0,
                caret_visible: true,
                search_box_rect: RectF::new(0.0, 0.0, 1.0, 1.0),
                caret_dip_xy: (24.0, 24.0),
                list_viewport_rect: RectF::new(0.0, 0.0, 1.0, 1.0),
                hits: Vec::new(),
                pending_search: Arc::new(std::sync::Mutex::new(None)),
                pending_preview: Arc::new(std::sync::Mutex::new(None)),
                pending_live_skin: Arc::new(std::sync::Mutex::new(None)),
                pending_live_vis: Arc::new(std::sync::Mutex::new(None)),
            });
            let raw = Box::into_raw(state);

            let title = HSTRING::from("WinSearchX");
            let Ok(hwnd) = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                PCWSTR(class_name.as_ptr()),
                PCWSTR(title.as_ptr()),
                WS_POPUP,
                0,
                0,
                540,
                638,
                HWND::default(),
                None,
                hinst,
                Some(raw as *const _),
            ) else {
                drop(Box::from_raw(raw));
                return None;
            };

            let this = &mut *raw;
            this.hwnd = hwnd;
            // 延迟创建软件 Direct2D 表面，启动驻留后台时零渲染缓冲占用
            this.surface = None;
            this.tray = Some(TrayIcon::add(hwnd));

            hooks::set_target_hwnd(hwnd);
            this.apply_hotkey_and_hooks();

            // 应用索引后台刷新回调
            let hwnd_raw = hwnd.0 as isize;
            this.engine.set_on_apps_refreshed(Arc::new(move || {
                let _ = PostMessageW(HWND(hwnd_raw as *mut _), hooks::WM_WSX_APPS_REFRESHED, WPARAM(0), LPARAM(0));
            }));
            this.engine.warm_up();
            this.engine.start_auto_watch();

            Some(hwnd)
        }
    }

    fn is_empty_home(&self) -> bool {
        !self.force_results_view
            && self.active_filter == SearchCategory::All
            && self.input.text.trim().is_empty()
    }

    fn is_launchpad_mode(&self) -> bool {
        self.ui_mode == ActiveUiMode::ClassicLaunchpad && self.is_empty_home()
    }

    fn is_minimal_home(&self) -> bool {
        self.ui_mode != ActiveUiMode::ClassicLaunchpad && self.is_empty_home()
    }

    fn resolve_ui_mode(&self, from_start_menu: bool) -> ActiveUiMode {
        let cfg = self.config.get();
        if cfg.layout_mode.eq_ignore_ascii_case("ClassicLaunchpad") {
            ActiveUiMode::ClassicLaunchpad
        } else if from_start_menu {
            ActiveUiMode::StartMinimal
        } else {
            ActiveUiMode::CompactMinimal
        }
    }

    fn apply_hotkey_and_hooks(&mut self) {
        let cfg = self.config.get();
        self.skin_id = cfg.skin.clone();
        self.opacity = cfg.background_opacity;

        unsafe {
            if self.hotkey_registered {
                let _ = UnregisterHotKey(self.hwnd, HOTKEY_ID);
                self.hotkey_registered = false;
            }
            if let Some((mods, vk)) = win32::try_parse_hotkey(&cfg.hotkey) {
                self.hotkey_registered =
                    RegisterHotKey(self.hwnd, HOTKEY_ID, HOT_KEY_MODIFIERS(mods), vk).is_ok();
            }
        }

        hooks::install_win_s_hook(cfg.intercept_win_s);
        hooks::install_search_interceptors(
            cfg.auto_takeover_system_search,
            cfg.takeover_taskbar_search,
        );
    }

    fn toggle_visibility(&mut self, from_start_menu: bool) {
        if self.visible && !self.hiding {
            self.hide_window(false);
        } else {
            self.show_and_focus(from_start_menu);
        }
    }

    fn show_and_focus(&mut self, from_start_menu: bool) {
        unsafe {
            let _ = KillTimer(self.hwnd, TIMER_HIDE_FINISH);
        }
        self.hiding = false;
        self.live_preview_mode = false;
        self.force_results_view = false;
        self.opened_from_start_menu = from_start_menu;
        self.ui_mode = self.resolve_ui_mode(from_start_menu);
        let cfg = self.config.get();
        self.skin_id = cfg.skin;
        self.opacity = cfg.background_opacity;
        if self.input.text.trim().is_empty() {
            self.active_filter = SearchCategory::All;
        } else {
            self.input.select_all();
        }
        self.scroll_y = 0.0;
        self.target_scroll_y = 0.0;

        self.position_window(from_start_menu);
        self.reload_data_sync_home();
        self.visible = true;
        self.last_shown_at = Instant::now();
        self.caret_visible = true;
        self.start_show_animation();
        // 先绘后显：确保 WS_EX_LAYERED 在 ShowWindow 前已写入完整首帧像素
        self.render();

        unsafe {
            let _ = ShowWindow(self.hwnd, SW_SHOW);
            let _ = SetTimer(self.hwnd, TIMER_CARET, 530, None);
        }
        win32::force_foreground_window(self.hwnd);
        self.engine.refresh_apps_if_stale(Duration::from_secs(45));
    }

    fn close_context_menu(&mut self) {
        if !self.menu_hwnd.0.is_null() {
            let mh = self.menu_hwnd;
            self.menu_hwnd = HWND::default();
            self.menu_open_row = None;
            unsafe {
                let _ = DestroyWindow(mh);
            }
        }
    }

    fn hide_window(&mut self, immediate: bool) {
        self.close_context_menu();
        if !self.visible {
            return;
        }
        unsafe {
            let _ = KillTimer(self.hwnd, TIMER_CARET);
            let _ = KillTimer(self.hwnd, TIMER_SEARCH_DEBOUNCE);
        }
        if immediate {
            unsafe {
                let _ = KillTimer(self.hwnd, TIMER_ANIM);
                let _ = KillTimer(self.hwnd, TIMER_HIDE_FINISH);
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
            if let Some(ref mut s) = self.surface {
                s.release_buffers();
            }
            self.visible = false;
            self.hiding = false;
            self.anim_active = false;
            return;
        }
            if self.hiding {
                // 动画退场时忽略重复按键，防止重置隐藏计时
                return;
            }
        self.hiding = true;
        unsafe {
            let _ = SetTimer(self.hwnd, TIMER_HIDE_FINISH, 130, None);
        }
        self.start_show_animation();
    }

    fn start_show_animation(&mut self) {
        self.anim_start = Instant::now();
        self.anim_progress = 0.0;
        self.anim_active = true;
        unsafe {
            let _ = SetTimer(self.hwnd, TIMER_ANIM, 16, None);
        }
    }

    fn position_window(&mut self, from_start_menu: bool) {
        let wa = win32::cursor_monitor_work_area();
        let dpi = win32::get_window_dpi_scale(self.hwnd);
        let work_l = wa.left as f32 / dpi;
        let work_t = wa.top as f32 / dpi;
        let work_w = (wa.right - wa.left) as f32 / dpi;
        let work_h = (wa.bottom - wa.top) as f32 / dpi;

        let cfg = self.config.get();
        let mut mode = if cfg.panel_alignment.trim().is_empty() {
            "Auto".to_string()
        } else {
            cfg.panel_alignment.clone()
        };
        if mode.eq_ignore_ascii_case("Auto") && !cfg.dock_to_taskbar {
            mode = "ScreenCenter".to_string();
        }
        let is_docked = !mode.eq_ignore_ascii_case("ScreenCenter");
        let start_rect = hooks::get_last_start_search_rect();

        let (tw, th) = if self.ui_mode == ActiveUiMode::CompactMinimal {
            (432.0f32.clamp(360.0, work_w - 24.0), 510.0f32.clamp(420.0, work_h - 36.0))
        } else if is_docked && cfg.auto_adapt_start_menu_size {
            if let Some(sr) = start_rect {
                let start_top_dip = sr.top as f32 / dpi - 28.0;
                let ideal_bottom = work_t + work_h - 10.0;
                let h = (ideal_bottom - start_top_dip).clamp(590.0, (work_h - 36.0).min(900.0));
                let w = ((sr.right - sr.left) as f32 / dpi + 124.0).clamp(800.0, (work_w - 24.0).min(900.0));
                (w, h)
            } else {
                ((work_w * 0.42).clamp(800.0, (work_w - 24.0).min(880.0)), (work_h * 0.78).clamp(590.0, (work_h - 36.0).min(880.0)))
            }
        } else {
            (800.0, (work_h * 0.58).clamp(560.0, 680.0))
        };

        let tl = if !is_docked {
            work_l + (work_w - tw) / 2.0
        } else if mode.eq_ignore_ascii_case("Left") {
            work_l + 12.0
        } else if mode.eq_ignore_ascii_case("Center") {
            work_l + (work_w - tw) / 2.0
        } else if win32::is_taskbar_left_aligned() {
            let mut l = work_l + 12.0;
            if from_start_menu {
                if let Some(sr) = start_rect {
                    let aligned = sr.left as f32 / dpi - 34.0;
                    if aligned >= work_l && aligned <= work_l + (work_w * 0.25).min(160.0) {
                        l = aligned.max(work_l + 10.0);
                    }
                }
            }
            l
        } else {
            work_l + (work_w - tw) / 2.0
        };
        let tt = if !is_docked {
            work_t + ((work_h - th) * 0.25).max(24.0)
        } else {
            (work_t + work_h - th - 10.0).max(work_t + 12.0)
        };

        let x_px = ((tl.clamp(work_l + 4.0, work_l + (work_w - tw - 4.0).max(4.0))) * dpi).round() as i32;
        let y_px = ((tt.clamp(work_t + 4.0, work_t + (work_h - th - 4.0).max(4.0))) * dpi).round() as i32;
        let w_px = (tw * dpi).round() as i32;
        let h_px = (th * dpi).round() as i32;

        unsafe {
            let _ = SetWindowPos(self.hwnd, HWND_TOPMOST, x_px, y_px, w_px, h_px, SWP_NOACTIVATE);
        }
        if let Some(ref mut s) = self.surface {
            let _ = s.resize(w_px.max(1) as u32, h_px.max(1) as u32, dpi);
        } else {
            self.surface = D2dSurface::new(self.hwnd, w_px.max(1) as u32, h_px.max(1) as u32, dpi).ok();
        }
    }

    fn reload_data_sync_home(&mut self) {
        if self.is_minimal_home() {
            self.results = if self.ui_mode == ActiveUiMode::CompactMinimal {
                self.engine.get_compact_home_feed(6)
            } else {
                self.engine.get_minimal_start_recent_feed(8)
            };
            self.selected_idx = -1;
            self.ensure_visible_icons();
            self.preview_path = None;
            self.preview_data = RichPreviewData::None;
        } else if self.is_launchpad_mode() {
            self.launchpad_apps = self.engine.get_popular_apps(10);
            self.launchpad_tools = self.engine.get_quick_tools();
            self.recent_chips = self.history.recent_queries(8);
            self.ensure_launchpad_icons();
        } else {
            self.schedule_search(true);
        }
    }

    fn schedule_search(&mut self, immediate: bool) {
        if self.is_minimal_home() || self.is_launchpad_mode() {
            self.reload_data_sync_home();
            self.render();
            return;
        }
        unsafe {
            let _ = KillTimer(self.hwnd, TIMER_SEARCH_DEBOUNCE);
            if immediate {
                self.spawn_search_worker();
            } else {
                let _ = SetTimer(self.hwnd, TIMER_SEARCH_DEBOUNCE, 55, None);
            }
        }
    }

    fn spawn_search_worker(&mut self) {
        // 若刚从紧凑首页切换到搜索态且残留含“快捷操作”的首页推荐项，立即清空避免闪现错位列表
        if !self.input.text.trim().is_empty() && self.results.iter().any(|r| r.is_quick_action) {
            self.results.clear();
            self.selected_idx = -1;
            self.render();
        }
        self.search_seq += 1;
        let seq = self.search_seq;
        let query = self.input.text.clone();
        let filter = self.active_filter;
        let engine = self.engine.clone();
        let pending = self.pending_search.clone();
        let hwnd_raw = self.hwnd.0 as isize;

        thread::spawn(move || {
            let results = engine.search(&query, filter);
            *pending.lock().unwrap() = Some(PendingSearchPayload { seq, results });
            unsafe {
                let _ = PostMessageW(HWND(hwnd_raw as *mut _), WM_WSX_SEARCH_DONE, WPARAM(0), LPARAM(0));
            }
        });
    }

    fn ensure_visible_icons(&mut self) {
        let mut to_fetch = Vec::new();
        for r in self.results.iter().take(24) {
            if let (Some(ref key), Some(ref target)) = (&r.icon_key, &r.icon_target) {
                if self.icons.get_cached(key).is_none() && self.icon_inflight.insert(key.clone()) {
                    to_fetch.push((key.clone(), target.clone(), r.icon_is_uwp));
                }
            }
        }
        self.spawn_icon_fetcher(to_fetch);
    }

    fn ensure_launchpad_icons(&mut self) {
        let mut to_fetch = Vec::new();
        for r in &self.launchpad_apps {
            if let (Some(ref key), Some(ref target)) = (&r.icon_key, &r.icon_target) {
                if self.icons.get_cached(key).is_none() && self.icon_inflight.insert(key.clone()) {
                    to_fetch.push((key.clone(), target.clone(), r.icon_is_uwp));
                }
            }
        }
        self.spawn_icon_fetcher(to_fetch);
    }

    fn spawn_icon_fetcher(&self, items: Vec<(String, String, bool)>) {
        if items.is_empty() {
            return;
        }
        let icons = self.icons.clone();
        let hwnd_raw = self.hwnd.0 as isize;
        thread::spawn(move || {
            for (key, target, is_uwp) in items {
                let _ = icons.get_icon(&key, &target, is_uwp);
            }
            unsafe {
                let _ = PostMessageW(HWND(hwnd_raw as *mut _), WM_WSX_ICON_READY, WPARAM(0), LPARAM(0));
            }
        });
    }

    fn trigger_rich_preview(&mut self) {
        let item = if self.selected_idx >= 0 {
            self.results.get(self.selected_idx as usize)
        } else {
            None
        };
        let path_opt = item
            .filter(|r| r.category == SearchCategory::File)
            .and_then(|r| r.target_path.clone());
        if path_opt == self.preview_path {
            return;
        }
        self.preview_path = path_opt.clone();
        self.preview_data = RichPreviewData::None;

        let Some(p_str) = path_opt else {
            return;
        };
        let path = Path::new(&p_str);
        if !preview::is_image_file(path) && !preview::is_text_file(path) {
            return;
        }
        let pending = self.pending_preview.clone();
        let hwnd_raw = self.hwnd.0 as isize;
        thread::spawn(move || {
            let p = Path::new(&p_str);
            let data = if let Some(img) = preview::load_image_preview(p) {
                RichPreviewData::Image(img)
            } else if let Some(txt) = preview::load_text_preview(p) {
                RichPreviewData::Text(txt)
            } else {
                RichPreviewData::None
            };
            *pending.lock().unwrap() = Some(PendingPreviewPayload { path: p_str, data });
            unsafe {
                let _ = PostMessageW(HWND(hwnd_raw as *mut _), WM_WSX_PREVIEW_READY, WPARAM(0), LPARAM(0));
            }
        });
    }

    fn show_toast(&mut self, text: impl Into<String>) {
        self.toast_text = Some(text.into());
        unsafe {
            let _ = SetTimer(self.hwnd, TIMER_TOAST, 1800, None);
        }
        self.render();
    }

    fn open_settings(&mut self) {
        if !self.settings_hwnd.0.is_null() {
            win32::force_foreground_window(self.settings_hwnd);
            return;
        }
        self.hide_window(true);

        let hwnd_raw = self.hwnd.0 as isize;
        let pending_skin = self.pending_live_skin.clone();
        let pending_vis = self.pending_live_vis.clone();
        let engine = self.engine.clone();

        let cb = SettingsCallbacks {
            on_applied: Arc::new(move || unsafe {
                let _ = PostMessageW(HWND(hwnd_raw as *mut _), WM_WSX_SETTINGS_APPLIED, WPARAM(0), LPARAM(0));
            }),
            on_refresh_apps: {
                let eng = engine.clone();
                Arc::new(move || {
                    eng.refresh_apps_now();
                })
            },
            on_rebuild_ntfs: {
                let eng = engine.clone();
                Arc::new(move || eng.rebuild_ntfs())
            },
            ntfs_status: {
                let eng = engine.clone();
                Arc::new(move || eng.ntfs_status())
            },
            on_restart_elevated: Arc::new(move || {
                if let Ok(exe) = std::env::current_exe() {
                    if win32::shell_open(&exe.to_string_lossy(), Some("--wait-restart"), true) {
                        unsafe {
                            let _ = PostMessageW(HWND(hwnd_raw as *mut _), hooks::WM_WSX_EXIT_APP, WPARAM(0), LPARAM(0));
                        }
                    }
                }
            }),
            on_live_preview_skin: Arc::new(move |skin, op| {
                *pending_skin.lock().unwrap() = Some((skin, op));
                unsafe {
                    let _ = PostMessageW(HWND(hwnd_raw as *mut _), WM_WSX_LIVE_SKIN, WPARAM(0), LPARAM(0));
                }
            }),
            on_toggle_live_preview: Arc::new(move |vis, owner| {
                *pending_vis.lock().unwrap() = Some((vis, owner.0 as isize));
                unsafe {
                    let _ = PostMessageW(HWND(hwnd_raw as *mut _), WM_WSX_LIVE_VISIBLE, WPARAM(0), LPARAM(0));
                }
            }),
        };

        if let Some(sh) = SettingsWindow::open(self.hwnd, self.config.clone(), cb) {
            self.settings_hwnd = sh;
        }
    }

    fn render(&mut self) {
        if self.surface.is_none() {
            return;
        }
        let mut surf = self.surface.take().unwrap();
        let dpi = surf.dpi_scale();
        let w = surf.width_px as f32 / dpi;
        let h = surf.height_px as f32 / dpi;
        let pal = get_skin(&self.skin_id).build_palette(Some(self.opacity));

        self.hits.clear();
        surf.begin_draw();

        // 动效位移与缩放（仅在入场/退场短暂期间生效）
        let ease = 1.0 - (1.0 - self.anim_progress).powi(3);
        let y_off = if self.hiding {
            self.anim_progress * 18.0
        } else {
            (1.0 - ease) * 14.0
        };
        let scale = if self.hiding {
            1.0 - self.anim_progress * 0.04
        } else {
            0.97 + ease * 0.03
        };
        let cx = w / 2.0;
        let cy = h;
        let m = Matrix3x2::translation(-cx, -cy)
            * Matrix3x2 {
                M11: scale,
                M12: 0.0,
                M21: 0.0,
                M22: scale,
                M31: 0.0,
                M32: 0.0,
            }
            * Matrix3x2::translation(cx, cy + y_off);
        surf.set_transform(m);

        // 1. 主玻璃卡片底色 + 折射高光 + 鼠标跟随 Reveal 光晕
        let root = RectF::new(0.5, 0.5, w - 1.0, h - 1.0);
        if let (Some(mid), Some(end)) = (pal.root_mid, pal.root_end) {
            surf.fill_rounded_linear_grad(
                root,
                16.0,
                (0.0, 0.0),
                (w, h),
                &[(0.0, pal.root_start), (0.52, mid), (1.0, end)],
            );
        } else {
            surf.fill_rounded_rect(root, 16.0, pal.root_start);
        }
        // 玻璃左上高光
        let sheen = pal.glass_sheen_opacity;
        surf.fill_rounded_linear_grad(
            root,
            16.0,
            (0.0, 0.0),
            (w * 0.72, h * 0.52),
            &[
                (0.0, Rgba::new(1.0, 1.0, 1.0, 0.16 * sheen)),
                (0.45, Rgba::new(1.0, 1.0, 1.0, 0.04 * sheen)),
                (1.0, Rgba::TRANSPARENT),
            ],
        );
        if self.hover_pos.0 >= 0.0 && self.hover_pos.1 >= 0.0 {
            surf.push_clip(root);
            surf.fill_radial_glow(
                self.hover_pos.0,
                self.hover_pos.1,
                180.0,
                pal.pointer_glow_0,
                pal.pointer_glow_1,
            );
            surf.pop_clip();
        }
        surf.stroke_rounded_rect(root, 16.0, 1.0, pal.root_border);

        // 2. 分形态绘制内部布局
        let is_empty = self.is_empty_home();
        match self.ui_mode {
            ActiveUiMode::CompactMinimal => {
                self.render_compact_minimal(&mut surf, w, h, &pal, is_empty);
            }
            ActiveUiMode::StartMinimal => {
                self.render_start_minimal(&mut surf, w, h, &pal, is_empty);
            }
            ActiveUiMode::ClassicLaunchpad => {
                self.render_classic(&mut surf, w, h, &pal, is_empty);
            }
        }

        // 3. 切肤 / 刷新状态 Toast
        if let Some(ref toast) = self.toast_text {
            let tw = (surf.measure_text_width(toast, 12.0, TextWeight::SemiBold) + 28.0).clamp(110.0, w - 40.0);
            let tr = RectF::new((w - tw) / 2.0, h - 54.0, tw, 30.0);
            surf.fill_rounded_rect(tr, 15.0, Rgba::from_hex(if pal.is_light { "#EBF8FAFC" } else { "#EB1E2430" }));
            surf.stroke_rounded_rect(tr, 15.0, 1.0, pal.accent);
            surf.draw_text(toast, tr, 12.0, TextWeight::SemiBold, pal.primary_text, HAlign::Center, VAlign::Center, false);
        }

        surf.set_transform(Matrix3x2::identity());
        let _ = surf.end_draw();
        self.surface = Some(surf);
    }

    /// 图一：紧凑极简浮窗（432×510 DIP，底部搜索框，无通栏底线）。
    fn render_compact_minimal(
        &mut self,
        surf: &mut D2dSurface,
        w: f32,
        h: f32,
        pal: &ThemePalette,
        is_empty: bool,
    ) {
        let pad = 12.0;
        let sb_h = 64.0;
        let sb_rect = RectF::new(pad, h - pad - sb_h, w - pad * 2.0, sb_h);
        self.search_box_rect = sb_rect;

        let list_rect = RectF::new(pad, pad, w - pad * 2.0, sb_rect.y - pad - 10.0);
        self.list_viewport_rect = list_rect;

        if is_empty {
            self.draw_compact_feed(surf, list_rect, pal);
        } else {
            self.draw_results_list(surf, list_rect, pal, true);
        }

        // 底部圆角搜索框（柔和聚焦边框，无蓝条）
        self.draw_search_box(surf, sb_rect, 12.0, pal, true, true, false, "搜索");
    }

    /// 图二：开始菜单极简大面板（顶部胶囊搜索框，无通栏底线）。
    fn render_start_minimal(
        &mut self,
        surf: &mut D2dSurface,
        w: f32,
        h: f32,
        pal: &ThemePalette,
        is_empty: bool,
    ) {
        let pad_x = 20.0;
        let sb_rect = RectF::new(pad_x, 18.0, w - pad_x * 2.0, 42.0);
        self.search_box_rect = sb_rect;

        self.draw_search_box(
            surf,
            sb_rect,
            21.0,
            pal,
            !is_empty,
            !is_empty,
            true,
            "搜索应用、文件和设置...",
        );

        if is_empty {
            // “最近的搜索”标题栏 + 右侧 3 枚极简工具图标
            let hdr_y = sb_rect.bottom() + 16.0;
            surf.draw_text(
                "最近的搜索",
                RectF::new(pad_x + 8.0, hdr_y, 160.0, 28.0),
                13.5,
                TextWeight::SemiBold,
                pal.primary_text,
                HAlign::Left,
                VAlign::Center,
                false,
            );

            let btn_size = 28.0;
            let right_x = w - pad_x - 6.0;
            let set_r = RectF::new(right_x - btn_size, hdr_y, btn_size, btn_size);
            let ref_r = RectF::new(set_r.x - 4.0 - btn_size, hdr_y, btn_size, btn_size);
            let skin_r = RectF::new(ref_r.x - 4.0 - btn_size, hdr_y, btn_size, btn_size);
            self.draw_icon_btn(surf, skin_r, "\u{E790}", pal, HitTag::CycleSkin);
            self.draw_icon_btn(surf, ref_r, "\u{E72C}", pal, HitTag::RefreshApps);
            self.draw_icon_btn(surf, set_r, "\u{E713}", pal, HitTag::OpenSettings);

            let list_rect = RectF::new(pad_x, hdr_y + 36.0, w - pad_x * 2.0, h - hdr_y - 52.0);
            self.list_viewport_rect = list_rect;
            self.draw_start_recent_feed(surf, list_rect, pal);
        } else {
            // 搜索态：平滑展开分类 Tab 栏 + 双栏富媒体预览
            let tab_y = sb_rect.bottom() + 11.0;
            self.draw_filter_tabs(surf, RectF::new(pad_x, tab_y, w - pad_x * 2.0, 30.0), pal);

            let body_y = tab_y + 39.0;
            let body_h = h - body_y - 16.0;
            let gap = 12.0;
            let left_w = ((w - pad_x * 2.0 - gap) * 0.54).round();
            let list_rect = RectF::new(pad_x, body_y, left_w, body_h);
            let prev_rect = RectF::new(list_rect.right() + gap, body_y, w - pad_x - list_rect.right() - gap, body_h);
            self.list_viewport_rect = list_rect;
            self.draw_results_list(surf, list_rect, pal, false);
            self.draw_preview_pane(surf, prev_rect, pal);
        }
    }

    /// 经典启动台模式（含 5 列常用应用网格、内缩圆角聚焦条、双栏预览与底部 `<kbd>` 栏）。
    fn render_classic(
        &mut self,
        surf: &mut D2dSurface,
        w: f32,
        h: f32,
        pal: &ThemePalette,
        is_empty: bool,
    ) {
        let pad_x = 18.0;
        let sb_rect = RectF::new(pad_x, 16.0, w - pad_x * 2.0, 46.0);
        self.search_box_rect = sb_rect;
        self.draw_search_box(
            surf,
            sb_rect,
            12.0,
            pal,
            true,
            true,
            true,
            "搜索应用、文件、系统设置、算式或色值（支持拼音首字母）...",
        );

        let tab_y = sb_rect.bottom() + 11.0;
        self.draw_filter_tabs(surf, RectF::new(pad_x, tab_y, w - pad_x * 2.0, 30.0), pal);

        let footer_h = 30.0;
        let body_y = tab_y + 39.0;
        let body_h = h - body_y - footer_h - 12.0;

        if is_empty {
            let area = RectF::new(pad_x, body_y, w - pad_x * 2.0, body_h);
            self.list_viewport_rect = area;
            self.draw_launchpad(surf, area, pal);
        } else {
            let gap = 12.0;
            let left_w = ((w - pad_x * 2.0 - gap) * 0.54).round();
            let list_rect = RectF::new(pad_x, body_y, left_w, body_h);
            let prev_rect = RectF::new(list_rect.right() + gap, body_y, w - pad_x - list_rect.right() - gap, body_h);
            self.list_viewport_rect = list_rect;
            self.draw_results_list(surf, list_rect, pal, false);
            self.draw_preview_pane(surf, prev_rect, pal);
        }

        // 底部立体 <kbd> 键帽栏
        let fy = h - footer_h - 6.0;
        let mut kx = pad_x + 2.0;
        for (k, desc) in [("↑↓", "选择"), ("Enter", "打开"), ("Ctrl+Enter", "副动作"), ("Esc", "关闭")] {
            let kw = (surf.measure_text_width(k, 10.0, TextWeight::SemiBold) + 12.0).max(26.0);
            let kr = RectF::new(kx, fy + 4.0, kw, 20.0);
            surf.fill_rounded_rect(kr, 4.0, pal.kbd_bg);
            surf.stroke_rounded_rect(kr, 4.0, 1.0, pal.kbd_border);
            surf.draw_text(k, kr, 10.0, TextWeight::SemiBold, pal.primary_text, HAlign::Center, VAlign::Center, false);
            kx = kr.right() + 5.0;
            let dw = surf.measure_text_width(desc, 11.0, TextWeight::Normal) + 10.0;
            surf.draw_text(desc, RectF::new(kx, fy + 4.0, dw, 20.0), 11.0, TextWeight::Normal, pal.muted_text, HAlign::Left, VAlign::Center, false);
            kx += dw + 4.0;
        }
        let skin_name = get_skin(&self.skin_id).display_name;
        surf.draw_text(
            &format!("WinSearchX · {skin_name}"),
            RectF::new(w - pad_x - 200.0, fy + 4.0, 200.0, 20.0),
            11.0,
            TextWeight::Normal,
            pal.muted_text,
            HAlign::Right,
            VAlign::Center,
            false,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_search_box(
        &mut self,
        surf: &mut D2dSurface,
        rect: RectF,
        radius: f32,
        pal: &ThemePalette,
        show_tools: bool,
        show_clear_if_text: bool,
        show_back_and_icon: bool,
        placeholder: &str,
    ) {
        let is_classic = self.ui_mode == ActiveUiMode::ClassicLaunchpad;
        let bd = if is_classic {
            pal.search_box_border
        } else {
            pal.search_box_focus_border
        };
        surf.fill_rounded_rect(rect, radius, pal.search_box_bg);
        surf.stroke_rounded_rect(rect, radius, if is_classic { 1.0 } else { 1.2 }, bd);

        // 仅经典模式保留圆角内缩的 2px 渐变底线（绝不探出圆角边框）
        if is_classic {
            let bar = RectF::new(rect.x + 16.0, rect.bottom() - 2.0, rect.w - 32.0, 2.0);
            surf.fill_rounded_linear_grad(
                bar,
                1.0,
                (bar.x, bar.y),
                (bar.right(), bar.y),
                &[(0.0, pal.accent_start), (0.5, pal.accent), (1.0, pal.accent_end)],
            );
        }

        let mut tx = rect.x + if show_back_and_icon { 10.0 } else { 16.0 };
        if show_back_and_icon {
            let back_r = RectF::new(tx, rect.y + (rect.h - 30.0) / 2.0, 30.0, 30.0);
            let glyph = if self.opened_from_start_menu { "\u{E72B}" } else { "\u{E80A}" };
            self.draw_icon_btn(surf, back_r, glyph, pal, HitTag::BackToStart);
            tx = back_r.right() + 4.0;
            surf.draw_glyph("\u{E721}", RectF::new(tx, rect.y, 24.0, rect.h), 15.5, pal.accent);
            tx += 30.0;
        }

        let mut rx = rect.right() - 10.0;
        if show_tools {
            let set_r = RectF::new(rx - 30.0, rect.y + (rect.h - 30.0) / 2.0, 30.0, 30.0);
            self.draw_icon_btn(surf, set_r, "\u{E713}", pal, HitTag::OpenSettings);
            rx = set_r.x - 2.0;

            let skin_r = RectF::new(rx - 30.0, rect.y + (rect.h - 30.0) / 2.0, 30.0, 30.0);
            self.draw_icon_btn(surf, skin_r, "\u{E790}", pal, HitTag::CycleSkin);
            rx = skin_r.x - 2.0;
        }
        if show_clear_if_text && !self.input.text.is_empty() {
            let clr_r = RectF::new(rx - 28.0, rect.y + (rect.h - 28.0) / 2.0, 28.0, 28.0);
            self.draw_icon_btn(surf, clr_r, "\u{E711}", pal, HitTag::ClearSearch);
            rx = clr_r.x - 4.0;
        }

        let text_r = RectF::new(tx, rect.y, (rx - tx).max(40.0), rect.h);
        let (full, prefix) = self.input.display_text_and_prefix();
        let font_size = 14.5;

        if full.is_empty() {
            surf.draw_text(placeholder, text_r, font_size, TextWeight::Normal, pal.placeholder, HAlign::Left, VAlign::Center, false);
        } else {
            // 选区高亮
            if let Some((s, e)) = self.input.selection_range() {
                let s_str: String = self.input.text.chars().take(s).collect();
                let e_str: String = self.input.text.chars().take(e).collect();
                let x0 = text_r.x + surf.measure_text_width(&s_str, font_size, TextWeight::Normal);
                let x1 = text_r.x + surf.measure_text_width(&e_str, font_size, TextWeight::Normal);
                surf.fill_rounded_rect(
                    RectF::new(x0, text_r.y + (text_r.h - 22.0) / 2.0, (x1 - x0).max(2.0), 22.0),
                    3.0,
                    pal.highlight_bg,
                );
            }
            surf.draw_text(&full, text_r, font_size, TextWeight::Normal, pal.primary_text, HAlign::Left, VAlign::Center, false);
        }

        let caret_offset = surf.measure_text_width(&prefix, font_size, TextWeight::Normal);
        let caret_x = (text_r.x + caret_offset).min(text_r.right() - 2.0);
        let caret_top = text_r.y + (text_r.h - 20.0) / 2.0;
        self.caret_dip_xy = (caret_x, caret_top + 20.0);

        // 若正在输入中文拼音组合串，在组合文字下方绘制柔和主题色下划线
        if !self.input.ime_comp.is_empty() {
            let before_chars: String = self.input.text.chars().take(self.input.caret).collect();
            let comp_x0 = (text_r.x + surf.measure_text_width(&before_chars, font_size, TextWeight::Normal))
                .min(text_r.right() - 2.0);
            let comp_w = (caret_x - comp_x0).max(2.0);
            surf.fill_rounded_rect(
                RectF::new(comp_x0, caret_top + 21.0, comp_w, 1.5),
                0.75,
                pal.accent,
            );
        }

        if self.caret_visible {
            surf.fill_rounded_rect(RectF::new(caret_x, caret_top, 1.5, 20.0), 0.75, pal.accent);
        }
    }

    fn draw_icon_btn(&mut self, surf: &mut D2dSurface, rect: RectF, glyph: &str, pal: &ThemePalette, tag: HitTag) {
        let hover = rect.contains(self.hover_pos.0, self.hover_pos.1);
        if hover {
            surf.fill_rounded_rect(rect, 7.0, pal.subtle_hover);
        }
        surf.draw_glyph(glyph, rect, 13.5, if hover { pal.primary_text } else { pal.secondary_text });
        self.hits.push(HitZone { rect, tag });
    }

    fn draw_filter_tabs(&mut self, surf: &mut D2dSurface, rect: RectF, pal: &ThemePalette) {
        const TABS: &[(SearchCategory, &str)] = &[
            (SearchCategory::All, "全部"),
            (SearchCategory::App, "应用"),
            (SearchCategory::File, "文件"),
            (SearchCategory::Setting, "设置"),
            (SearchCategory::Command, "命令"),
        ];

        let mut x = rect.x;
        let mut active_x = rect.x;
        let mut active_w = 52.0;
        let mut rects = Vec::with_capacity(TABS.len());

        for &(cat, label) in TABS {
            let tw = (surf.measure_text_width(label, 12.5, TextWeight::Medium) + 24.0).max(52.0);
            let tr = RectF::new(x, rect.y + 1.0, tw, 28.0);
            if cat == self.active_filter {
                active_x = tr.x;
                active_w = tr.w;
            }
            rects.push((cat, label, tr));
            x += tw + 4.0;
        }

        self.tab_pill_target_x = active_x;
        self.tab_pill_target_w = active_w;
        if self.tab_pill_x <= 0.1 {
            self.tab_pill_x = active_x;
            self.tab_pill_w = active_w;
        }

        let pill = RectF::new(self.tab_pill_x, rect.y + 1.0, self.tab_pill_w, 28.0);
        surf.fill_rounded_rect(pill, 14.0, pal.tab_pill_bg);
        surf.stroke_rounded_rect(pill, 14.0, 1.0, pal.tab_pill_border);

        for (cat, label, tr) in rects {
            let active = cat == self.active_filter;
            let hover = tr.contains(self.hover_pos.0, self.hover_pos.1);
            if !active && hover {
                surf.fill_rounded_rect(tr, 14.0, pal.subtle_fill);
            }
            let fg = if active {
                pal.primary_text
            } else if hover {
                pal.primary_text
            } else {
                pal.secondary_text
            };
            surf.draw_text(
                label,
                tr,
                12.5,
                if active { TextWeight::SemiBold } else { TextWeight::Normal },
                fg,
                HAlign::Center,
                VAlign::Center,
                false,
            );
            self.hits.push(HitZone { rect: tr, tag: HitTag::Tab(cat) });
        }

        let summary = if self.is_empty_home() {
            format!("启动台 · 已索引 {} 个应用", self.engine.indexed_app_count())
        } else {
            format!("共找到 {} 项结果", self.results.len())
        };
        surf.draw_text(&summary, RectF::new(rect.right() - 200.0, rect.y, 200.0, rect.h), 11.5, TextWeight::Normal, pal.muted_text, HAlign::Right, VAlign::Center, false);
    }

    /// 在悬浮/选中行右侧绘制 `...`（更多操作）与 `↗`（直接打开）行内快捷按钮，返回按钮组预留宽度。
    fn draw_row_inline_actions(
        &mut self,
        surf: &mut D2dSurface,
        rr: RectF,
        row_idx: usize,
        has_more: bool,
        pal: &ThemePalette,
    ) -> f32 {
        let btn_s = 28.0;
        let gap = 4.0;
        let right_pad = 8.0;
        let by = rr.y + (rr.h - btn_s) / 2.0;

        let open_r = RectF::new(rr.right() - right_pad - btn_s, by, btn_s, btn_s);
        let open_hover = open_r.contains(self.hover_pos.0, self.hover_pos.1);

        let reserved = if has_more {
            let more_r = RectF::new(open_r.x - gap - btn_s, by, btn_s, btn_s);
            let more_active =
                more_r.contains(self.hover_pos.0, self.hover_pos.1) || self.menu_open_row == Some(row_idx);
            if more_active {
                surf.fill_rounded_rect(more_r, 6.0, pal.subtle_hover);
                surf.stroke_rounded_rect(more_r, 6.0, 1.0, pal.subtle_border);
            } else {
                surf.fill_rounded_rect(more_r, 6.0, pal.subtle_fill);
            }
            surf.draw_glyph(
                "\u{E712}",
                more_r,
                13.5,
                if more_active { pal.primary_text } else { pal.secondary_text },
            );
            self.hits.push(HitZone {
                rect: more_r,
                tag: HitTag::RowMoreMenu(row_idx, more_r),
            });
            btn_s * 2.0 + gap + right_pad + 6.0
        } else {
            btn_s + right_pad + 6.0
        };

        if open_hover {
            surf.fill_rounded_rect(open_r, 6.0, pal.subtle_hover);
            surf.stroke_rounded_rect(open_r, 6.0, 1.0, pal.subtle_border);
        } else {
            surf.fill_rounded_rect(open_r, 6.0, pal.subtle_fill);
        }
        surf.draw_glyph(
            "\u{E8A7}",
            open_r,
            12.8,
            if open_hover { pal.primary_text } else { pal.secondary_text },
        );
        self.hits.push(HitZone {
            rect: open_r,
            tag: HitTag::RowOpen(row_idx),
        });
        reserved
    }

    /// 图一推荐列表（28×28 图标 + 标题 + “8 分钟前 · 应用” / ⚡ 操作）。
    fn draw_compact_feed(&mut self, surf: &mut D2dSurface, area: RectF, pal: &ThemePalette) {
        let row_h = 54.0;
        let total_h = self.results.len() as f32 * row_h;
        self.max_scroll_y = (total_h - area.h).max(0.0);
        self.scroll_y = self.scroll_y.clamp(0.0, self.max_scroll_y);

        surf.push_clip(area);
        let mut y = area.y - self.scroll_y;
        for i in 0..self.results.len() {
            let rr = RectF::new(area.x, y, area.w, row_h - 2.0);
            y += row_h;
            if rr.bottom() < area.y || rr.y > area.bottom() {
                continue;
            }
            let menu_open = self.menu_open_row == Some(i);
            let selected = self.selected_idx == i as i32;
            let hover = self.hover_row == Some(i) || rr.contains(self.hover_pos.0, self.hover_pos.1);
            let show_actions = hover || selected || menu_open;
            if selected || menu_open {
                surf.fill_rounded_rect(rr, 9.0, pal.selected_bg);
                surf.stroke_rounded_rect(rr, 9.0, 1.0, pal.selected_border);
            } else if hover {
                surf.fill_rounded_rect(rr, 9.0, pal.hover_bg);
                surf.stroke_rounded_rect(rr, 9.0, 1.0, pal.hover_border);
            }

            let (has_more, icon_drawn, glyph, title, is_quick, sub) = {
                let item = &self.results[i];
                let drawn = item
                    .icon_key
                    .as_deref()
                    .and_then(|k| self.icons.get_cached(k).map(|bmp| (k.to_string(), bmp)));
                (
                    !item.secondary_actions.is_empty(),
                    drawn,
                    item.glyph,
                    item.title.clone(),
                    item.is_quick_action,
                    item.compact_subtitle(),
                )
            };

            let icon_box = RectF::new(rr.x + 10.0, rr.y + (rr.h - 28.0) / 2.0, 28.0, 28.0);
            if let Some((k, bmp)) = icon_drawn {
                surf.draw_bgra_cached(&k, &bmp, icon_box);
            } else {
                surf.draw_glyph(glyph, icon_box, 19.0, pal.primary_text);
            }

            let reserved_r = if show_actions {
                if has_more { 74.0 } else { 42.0 }
            } else {
                10.0
            };
            let tx = icon_box.right() + 12.0;
            let tw = (rr.right() - tx - reserved_r).max(40.0);
            surf.draw_text(&title, RectF::new(tx, rr.y + 7.0, tw, 20.0), 13.5, TextWeight::Normal, pal.primary_text, HAlign::Left, VAlign::Center, false);

            let mut sx = tx;
            if is_quick {
                let chip = RectF::new(sx, rr.y + 29.0, 16.0, 14.0);
                surf.fill_rounded_rect(chip, 4.0, Rgba::from_hex("#38FFFFFF"));
                surf.draw_glyph("\u{E945}", chip, 9.5, Rgba::from_hex("#FFF5C451"));
                sx += 21.0;
            }
            surf.draw_text(&sub, RectF::new(sx, rr.y + 27.0, (rr.right() - sx - reserved_r).max(30.0), 17.0), 11.5, TextWeight::Normal, pal.secondary_text, HAlign::Left, VAlign::Center, false);

            self.hits.push(HitZone { rect: rr, tag: HitTag::ListRow(i) });
            if show_actions {
                self.draw_row_inline_actions(surf, rr, i, has_more, pal);
            }
        }
        surf.pop_clip();
    }

    /// 图二“最近的搜索”列表（36×36 圆角图标槽 + 名称/应用 + 右侧相对时间）。
    fn draw_start_recent_feed(&mut self, surf: &mut D2dSurface, area: RectF, pal: &ThemePalette) {
        let row_h = 56.0;
        let total_h = self.results.len() as f32 * row_h;
        self.max_scroll_y = (total_h - area.h).max(0.0);
        self.scroll_y = self.scroll_y.clamp(0.0, self.max_scroll_y);

        surf.push_clip(area);
        let mut y = area.y - self.scroll_y;
        for i in 0..self.results.len() {
            let rr = RectF::new(area.x, y, area.w, row_h - 4.0);
            y += row_h;
            if rr.bottom() < area.y || rr.y > area.bottom() {
                continue;
            }
            let menu_open = self.menu_open_row == Some(i);
            let selected = self.selected_idx == i as i32;
            let hover = self.hover_row == Some(i) || rr.contains(self.hover_pos.0, self.hover_pos.1);
            let show_actions = hover || selected || menu_open;
            if selected || menu_open {
                surf.fill_rounded_rect(rr, 9.0, pal.selected_bg);
                surf.stroke_rounded_rect(rr, 9.0, 1.0, pal.selected_border);
            } else if hover {
                surf.fill_rounded_rect(rr, 9.0, pal.hover_bg);
                surf.stroke_rounded_rect(rr, 9.0, 1.0, pal.hover_border);
            }

            let (has_more, icon_drawn, glyph, title, cat_label, rel_time) = {
                let item = &self.results[i];
                let drawn = item
                    .icon_key
                    .as_deref()
                    .and_then(|k| self.icons.get_cached(k).map(|bmp| (k.to_string(), bmp)));
                (
                    !item.secondary_actions.is_empty(),
                    drawn,
                    item.glyph,
                    item.title.clone(),
                    item.category.label(),
                    item.relative_time_text.clone(),
                )
            };

            let tile = RectF::new(rr.x + 10.0, rr.y + (rr.h - 36.0) / 2.0, 36.0, 36.0);
            surf.fill_rounded_rect(tile, 9.0, pal.item_tile_bg);
            let icon_r = RectF::new(tile.x + 6.0, tile.y + 6.0, 24.0, 24.0);
            if let Some((k, bmp)) = icon_drawn {
                surf.draw_bgra_cached(&k, &bmp, icon_r);
            } else {
                surf.draw_glyph(glyph, icon_r, 17.5, pal.accent);
            }

            let tx = tile.right() + 12.0;
            let right_w = if show_actions {
                if has_more { 78.0 } else { 46.0 }
            } else {
                88.0
            };
            surf.draw_text(&title, RectF::new(tx, rr.y + 8.0, (rr.right() - tx - right_w).max(40.0), 20.0), 13.5, TextWeight::Medium, pal.primary_text, HAlign::Left, VAlign::Center, false);
            surf.draw_text(cat_label, RectF::new(tx, rr.y + 28.0, (rr.right() - tx - right_w).max(40.0), 16.0), 11.5, TextWeight::Normal, pal.secondary_text, HAlign::Left, VAlign::Center, false);
            if !show_actions {
                surf.draw_text(&rel_time, RectF::new(rr.right() - right_w, rr.y, right_w - 12.0, rr.h), 11.5, TextWeight::Normal, pal.muted_text, HAlign::Right, VAlign::Center, false);
            }

            self.hits.push(HitZone { rect: rr, tag: HitTag::ListRow(i) });
            if show_actions {
                self.draw_row_inline_actions(surf, rr, i, has_more, pal);
            }
        }
        surf.pop_clip();
    }

    fn draw_results_list(&mut self, surf: &mut D2dSurface, area: RectF, pal: &ThemePalette, compact: bool) {
        if self.results.is_empty() {
            surf.draw_text("未找到匹配结果，换个关键词或拼音首字母试试", area, 12.5, TextWeight::Normal, pal.muted_text, HAlign::Center, VAlign::Center, true);
            self.max_scroll_y = 0.0;
            return;
        }

        let item_h = if compact { 50.0 } else { 52.0 };
        let hdr_h = 24.0;
        let mut total_h = 0.0f32;
        for r in &self.results {
            if r.group_header.is_some() {
                total_h += hdr_h;
            }
            total_h += item_h;
        }
        self.max_scroll_y = (total_h - area.h).max(0.0);
        self.scroll_y = self.scroll_y.clamp(0.0, self.max_scroll_y);

        surf.push_clip(area);
        let mut y = area.y - self.scroll_y;
        for i in 0..self.results.len() {
            if let Some(ref gh) = self.results[i].group_header {
                let hr = RectF::new(area.x + 6.0, y + 4.0, area.w - 12.0, hdr_h - 4.0);
                if hr.bottom() >= area.y && hr.y <= area.bottom() {
                    surf.draw_text(gh, hr, 11.0, TextWeight::SemiBold, pal.group_header, HAlign::Left, VAlign::Center, false);
                }
                y += hdr_h;
            }
            let rr = RectF::new(area.x, y, area.w, item_h - 3.0);
            y += item_h;
            if rr.bottom() < area.y || rr.y > area.bottom() {
                continue;
            }
            let menu_open = self.menu_open_row == Some(i);
            let selected = self.selected_idx == i as i32;
            let hover = self.hover_row == Some(i) || rr.contains(self.hover_pos.0, self.hover_pos.1);
            let show_actions = hover || selected || menu_open;
            if selected || menu_open {
                surf.fill_rounded_rect(rr, 8.0, pal.selected_bg);
                surf.stroke_rounded_rect(rr, 8.0, 1.0, pal.selected_border);
                surf.fill_rounded_rect(RectF::new(rr.x + 3.0, rr.y + 12.0, 3.0, rr.h - 24.0), 1.5, pal.accent);
            } else if hover {
                surf.fill_rounded_rect(rr, 8.0, pal.hover_bg);
                surf.stroke_rounded_rect(rr, 8.0, 1.0, pal.hover_border);
            }

            let (has_more, icon_drawn, glyph, title, hl_q, sub_text, cat_label) = {
                let item = &self.results[i];
                let drawn = item
                    .icon_key
                    .as_deref()
                    .and_then(|k| self.icons.get_cached(k).map(|bmp| (k.to_string(), bmp)));
                let sub = if item.category == SearchCategory::App {
                    "应用程序".to_string()
                } else if !item.subtitle.is_empty() {
                    item.subtitle.clone()
                } else {
                    item.category.label().to_string()
                };
                (
                    !item.secondary_actions.is_empty(),
                    drawn,
                    item.glyph,
                    item.title.clone(),
                    item.highlight_query.clone(),
                    sub,
                    item.category.label(),
                )
            };

            let tile = RectF::new(rr.x + 11.0, rr.y + (rr.h - 32.0) / 2.0, 32.0, 32.0);
            surf.fill_rounded_rect(tile, 8.0, pal.item_tile_bg);
            let icon_r = RectF::new(tile.x + 5.0, tile.y + 5.0, 22.0, 22.0);
            if let Some((k, bmp)) = icon_drawn {
                surf.draw_bgra_cached(&k, &bmp, icon_r);
            } else {
                surf.draw_glyph(glyph, icon_r, 15.5, pal.accent);
            }

            let tx = tile.right() + 10.0;
            let badge_w = if compact { 44.0 } else { 42.0 };
            let right_reserve = if show_actions {
                if has_more { 74.0 } else { 42.0 }
            } else {
                badge_w + 8.0
            };
            let title_r = RectF::new(tx, rr.y + 6.0, (rr.right() - tx - right_reserve).max(40.0), 20.0);
            let ranges = hl_q
                .as_deref()
                .map(|q| pinyin::find_highlight_utf16_ranges(&title, q))
                .unwrap_or_default();
            surf.draw_text_highlighted(&title, title_r, 13.0, TextWeight::Medium, pal.primary_text, pal.highlight_fg, &ranges);
            surf.draw_text(&sub_text, RectF::new(tx, rr.y + 25.0, title_r.w, 16.0), 11.0, TextWeight::Normal, pal.secondary_text, HAlign::Left, VAlign::Center, false);

            if !show_actions {
                let br = RectF::new(rr.right() - badge_w - 6.0, rr.y + (rr.h - 20.0) / 2.0, badge_w, 20.0);
                surf.fill_rounded_rect(br, 5.0, pal.subtle_fill);
                surf.draw_text(cat_label, br, 10.2, TextWeight::Normal, pal.muted_text, HAlign::Center, VAlign::Center, false);
            }

            self.hits.push(HitZone { rect: rr, tag: HitTag::ListRow(i) });
            if show_actions {
                self.draw_row_inline_actions(surf, rr, i, has_more, pal);
            }
        }
        surf.pop_clip();

        // 极细滚动条指示
        if self.max_scroll_y > 1.0 {
            let ratio = (area.h / total_h).clamp(0.12, 1.0);
            let thumb_h = area.h * ratio;
            let thumb_y = area.y + (self.scroll_y / self.max_scroll_y) * (area.h - thumb_h);
            surf.fill_rounded_rect(RectF::new(area.right() - 4.0, thumb_y, 3.5, thumb_h), 1.75, pal.scrollbar_thumb);
        }
    }

    fn draw_launchpad(&mut self, surf: &mut D2dSurface, area: RectF, pal: &ThemePalette) {
        let mut y = area.y + 4.0;
        surf.draw_text("常用应用", RectF::new(area.x + 4.0, y, 160.0, 20.0), 12.5, TextWeight::SemiBold, pal.primary_text, HAlign::Left, VAlign::Center, false);
        y += 28.0;

        let cols = 5usize;
        let gap = 10.0;
        let tw = (area.w - gap * (cols - 1) as f32) / cols as f32;
        let th = 84.0;
        for (i, app) in self.launchpad_apps.iter().take(10).enumerate() {
            let c = i % cols;
            let r = i / cols;
            let tr = RectF::new(area.x + c as f32 * (tw + gap), y + r as f32 * (th + gap), tw, th);
            let hover = tr.contains(self.hover_pos.0, self.hover_pos.1);
            surf.fill_rounded_rect(tr, 11.0, if hover { pal.launchpad_tile_hover_bg } else { pal.launchpad_tile_bg });
            surf.stroke_rounded_rect(tr, 11.0, 1.0, if hover { pal.launchpad_tile_hover_border } else { pal.launchpad_tile_border });

            let ir = RectF::new(tr.x + (tr.w - 30.0) / 2.0, tr.y + 14.0, 30.0, 30.0);
            let drawn = app
                .icon_key
                .as_deref()
                .and_then(|k| self.icons.get_cached(k).map(|bmp| (k, bmp)));
            if let Some((k, bmp)) = drawn {
                surf.draw_bgra_cached(k, &bmp, ir);
            } else {
                surf.draw_glyph(app.glyph, ir, 22.0, pal.accent);
            }
            surf.draw_text(&app.title, RectF::new(tr.x + 6.0, tr.y + 52.0, tr.w - 12.0, 22.0), 11.5, TextWeight::Medium, pal.primary_text, HAlign::Center, VAlign::Center, false);
            self.hits.push(HitZone { rect: tr, tag: HitTag::LaunchpadApp(i) });
        }
        y += 2.0 * (th + gap) + 12.0;

        if !self.recent_chips.is_empty() {
            surf.draw_text("最近搜索", RectF::new(area.x + 4.0, y, 160.0, 20.0), 12.5, TextWeight::SemiBold, pal.primary_text, HAlign::Left, VAlign::Center, false);
            y += 26.0;
            let mut cx = area.x;
            for q in self.recent_chips.iter().take(6) {
                let cw = (surf.measure_text_width(q, 11.5, TextWeight::Normal) + 24.0).clamp(54.0, 180.0);
                if cx + cw > area.right() {
                    break;
                }
                let cr = RectF::new(cx, y, cw, 28.0);
                let hover = cr.contains(self.hover_pos.0, self.hover_pos.1);
                surf.fill_rounded_rect(cr, 14.0, if hover { pal.chip_hover_bg } else { pal.chip_bg });
                surf.stroke_rounded_rect(cr, 14.0, 1.0, pal.chip_border);
                surf.draw_text(q, cr, 11.5, TextWeight::Normal, pal.primary_text, HAlign::Center, VAlign::Center, false);
                self.hits.push(HitZone { rect: cr, tag: HitTag::RecentChip(q.clone()) });
                cx += cw + 8.0;
            }
            y += 40.0;
        }

        surf.draw_text("快捷系统工具", RectF::new(area.x + 4.0, y, 160.0, 20.0), 12.5, TextWeight::SemiBold, pal.primary_text, HAlign::Left, VAlign::Center, false);
        y += 26.0;
        let t_cols = 3usize;
        let tw2 = (area.w - gap * (t_cols - 1) as f32) / t_cols as f32;
        for (i, tool) in self.launchpad_tools.iter().take(6).enumerate() {
            let c = i % t_cols;
            let r = i / t_cols;
            let tr = RectF::new(area.x + c as f32 * (tw2 + gap), y + r as f32 * 54.0, tw2, 46.0);
            let hover = tr.contains(self.hover_pos.0, self.hover_pos.1);
            surf.fill_rounded_rect(tr, 9.0, if hover { pal.launchpad_tile_hover_bg } else { pal.launchpad_tile_bg });
            surf.stroke_rounded_rect(tr, 9.0, 1.0, if hover { pal.launchpad_tile_hover_border } else { pal.launchpad_tile_border });
            surf.draw_glyph(tool.glyph, RectF::new(tr.x + 10.0, tr.y, 24.0, tr.h), 15.0, pal.accent);
            surf.draw_text(&tool.title, RectF::new(tr.x + 38.0, tr.y, tr.w - 46.0, tr.h), 12.0, TextWeight::Medium, pal.primary_text, HAlign::Left, VAlign::Center, false);
            self.hits.push(HitZone { rect: tr, tag: HitTag::LaunchpadTool(i) });
        }
    }

    fn draw_preview_pane(&mut self, surf: &mut D2dSurface, area: RectF, pal: &ThemePalette) {
        surf.fill_rounded_rect(area, 12.0, pal.preview_card_bg);
        surf.stroke_rounded_rect(area, 12.0, 1.0, pal.preview_card_border);

        let Some(idx) = (self.selected_idx >= 0).then_some(self.selected_idx as usize) else {
            surf.draw_text("选择左侧条目查看详情与快捷操作", area, 12.0, TextWeight::Normal, pal.muted_text, HAlign::Center, VAlign::Center, true);
            return;
        };
        let Some(item) = self.results.get(idx).cloned() else {
            return;
        };

        let mut y = area.y + 18.0;
        let ix = area.x + 16.0;
        let iw = area.w - 32.0;

        // 1. 计算器英雄卡
        if let Some(args) = item.arguments.as_deref().filter(|a| a.starts_with("CALC|")) {
            let parts: Vec<&str> = args.split('|').collect();
            if parts.len() >= 5 {
                let hero = RectF::new(ix, y, iw, 108.0);
                surf.fill_rounded_rect(hero, 10.0, pal.subtle_fill);
                surf.stroke_rounded_rect(hero, 10.0, 1.0, pal.subtle_border);
                surf.draw_text(parts[1], RectF::new(hero.x + 12.0, hero.y + 10.0, hero.w - 24.0, 18.0), 12.0, TextWeight::Normal, pal.secondary_text, HAlign::Center, VAlign::Center, false);
                surf.draw_text(parts[2], RectF::new(hero.x + 12.0, hero.y + 30.0, hero.w - 24.0, 44.0), 30.0, TextWeight::Bold, pal.accent_text, HAlign::Center, VAlign::Center, false);
                surf.draw_text(&format!("HEX {}  ·  BIN {}", parts[3], parts[4]), RectF::new(hero.x + 12.0, hero.y + 78.0, hero.w - 24.0, 20.0), 10.5, TextWeight::Normal, pal.muted_text, HAlign::Center, VAlign::Center, false);
                y = hero.bottom() + 14.0;
            }
        } else if let Some(args) = item.arguments.as_deref().filter(|a| a.starts_with("COLOR|")) {
            let parts: Vec<&str> = args.split('|').collect();
            if parts.len() >= 6 {
                let rgba_p: Vec<u8> = parts[5].split(',').filter_map(|s| s.parse().ok()).collect();
                if rgba_p.len() == 4 {
                    let swatch = RectF::new(ix, y, iw, 96.0);
                    let c = Rgba::from_u8(rgba_p[1], rgba_p[2], rgba_p[3], rgba_p[0]);
                    surf.fill_rounded_rect(swatch, 10.0, c);
                    surf.stroke_rounded_rect(swatch, 10.0, 1.0, pal.subtle_border);
                    let text_c = if parts[4] == "1" { Rgba::from_hex("#FF111827") } else { Rgba::from_hex("#FFFFFFFF") };
                    surf.draw_text(parts[1], swatch, 22.0, TextWeight::Bold, text_c, HAlign::Center, VAlign::Center, false);
                    y = swatch.bottom() + 14.0;
                }
            }
        } else {
            // 默认头部图标 + 标题
            let ib = RectF::new(area.x + (area.w - 58.0) / 2.0, y, 58.0, 58.0);
            surf.fill_rounded_rect(ib, 14.0, pal.item_tile_bg);
            surf.stroke_rounded_rect(ib, 14.0, 1.0, pal.subtle_border);
            let ir = RectF::new(ib.x + 11.0, ib.y + 11.0, 36.0, 36.0);
            let drawn = item
                .icon_key
                .as_deref()
                .and_then(|k| self.icons.get_cached(k).map(|bmp| (k, bmp)));
            if let Some((k, bmp)) = drawn {
                surf.draw_bgra_cached(k, &bmp, ir);
            } else {
                surf.draw_glyph(item.glyph, ir, 24.0, pal.accent);
            }
            y = ib.bottom() + 12.0;
            surf.draw_text(&item.title, RectF::new(ix, y, iw, 24.0), 14.5, TextWeight::SemiBold, pal.primary_text, HAlign::Center, VAlign::Center, false);
            y += 24.0;
            surf.draw_text(item.category.label(), RectF::new(ix, y, iw, 16.0), 11.0, TextWeight::Normal, pal.muted_text, HAlign::Center, VAlign::Center, false);
            y += 24.0;
        }

        // 2. 富媒体图片/代码预览
        match &self.preview_data {
            RichPreviewData::Image(img) => {
                let box_h = 128.0;
                let pr = RectF::new(ix, y, iw, box_h);
                surf.fill_rounded_rect(pr, 9.0, pal.subtle_fill);
                let scale = ((iw - 12.0) / img.image.width as f32)
                    .min((box_h - 28.0) / img.image.height as f32)
                    .min(1.0);
                let dw = img.image.width as f32 * scale;
                let dh = img.image.height as f32 * scale;
                let dr = RectF::new(pr.x + (pr.w - dw) / 2.0, pr.y + 6.0, dw, dh);
                let key = format!("__prev__:{}", self.preview_path.as_deref().unwrap_or(""));
                surf.draw_bgra_cached(&key, &img.image, dr);
                surf.draw_text(&format!("{} × {} px", img.orig_width, img.orig_height), RectF::new(pr.x, pr.bottom() - 20.0, pr.w, 16.0), 10.5, TextWeight::Normal, pal.muted_text, HAlign::Center, VAlign::Center, false);
                y = pr.bottom() + 12.0;
            }
            RichPreviewData::Text(txt) => {
                let box_h = 132.0;
                let pr = RectF::new(ix, y, iw, box_h);
                surf.fill_rounded_rect(pr, 9.0, pal.code_bg);
                surf.stroke_rounded_rect(pr, 9.0, 1.0, pal.subtle_border);
                surf.draw_text(&format!("{} · {} 行{}", txt.ext_tag, txt.shown_lines, if txt.truncated { "（已截取）" } else { "" }), RectF::new(pr.x + 10.0, pr.y + 6.0, pr.w - 20.0, 16.0), 10.0, TextWeight::SemiBold, pal.accent_text, HAlign::Left, VAlign::Center, false);
                surf.draw_text(&txt.snippet, RectF::new(pr.x + 10.0, pr.y + 24.0, pr.w - 20.0, box_h - 32.0), 10.0, TextWeight::Normal, pal.code_text, HAlign::Left, VAlign::Top, true);
                y = pr.bottom() + 12.0;
            }
            RichPreviewData::None => {}
        }

        // 3. 分隔线与详细字段
        surf.fill_rect(RectF::new(ix, y, iw, 1.0), pal.separator);
        y += 10.0;

        for (k, v) in item.detail_fields.iter().take(4) {
            if y + 22.0 > area.bottom() - 96.0 {
                break;
            }
            surf.draw_text(k, RectF::new(ix, y, 64.0, 18.0), 11.0, TextWeight::Normal, pal.muted_text, HAlign::Left, VAlign::Center, false);
            surf.draw_text(v, RectF::new(ix + 68.0, y, iw - 68.0, 18.0), 11.0, TextWeight::Normal, pal.primary_text, HAlign::Left, VAlign::Center, false);
            y += 22.0;
        }

        // 4. 快捷副动作按钮
        let mut by = area.bottom() - 14.0;
        for (ai, act) in item.secondary_actions.iter().enumerate().filter(|(_, a)| a.show_in_preview).take(2) {
            let br = RectF::new(ix, by - 32.0, iw, 32.0);
            let hover = br.contains(self.hover_pos.0, self.hover_pos.1);
            surf.fill_rounded_rect(br, 8.0, if hover { pal.subtle_hover } else { pal.subtle_fill });
            surf.stroke_rounded_rect(br, 8.0, 1.0, pal.subtle_border);
            surf.draw_glyph(act.glyph, RectF::new(br.x + 10.0, br.y, 20.0, br.h), 13.0, pal.accent);
            surf.draw_text(&act.title, RectF::new(br.x + 36.0, br.y, br.w - 104.0, br.h), 11.8, TextWeight::Normal, pal.primary_text, HAlign::Left, VAlign::Center, false);
            if !act.shortcut_hint.is_empty() {
                surf.draw_text(&act.shortcut_hint, RectF::new(br.right() - 72.0, br.y, 64.0, br.h), 10.0, TextWeight::Normal, pal.muted_text, HAlign::Right, VAlign::Center, false);
            }
            self.hits.push(HitZone { rect: br, tag: HitTag::PreviewSecondary(ai) });
            by = br.y - 6.0;
        }
    }

    fn execute_row(&mut self, idx: usize, secondary: bool) {
        let Some(item) = self.results.get(idx).cloned() else {
            return;
        };
        if !self.input.text.trim().is_empty() {
            self.history.record_query(&self.input.text);
        }
        let close = if secondary && !item.secondary_actions.is_empty() {
            (item.secondary_actions[0].execute)()
        } else {
            (item.primary_action)()
        };
        if close {
            self.hide_window(false);
        }
    }

    fn show_row_context_menu(
        &mut self,
        idx: usize,
        anchor_btn_dip: Option<RectF>,
        include_open: bool,
    ) {
        self.close_context_menu();
        let Some(item) = self.results.get(idx).cloned() else {
            return;
        };

        let mut menu_items = Vec::new();
        if include_open {
            menu_items.push(ContextMenuItem {
                cmd_id: 1,
                title: "打开".to_string(),
                glyph: "\u{E8A7}",
                shortcut_hint: "Enter".to_string(),
                is_danger: false,
                separator_before: false,
            });
        }
        for (ai, act) in item.secondary_actions.iter().enumerate() {
            menu_items.push(ContextMenuItem {
                cmd_id: ai + 2,
                title: act.title.clone(),
                glyph: act.glyph,
                shortcut_hint: act.shortcut_hint.clone(),
                is_danger: act.is_danger,
                separator_before: act.separator_before && !menu_items.is_empty(),
            });
        }
        if menu_items.is_empty() {
            return;
        }

        let dpi = self.surface.as_ref().map(|s| s.dpi_scale()).unwrap_or(1.0);
        let mut anchor_px = POINT::default();
        if let Some(btn_r) = anchor_btn_dip {
            anchor_px.x = (btn_r.x * dpi).round() as i32;
            anchor_px.y = ((btn_r.bottom() + 4.0) * dpi).round() as i32;
            unsafe {
                let _ = ClientToScreen(self.hwnd, &mut anchor_px);
            }
        } else {
            unsafe {
                let _ = windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut anchor_px);
            }
        }

        let pal = get_skin(&self.skin_id).build_palette(Some(self.opacity));
        // 先标记 menu_open_row，再创建菜单，双保险防止重入失焦误关主窗口
        self.menu_open_row = Some(idx);
        if let Some(mh) = ContextMenuWindow::open(self.hwnd, idx, anchor_px, pal, menu_items) {
            self.menu_hwnd = mh;
            self.selected_idx = idx as i32;
            self.render();
        } else {
            self.menu_open_row = None;
        }
    }

    fn handle_hit(&mut self, tag: HitTag) {
        match tag {
            HitTag::BackToStart => {
                self.hide_window(true);
                win32::send_win_key();
            }
            HitTag::ClearSearch => {
                self.input.clear();
                self.scroll_y = 0.0;
                self.target_scroll_y = 0.0;
                self.schedule_search(true);
                self.render();
            }
            HitTag::CycleSkin => {
                let next = next_skin_id(&self.skin_id);
                let preset = get_skin(next);
                self.skin_id = next.to_string();
                self.opacity = preset.default_opacity;
                self.config.update(|c| {
                    c.skin = next.to_string();
                    c.background_opacity = preset.default_opacity;
                });
                self.show_toast(format!("已切换：{} ({:.0}%)", preset.display_name, preset.default_opacity * 100.0));
            }
            HitTag::RefreshApps => {
                self.engine.refresh_apps_now();
                self.show_toast("正在刷新应用索引...");
            }
            HitTag::OpenSettings => self.open_settings(),
            HitTag::Tab(cat) => {
                if cat == SearchCategory::All && self.force_results_view && self.input.text.trim().is_empty() {
                    self.force_results_view = false;
                } else {
                    self.force_results_view = false;
                    self.active_filter = cat;
                }
                self.scroll_y = 0.0;
                self.target_scroll_y = 0.0;
                self.anim_active = true;
                unsafe {
                    let _ = SetTimer(self.hwnd, TIMER_ANIM, 16, None);
                }
                self.schedule_search(true);
                self.render();
            }
            HitTag::ListRow(i) => {
                self.selected_idx = i as i32;
                self.trigger_rich_preview();
                self.execute_row(i, false);
            }
            HitTag::RowOpen(i) => {
                self.selected_idx = i as i32;
                self.execute_row(i, false);
            }
            HitTag::RowMoreMenu(i, btn_r) => {
                // 若菜单正打开在这一行，或刚刚失焦关闭的就是这一行，则视为“再次点击收起”
                if self.menu_open_row == Some(i)
                    || (self.last_menu_closed_row == Some(i)
                        && self.last_menu_closed_at.elapsed() < Duration::from_millis(240))
                {
                    self.close_context_menu();
                    self.last_menu_closed_row = None;
                    self.render();
                    return;
                }
                self.show_row_context_menu(i, Some(btn_r), false);
            }
            HitTag::LaunchpadApp(i) => {
                if let Some(app) = self.launchpad_apps.get(i).cloned() {
                    if (app.primary_action)() {
                        self.hide_window(false);
                    }
                }
            }
            HitTag::LaunchpadTool(i) => {
                if let Some(tool) = self.launchpad_tools.get(i).cloned() {
                    if (tool.primary_action)() {
                        self.hide_window(false);
                    }
                }
            }
            HitTag::RecentChip(q) => {
                self.input.set_text(&q);
                self.schedule_search(true);
                self.render();
            }
            HitTag::PreviewSecondary(ai) => {
                if let Some(item) = (self.selected_idx >= 0)
                    .then_some(self.selected_idx as usize)
                    .and_then(|i| self.results.get(i).cloned())
                {
                    if let Some(act) = item.secondary_actions.get(ai) {
                        if (act.execute)() {
                            self.hide_window(false);
                        }
                    }
                }
            }
        }
    }

    fn handle_tray_cmd(&mut self, cmd: usize) {
        match cmd {
            CMD_TRAY_OPEN => self.toggle_visibility(false),
            CMD_TRAY_TOGGLE_START => {
                self.config.update(|c| c.auto_takeover_system_search = !c.auto_takeover_system_search);
                self.apply_hotkey_and_hooks();
            }
            CMD_TRAY_TOGGLE_TASKBAR => {
                self.config.update(|c| c.takeover_taskbar_search = !c.takeover_taskbar_search);
                self.apply_hotkey_and_hooks();
            }
            CMD_TRAY_REFRESH => self.engine.refresh_apps_now(),
            CMD_TRAY_CONFIG_DIR => {
                win32::shell_open("explorer.exe", Some(&self.config.config_dir().to_string_lossy()), false);
            }
            CMD_TRAY_SETTINGS => self.open_settings(),
            CMD_TRAY_EXIT => unsafe {
                let _ = DestroyWindow(self.hwnd);
            },
            _ => {}
        }
    }

    fn move_selection(&mut self, delta: i32) {
        let count = self.results.len() as i32;
        if count == 0 {
            return;
        }
        let next = if self.selected_idx < 0 {
            if delta > 0 { 0 } else { count - 1 }
        } else {
            (self.selected_idx + delta).rem_euclid(count)
        };
        self.selected_idx = next;
        let row_h = if self.is_minimal_home() { 55.0 } else { 52.0 };
        let item_y = next as f32 * row_h;
        if item_y < self.target_scroll_y {
            self.target_scroll_y = item_y;
        } else if item_y + row_h > self.target_scroll_y + self.list_viewport_rect.h {
            self.target_scroll_y = (item_y + row_h - self.list_viewport_rect.h).max(0.0);
        }
        self.anim_active = true;
        unsafe {
            let _ = SetTimer(self.hwnd, TIMER_ANIM, 16, None);
        }
        self.trigger_rich_preview();
        self.render();
    }

    fn is_ctrl_down() -> bool {
        (unsafe { GetAsyncKeyState(VK_CONTROL.0 as i32) } as u16 & 0x8000) != 0
    }
    fn is_shift_down() -> bool {
        (unsafe { GetAsyncKeyState(VK_SHIFT.0 as i32) } as u16 & 0x8000) != 0
    }
    fn is_alt_down() -> bool {
        (unsafe { GetAsyncKeyState(VK_MENU.0 as i32) } as u16 & 0x8000) != 0
    }
}

unsafe extern "system" fn main_wndproc(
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

    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut MainWindow;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let state = &mut *ptr;

    match msg {
        WM_HOTKEY => {
            if wparam.0 as i32 == HOTKEY_ID {
                state.toggle_visibility(false);
            }
            LRESULT(0)
        }
        hooks::WM_WSX_TOGGLE_COMPACT => {
            state.toggle_visibility(false);
            LRESULT(0)
        }
        hooks::WM_WSX_START_MENU_SEARCH => {
            if state.visible {
                state.hide_window(true);
            }
            win32::send_escape_key();
            let _ = SetTimer(hwnd, 99, 70, None);
            LRESULT(0)
        }
        WM_WSX_DELAYED_START_SHOW => {
            state.show_and_focus(true);
            LRESULT(0)
        }
        hooks::WM_WSX_APPS_REFRESHED => {
            if state.visible && !state.hiding {
                state.reload_data_sync_home();
                state.render();
            }
            LRESULT(0)
        }
        hooks::WM_WSX_OPEN_SETTINGS => {
            state.open_settings();
            LRESULT(0)
        }
        hooks::WM_WSX_EXIT_APP => {
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_SETTINGS_CLOSED => {
            state.settings_hwnd = HWND::default();
            LRESULT(0)
        }
        WM_CTX_MENU_SELECT => {
            let cmd_id = wparam.0;
            let row_idx = lparam.0 as usize;
            state.menu_hwnd = HWND::default();
            state.menu_open_row = None;
            state.last_menu_closed_row = None;
            if let Some(item) = state.results.get(row_idx).cloned() {
                if cmd_id == 1 {
                    if (item.primary_action)() {
                        state.hide_window(false);
                    }
                } else if cmd_id >= 2 {
                    let ai = cmd_id - 2;
                    if let Some(act) = item.secondary_actions.get(ai) {
                        if (act.execute)() {
                            state.hide_window(false);
                        } else {
                            if act.refresh_list {
                                state.reload_data_sync_home();
                            }
                            if let Some(ref msg) = act.toast_message {
                                state.show_toast(msg.clone());
                            }
                            win32::force_foreground_window(hwnd);
                            state.render();
                        }
                    }
                }
            }
            LRESULT(0)
        }
        WM_CTX_MENU_CLOSED => {
            let return_to_owner = wparam.0 != 0;
            let row_idx = lparam.0 as usize;
            state.menu_hwnd = HWND::default();
            state.menu_open_row = None;
            state.last_menu_closed_at = Instant::now();
            state.last_menu_closed_row = Some(row_idx);
            if return_to_owner {
                if state.visible {
                    state.render();
                }
            } else if state.visible && !state.live_preview_mode && !state.hiding {
                let fg = GetForegroundWindow();
                if fg != hwnd {
                    state.hide_window(false);
                } else {
                    state.render();
                }
            }
            LRESULT(0)
        }
        WM_WSX_SETTINGS_APPLIED => {
            state.apply_hotkey_and_hooks();
            LRESULT(0)
        }
        WM_WSX_LIVE_SKIN => {
            let taken = state.pending_live_skin.lock().unwrap().take();
            if let Some((skin, op)) = taken {
                state.skin_id = skin;
                state.opacity = op;
                if state.visible {
                    state.render();
                }
            }
            LRESULT(0)
        }
        WM_WSX_LIVE_VISIBLE => {
            let taken = state.pending_live_vis.lock().unwrap().take();
            if let Some((vis, owner_raw)) = taken {
                if vis {
                    state.live_preview_mode = true;
                    state.hiding = false;
                    state.ui_mode = state.resolve_ui_mode(false);
                    state.position_window(false);
                    state.reload_data_sync_home();
                    state.visible = true;
                    state.anim_progress = 1.0;
                    let _ = owner_raw;
                    state.render();
                    let _ = ShowWindow(hwnd, SW_SHOW);
                } else {
                    state.live_preview_mode = false;
                    state.hide_window(true);
                }
            }
            LRESULT(0)
        }
        WM_WSX_SEARCH_DONE => {
            let taken = state.pending_search.lock().unwrap().take();
            if let Some(payload) = taken {
                if payload.seq == state.search_seq {
                    state.results = payload.results;
                    state.selected_idx = if state.results.is_empty() { -1 } else { 0 };
                    state.scroll_y = 0.0;
                    state.target_scroll_y = 0.0;
                    state.ensure_visible_icons();
                    state.trigger_rich_preview();
                    if state.visible {
                        state.render();
                    }
                }
            }
            LRESULT(0)
        }
        WM_WSX_ICON_READY => {
            if state.visible {
                state.render();
            }
            LRESULT(0)
        }
        WM_WSX_PREVIEW_READY => {
            let taken = state.pending_preview.lock().unwrap().take();
            if let Some(payload) = taken {
                if state.preview_path.as_deref() == Some(payload.path.as_str()) {
                    state.preview_data = payload.data;
                    if let Some(ref mut s) = state.surface {
                        s.clear_image_cache_prefix("__prev__:");
                    }
                    if state.visible {
                        state.render();
                    }
                }
            }
            LRESULT(0)
        }
        WM_TRAY_CALLBACK => {
            let ev = (lparam.0 & 0xFFFF) as u32;
            if ev == 0x0202 {
                // WM_LBUTTONUP
                state.toggle_visibility(false);
            } else if ev == 0x0205 {
                // WM_RBUTTONUP
                if let Some(ref tray) = state.tray {
                    let cmd = tray.show_context_menu(&state.config);
                    if cmd != 0 {
                        state.handle_tray_cmd(cmd);
                    }
                }
            }
            LRESULT(0)
        }
        WM_TIMER => {
            let tid = wparam.0;
            if tid == 99 {
                let _ = KillTimer(hwnd, 99);
                if win32::is_start_menu_open(hooks::get_cached_start_menu_hwnd())
                    || win32::is_search_host_open()
                {
                    win32::send_escape_key();
                }
                state.show_and_focus(true);
            } else if tid == TIMER_ANIM {
                let mut keep = false;
                let elapsed = state.anim_start.elapsed().as_secs_f32();
                let dur = if state.hiding { 0.13 } else { 0.22 };
                if state.anim_progress < 1.0 {
                    state.anim_progress = (elapsed / dur).clamp(0.0, 1.0);
                    if state.anim_progress < 1.0 {
                        keep = true;
                    }
                }
                let scroll_diff = state.target_scroll_y - state.scroll_y;
                if scroll_diff.abs() > 0.4 {
                    state.scroll_y += scroll_diff * 0.25;
                    keep = true;
                } else {
                    state.scroll_y = state.target_scroll_y;
                }
                let px_diff = state.tab_pill_target_x - state.tab_pill_x;
                let pw_diff = state.tab_pill_target_w - state.tab_pill_w;
                if px_diff.abs() > 0.4 || pw_diff.abs() > 0.4 {
                    state.tab_pill_x += px_diff * 0.26;
                    state.tab_pill_w += pw_diff * 0.26;
                    keep = true;
                } else {
                    state.tab_pill_x = state.tab_pill_target_x;
                    state.tab_pill_w = state.tab_pill_target_w;
                }
                if state.visible {
                    state.render();
                }
                if !keep {
                    let _ = KillTimer(hwnd, TIMER_ANIM);
                    state.anim_active = false;
                }
            } else if tid == TIMER_CARET {
                if state.visible && !state.hiding {
                    state.caret_visible = !state.caret_visible;
                    state.render();
                }
            } else if tid == TIMER_SEARCH_DEBOUNCE {
                let _ = KillTimer(hwnd, TIMER_SEARCH_DEBOUNCE);
                state.spawn_search_worker();
            } else if tid == TIMER_TOAST {
                let _ = KillTimer(hwnd, TIMER_TOAST);
                state.toast_text = None;
                if state.visible {
                    state.render();
                }
            } else if tid == TIMER_HIDE_FINISH {
                let _ = KillTimer(hwnd, TIMER_HIDE_FINISH);
                let _ = KillTimer(hwnd, TIMER_ANIM);
                let _ = ShowWindow(hwnd, SW_HIDE);
                if let Some(ref mut s) = state.surface {
                    s.release_buffers();
                }
                state.visible = false;
                state.hiding = false;
                state.anim_active = false;
            }
            LRESULT(0)
        }
        WM_ACTIVATE => {
            let active = (wparam.0 & 0xFFFF) != 0;
            if !active
                && state.visible
                && !state.live_preview_mode
                && !state.hiding
                && state.menu_hwnd.0.is_null()
                && state.menu_open_row.is_none()
            {
                if state.last_shown_at.elapsed() >= Duration::from_millis(200) {
                    state.hide_window(false);
                }
            }
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            let _ = ValidateRect(hwnd, None);
            if state.visible {
                state.render();
            }
            LRESULT(0)
        }
        WM_SIZE => {
            let w = (lparam.0 & 0xFFFF) as u32;
            let h = ((lparam.0 >> 16) & 0xFFFF) as u32;
            let dpi = win32::get_window_dpi_scale(hwnd);
            if let Some(ref mut s) = state.surface {
                let _ = s.resize(w, h, dpi);
            }
            if state.visible {
                state.render();
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let dpi = state.surface.as_ref().map(|s| s.dpi_scale()).unwrap_or(1.0);
            state.hover_pos = (
                (lparam.0 & 0xFFFF) as i16 as f32 / dpi,
                ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / dpi,
            );
            state.hover_row = state
                .hits
                .iter()
                .rev()
                .find_map(|h| match h.tag {
                    HitTag::ListRow(i) if h.rect.contains(state.hover_pos.0, state.hover_pos.1) => Some(i),
                    _ => None,
                });
            if state.visible {
                state.render();
            }
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) as i16) as f32;
            state.target_scroll_y = (state.target_scroll_y - delta * 0.45).clamp(0.0, state.max_scroll_y);
            state.anim_active = true;
            let _ = SetTimer(hwnd, TIMER_ANIM, 16, None);
            LRESULT(0)
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            let dpi = state.surface.as_ref().map(|s| s.dpi_scale()).unwrap_or(1.0);
            let px = (lparam.0 & 0xFFFF) as i16 as f32 / dpi;
            let py = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / dpi;
            let hit = state
                .hits
                .iter()
                .rev()
                .find(|h| h.rect.contains(px, py))
                .map(|h| h.tag.clone());
            if let Some(tag) = hit {
                state.handle_hit(tag);
            }
            LRESULT(0)
        }
        WM_RBUTTONDOWN => {
            let dpi = state.surface.as_ref().map(|s| s.dpi_scale()).unwrap_or(1.0);
            let px = (lparam.0 & 0xFFFF) as i16 as f32 / dpi;
            let py = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / dpi;
            let row = state.hits.iter().rev().find_map(|h| match h.tag {
                HitTag::ListRow(i) if h.rect.contains(px, py) => Some(i),
                _ => None,
            });
            if let Some(i) = row {
                state.selected_idx = i as i32;
                state.render();
                state.show_row_context_menu(i, None, true);
            }
            LRESULT(0)
        }
        WM_IME_STARTCOMPOSITION => {
            let dpi = state.surface.as_ref().map(|s| s.dpi_scale()).unwrap_or(1.0);
            state.input.position_ime_candidate(
                hwnd,
                (state.caret_dip_xy.0 * dpi).round() as i32,
                (state.caret_dip_xy.1 * dpi).round() as i32,
            );
            // 不交给 DefWindowProcW，防止弹出白色旧式默认组合浮框遮挡输入框
            LRESULT(0)
        }
        WM_IME_COMPOSITION => {
            let changed = state.input.handle_ime_composition(hwnd, lparam.0);
            if changed {
                state.force_results_view = false;
                state.schedule_search(false);
            }
            state.caret_visible = true;
            state.render();
            let dpi = state.surface.as_ref().map(|s| s.dpi_scale()).unwrap_or(1.0);
            state.input.position_ime_candidate(
                hwnd,
                (state.caret_dip_xy.0 * dpi).round() as i32,
                (state.caret_dip_xy.1 * dpi).round() as i32,
            );
            // 完全自绘并自行提交 GCS_RESULTSTR，绝不再转交 DefWindowProcW（杜绝中文重复上屏与白色组合框）
            LRESULT(0)
        }
        WM_IME_ENDCOMPOSITION => {
            state.input.ime_comp.clear();
            if state.visible {
                state.render();
            }
            LRESULT(0)
        }
        WM_IME_CHAR => LRESULT(0),
        WM_CHAR => {
            let code = wparam.0 as u16;
            if let Some(ch) = char::from_u32(code as u32) {
                if !MainWindow::is_ctrl_down() && state.input.insert_char(ch) {
                    state.force_results_view = false;
                    state.caret_visible = true;
                    state.schedule_search(false);
                    state.render();
                }
            }
            LRESULT(0)
        }
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            let vk = wparam.0 as u16;
            let ctrl = MainWindow::is_ctrl_down();
            let shift = MainWindow::is_shift_down();
            let alt = MainWindow::is_alt_down();

            if alt && vk == VK_LEFT.0 {
                state.hide_window(true);
                win32::send_win_key();
                return LRESULT(0);
            }
            if vk == VK_ESCAPE.0 {
                state.hide_window(false);
                return LRESULT(0);
            }
            if vk == VK_TAB.0 {
                const ORDER: &[SearchCategory] = &[
                    SearchCategory::All,
                    SearchCategory::App,
                    SearchCategory::File,
                    SearchCategory::Setting,
                    SearchCategory::Command,
                ];
                let idx = ORDER.iter().position(|&c| c == state.active_filter).unwrap_or(0);
                state.handle_hit(HitTag::Tab(ORDER[(idx + 1) % ORDER.len()]));
                return LRESULT(0);
            }
            if vk == VK_DOWN.0 {
                if state.is_launchpad_mode() {
                    state.force_results_view = true;
                    state.schedule_search(true);
                } else {
                    state.move_selection(1);
                }
                return LRESULT(0);
            }
            if vk == VK_UP.0 {
                if !state.is_launchpad_mode() {
                    state.move_selection(-1);
                }
                return LRESULT(0);
            }
            if vk == VK_RETURN.0 {
                if state.is_launchpad_mode() {
                    state.force_results_view = true;
                    state.schedule_search(true);
                } else {
                    let target = if state.selected_idx >= 0 {
                        state.selected_idx as usize
                    } else {
                        0
                    };
                    if target < state.results.len() {
                        state.execute_row(target, ctrl);
                    }
                }
                return LRESULT(0);
            }
            if vk == VK_APPS.0 || (vk == VK_F10.0 && shift) {
                if state.selected_idx >= 0 {
                    state.show_row_context_menu(state.selected_idx as usize, None, true);
                }
                return LRESULT(0);
            }
            if vk == VK_BACK.0 {
                if state.input.backspace() {
                    state.caret_visible = true;
                    state.schedule_search(false);
                    state.render();
                }
                return LRESULT(0);
            }
            if vk == VK_DELETE.0 {
                if state.input.delete_forward() {
                    state.caret_visible = true;
                    state.schedule_search(false);
                    state.render();
                }
                return LRESULT(0);
            }
            if vk == VK_LEFT.0 {
                state.input.move_left(shift);
                state.caret_visible = true;
                state.render();
                return LRESULT(0);
            }
            if vk == VK_RIGHT.0 {
                state.input.move_right(shift);
                state.caret_visible = true;
                state.render();
                return LRESULT(0);
            }
            if vk == VK_HOME.0 {
                state.input.move_home(shift);
                state.caret_visible = true;
                state.render();
                return LRESULT(0);
            }
            if vk == VK_END.0 {
                state.input.move_end(shift);
                state.caret_visible = true;
                state.render();
                return LRESULT(0);
            }
            if ctrl {
                match vk {
                    0x41 => {
                        // Ctrl+A
                        state.input.select_all();
                        state.render();
                        return LRESULT(0);
                    }
                    0x43 => {
                        // Ctrl+C
                        state.input.copy_selection();
                        return LRESULT(0);
                    }
                    0x58 => {
                        // Ctrl+X
                        if state.input.cut_selection() {
                            state.schedule_search(false);
                            state.render();
                        }
                        return LRESULT(0);
                    }
                    0x56 => {
                        // Ctrl+V
                        if state.input.paste() {
                            state.schedule_search(true);
                            state.render();
                        }
                        return LRESULT(0);
                    }
                    _ => {}
                }
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_CLOSE => {
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => {
            state.close_context_menu();
            hooks::uninstall_all();
            if state.hotkey_registered {
                let _ = UnregisterHotKey(hwnd, HOTKEY_ID);
            }
            state.engine.dispose();
            state.tray.take();
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            drop(Box::from_raw(ptr));
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
