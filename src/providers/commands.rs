use crate::config::ConfigService;
use crate::models::{ActionFn, SearchAction, SearchCategory, SearchResult};
use crate::native::win32;
use crate::pinyin;
use std::process::Command;
use std::sync::Arc;

#[derive(Clone)]
pub struct SystemCallbacks {
    pub open_settings: ActionFn,
    pub refresh_apps: ActionFn,
    pub exit_app: ActionFn,
}

/// 返回紧凑浮窗底部的快捷系统操作（静音 / 取消静音系统音频）。
pub fn get_quick_toggle_action() -> SearchResult {
    SearchResult {
        id: "cmd:mute".to_string(),
        title: "静音 / 取消静音系统音频".to_string(),
        subtitle: "快捷开关系统扬声器静音状态".to_string(),
        category: SearchCategory::Command,
        score: 400,
        glyph: "\u{E767}",
        icon_key: None,
        icon_target: None,
        icon_is_uwp: false,
        target_path: None,
        arguments: None,
        detail_fields: vec![
            ("类型".to_string(), "快捷系统操作".to_string()),
            ("功能".to_string(), "切换系统默认音频输出静音状态".to_string()),
        ],
        primary_action: Arc::new(|| {
            win32::send_volume_mute_key();
            true
        }),
        secondary_actions: vec![
            SearchAction::new("打开声音设置", "\u{E767}", "", false, || {
                win32::shell_open("ms-settings:sound", None, false);
                true
            }),
            SearchAction::new("音量合成器", "\u{E9E9}", "", false, || {
                win32::shell_open("ms-settings:apps-volume", None, false);
                true
            }),
        ],
        relative_time_text: String::new(),
        is_quick_action: true,
        highlight_query: None,
        group_header: None,
    }
}

pub fn search_commands(query: &str, cb: &SystemCallbacks) -> Vec<SearchResult> {
    if query.trim().is_empty() {
        return Vec::new();
    }

    let items: Vec<(&str, &str, &str, &str, &'static str, ActionFn)> = vec![
        (
            "cmd:settings",
            "WinSearchX 设置",
            "修改快捷键、Win+S 接管、皮肤透明度与开机自启",
            "shezhi sz settings config winsearchx 设置",
            "\u{E713}",
            cb.open_settings.clone(),
        ),
        (
            "cmd:reindex",
            "刷新应用搜索索引",
            "重新扫描开始菜单与 UWP 已安装应用列表",
            "shuaxin sx reindex refresh 索引 刷新",
            "\u{E72C}",
            cb.refresh_apps.clone(),
        ),
        (
            "cmd:mute",
            "静音 / 取消静音系统音频",
            "快捷开关系统扬声器静音状态",
            "jingyin jy mute audio 静音 声音",
            "\u{E767}",
            Arc::new(|| {
                win32::send_volume_mute_key();
                true
            }),
        ),
        (
            "cmd:lock",
            "锁定屏幕 (Lock)",
            "立即锁定当前 Windows 桌面会话",
            "suoping sp lock 锁屏",
            "\u{E72E}",
            Arc::new(|| {
                win32::lock_workstation();
                true
            }),
        ),
        (
            "cmd:sleep",
            "睡眠 (Sleep)",
            "让电脑进入低功耗睡眠状态",
            "shuimian sm sleep 睡眠 休眠",
            "\u{E708}",
            Arc::new(|| {
                win32::sleep_system();
                true
            }),
        ),
        (
            "cmd:emptybin",
            "清空回收站",
            "清理 Windows 回收站中的所有已删除文件",
            "huishouzhan hsz qingkong recycle bin 回收站",
            "\u{E74D}",
            Arc::new(|| {
                win32::empty_recycle_bin();
                true
            }),
        ),
        (
            "cmd:restartexplorer",
            "重启 Windows 资源管理器",
            "结束并重新拉起 explorer.exe 刷新任务栏与桌面",
            "ziyuanguanliqi explorer restart 重启资源管理器",
            "\u{E777}",
            Arc::new(|| {
                let _ = Command::new("taskkill")
                    .args(["/F", "/IM", "explorer.exe"])
                    .status();
                win32::shell_open("explorer.exe", None, false);
                true
            }),
        ),
        (
            "cmd:restartpc",
            "重启电脑 (Restart)",
            "弹出确认后重新启动计算机",
            "chongqi cq zq restart reboot 重启",
            "\u{E777}",
            Arc::new(|| {
                if win32::confirm_warning(
                    "WinSearchX 安全确认",
                    "确定要立即重启电脑吗？请先保存好未保存的工作。",
                ) {
                    let _ = Command::new("shutdown.exe").args(["/r", "/t", "0"]).spawn();
                }
                true
            }),
        ),
        (
            "cmd:shutdownpc",
            "关机 (Shutdown)",
            "弹出确认后关闭计算机",
            "guanji gj shutdown 关机",
            "\u{E7E8}",
            Arc::new(|| {
                if win32::confirm_warning(
                    "WinSearchX 安全确认",
                    "确定要立即关闭电脑吗？请先保存好未保存的工作。",
                ) {
                    let _ = Command::new("shutdown.exe").args(["/s", "/t", "0"]).spawn();
                }
                true
            }),
        ),
        (
            "cmd:exit",
            "退出 WinSearchX",
            "完全关闭 WinSearchX 后台搜索服务",
            "tuichu tc exit quit 退出",
            "\u{E8BB}",
            cb.exit_app.clone(),
        ),
    ];

    let mut out = Vec::new();
    for (id, title, sub, kw, glyph, act) in items {
        let score = pinyin::match_score(query, title, None, Some(kw));
        if score <= 0 {
            continue;
        }
        out.push(SearchResult {
            id: id.to_string(),
            title: title.to_string(),
            subtitle: sub.to_string(),
            category: SearchCategory::Command,
            score,
            glyph,
            icon_key: None,
            icon_target: None,
            icon_is_uwp: false,
            target_path: None,
            arguments: None,
            detail_fields: vec![
                ("类型".to_string(), "系统快捷命令".to_string()),
                ("说明".to_string(), sub.to_string()),
            ],
            primary_action: act,
            secondary_actions: Vec::new(),
            relative_time_text: String::new(),
            is_quick_action: false,
            highlight_query: None,
            group_header: None,
        });
    }
    out
}

/// 网页直达搜索：支持 `bd` / `bing` / `g` / `gh` 前缀与默认引擎兜底。
pub fn search_web(query: &str, config: &ConfigService) -> Vec<SearchResult> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }

    let (engine, term, score) = parse_web_prefix(trimmed, &config.get().web_search_engine);
    if term.is_empty() {
        return Vec::new();
    }
    let url = build_web_url(engine, term);
    let open_url = url.clone();
    let copy_url = url.clone();

    vec![SearchResult {
        id: format!("web:{engine}"),
        title: format!("使用 {engine} 搜索 “{term}”"),
        subtitle: url.clone(),
        category: SearchCategory::Web,
        score,
        glyph: "\u{E774}",
        icon_key: None,
        icon_target: None,
        icon_is_uwp: false,
        target_path: Some(url.clone()),
        arguments: None,
        detail_fields: vec![
            ("搜索引擎".to_string(), engine.to_string()),
            ("搜索内容".to_string(), term.to_string()),
        ],
        primary_action: Arc::new(move || {
            win32::shell_open(&open_url, None, false);
            true
        }),
        secondary_actions: vec![SearchAction::new(
            "复制搜索链接",
            "\u{E71B}",
            "Ctrl+Enter",
            true,
            move || {
                win32::copy_text_to_clipboard(&copy_url);
                true
            },
        )],
        relative_time_text: String::new(),
        is_quick_action: false,
        highlight_query: None,
        group_header: None,
    }]
}

fn parse_web_prefix<'a>(input: &'a str, default_engine: &str) -> (&'static str, &'a str, i32) {
    let low = input.to_ascii_lowercase();
    if low.starts_with("bd ") {
        return ("百度", input[3..].trim(), 930);
    }
    if low.starts_with("bing ") {
        return ("Bing", input[5..].trim(), 930);
    }
    if low.starts_with("g ") {
        return ("Google", input[2..].trim(), 930);
    }
    if low.starts_with("gh ") {
        return ("GitHub", input[3..].trim(), 930);
    }
    let eng = match default_engine {
        "Baidu" | "百度" => "百度",
        "Google" => "Google",
        "GitHub" => "GitHub",
        _ => "Bing",
    };
    (eng, input, 110)
}

fn build_web_url(engine: &str, term: &str) -> String {
    let encoded = percent_encode(term);
    match engine {
        "百度" => format!("https://www.baidu.com/s?wd={encoded}"),
        "Google" => format!("https://www.google.com/search?q={encoded}"),
        "GitHub" => format!("https://github.com/search?q={encoded}"),
        _ => format!("https://www.bing.com/search?q={encoded}"),
    }
}

fn percent_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 2);
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else if b == b' ' {
            out.push_str("%20");
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}
