use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;

/// 应用程序持久化配置模型（PascalCase 键名，100% 向下兼容旧版 config.json）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct AppConfig {
    /// 备用全局快捷键（默认 Alt + S）。
    pub hotkey: String,
    /// 是否启用低级键盘钩子接管系统 Win + S 快捷键。
    pub intercept_win_s: bool,
    /// 是否自动接管点击开始菜单顶部搜索框。
    pub auto_takeover_system_search: bool,
    /// 是否接管任务栏原生搜索图标 / 搜索框点击。
    pub takeover_taskbar_search: bool,
    /// 搜索面板是否贴合任务栏上方显示（false 时屏幕居中显示，向下兼容）。
    pub dock_to_taskbar: bool,
    /// 面板弹出对齐模式：Auto / Left / Center / ScreenCenter。
    pub panel_alignment: String,
    /// 界面皮肤预设：Acrylic / Mica / LiquidGlass / AuroraGlass / FrostedWhite / LightMica / PureTransparent / SolidDark。
    pub skin: String,
    /// 界面布局模式：Win11Adaptive（默认双形态极简） / ClassicLaunchpad（经典启动台）。
    pub layout_mode: String,
    /// 主搜索面板背景不透明度（0.15 ~ 1.0）。
    pub background_opacity: f64,
    /// 贴合任务栏时是否自动适配系统开始菜单的高度与宽度。
    pub auto_adapt_start_menu_size: bool,
    /// 是否随 Windows 登录自动启动。
    pub start_with_windows: bool,
    /// 默认网页搜索引擎（Bing / Baidu / Google / GitHub）。
    pub web_search_engine: String,
    /// 文件搜索引擎策略：Auto（内置 NTFS MFT → Everything → 目录索引）/ NtfsBuiltin / Everything / DirectoryIndex。
    pub file_search_engine: String,
    /// 文件搜索最大返回条数。
    pub max_file_results: usize,
    /// 最近搜索关键词列表。
    pub recent_queries: Vec<String>,
    /// 各搜索项历史启动次数（键为 SearchResult.id）。
    pub launch_counts: HashMap<String, i32>,
    /// 各搜索项最近一次启动 UTC 时间戳（.NET DateTime.Ticks，兼容旧数据）。
    pub last_launch_utc_ticks: HashMap<String, i64>,
    /// 从“最近使用”列表中手动移除并隐藏的应用 ID 列表。
    pub hidden_recent_ids: Vec<String>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            hotkey: "Alt + S".to_string(),
            intercept_win_s: true,
            auto_takeover_system_search: true,
            takeover_taskbar_search: true,
            dock_to_taskbar: true,
            panel_alignment: "Auto".to_string(),
            skin: "Acrylic".to_string(),
            layout_mode: "Win11Adaptive".to_string(),
            background_opacity: 0.65,
            auto_adapt_start_menu_size: true,
            start_with_windows: false,
            web_search_engine: "Bing".to_string(),
            file_search_engine: "Auto".to_string(),
            max_file_results: 50,
            recent_queries: Vec::new(),
            launch_counts: HashMap::new(),
            last_launch_utc_ticks: HashMap::new(),
            hidden_recent_ids: Vec::new(),
        }
    }
}

/// 搜索结果分类枚举。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SearchCategory {
    All = 0,
    App = 1,
    File = 2,
    Setting = 3,
    Calculator = 4,
    Command = 5,
    Web = 6,
}

impl SearchCategory {
    pub fn label(self) -> &'static str {
        match self {
            SearchCategory::All => "全部",
            SearchCategory::App => "应用",
            SearchCategory::File => "文件",
            SearchCategory::Setting => "设置",
            SearchCategory::Calculator => "计算",
            SearchCategory::Command => "命令",
            SearchCategory::Web => "网页",
        }
    }
}

/// 动作回调类型：返回 true 表示执行后隐藏主搜索窗口。
pub type ActionFn = Arc<dyn Fn() -> bool + Send + Sync>;

/// 搜索结果项的辅助动作（用于右键菜单、预览卡片按钮及 Ctrl+Enter 快捷动作）。
#[derive(Clone)]
pub struct SearchAction {
    pub title: String,
    pub glyph: &'static str,
    pub shortcut_hint: String,
    pub show_in_preview: bool,
    pub is_danger: bool,
    pub separator_before: bool,
    pub refresh_list: bool,
    pub toast_message: Option<String>,
    pub execute: ActionFn,
}

impl SearchAction {
    pub fn new(
        title: impl Into<String>,
        glyph: &'static str,
        shortcut_hint: impl Into<String>,
        show_in_preview: bool,
        execute: impl Fn() -> bool + Send + Sync + 'static,
    ) -> Self {
        Self {
            title: title.into(),
            glyph,
            shortcut_hint: shortcut_hint.into(),
            show_in_preview,
            is_danger: false,
            separator_before: false,
            refresh_list: false,
            toast_message: None,
            execute: Arc::new(execute),
        }
    }

    pub fn with_danger(mut self, danger: bool) -> Self {
        self.is_danger = danger;
        self
    }

    pub fn with_separator(mut self) -> Self {
        self.separator_before = true;
        self
    }

    pub fn with_refresh_list(mut self) -> Self {
        self.refresh_list = true;
        self
    }

    pub fn with_toast(mut self, msg: impl Into<String>) -> Self {
        self.toast_message = Some(msg.into());
        self
    }
}

/// 统一搜索结果数据模型。
#[derive(Clone)]
pub struct SearchResult {
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub category: SearchCategory,
    pub score: i32,
    pub glyph: &'static str,
    /// 可选图标缓存键（通常为本地路径或 AUMID）。
    pub icon_key: Option<String>,
    /// 图标提取目标（本地路径 / .lnk / UWP AUMID）。
    pub icon_target: Option<String>,
    pub icon_is_uwp: bool,
    pub target_path: Option<String>,
    pub arguments: Option<String>,
    pub detail_fields: Vec<(String, String)>,
    pub primary_action: ActionFn,
    pub secondary_actions: Vec<SearchAction>,
    /// 极简列表相对时间文案（例如“8 分钟前”“4 天前”）。
    pub relative_time_text: String,
    /// 是否为紧凑浮窗底部的快捷系统操作。
    pub is_quick_action: bool,
    /// 关键词或拼音高亮查询串。
    pub highlight_query: Option<String>,
    /// 结果分组标题（例如“最佳匹配”“应用程序”）。
    pub group_header: Option<String>,
}

impl SearchResult {
    pub fn compact_subtitle(&self) -> String {
        if self.is_quick_action {
            "操作".to_string()
        } else if !self.relative_time_text.is_empty() {
            format!("{} · {}", self.relative_time_text, self.category.label())
        } else {
            self.category.label().to_string()
        }
    }

    pub fn is_calc_preview(&self) -> bool {
        self.arguments
            .as_deref()
            .is_some_and(|a| a.starts_with("CALC|"))
    }

    pub fn is_color_preview(&self) -> bool {
        self.arguments
            .as_deref()
            .is_some_and(|a| a.starts_with("COLOR|"))
    }
}

/// 界面当前激活形态。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActiveUiMode {
    /// 图一：紧凑极简浮窗（任务栏 / 热键唤出，底部搜索框）。
    CompactMinimal,
    /// 图二：开始菜单极简大面板（开始菜单搜索栏唤出，顶部胶囊搜索框）。
    StartMinimal,
    /// 经典启动台模式（5 列常用应用网格 + 双栏富媒体预览）。
    ClassicLaunchpad,
}
