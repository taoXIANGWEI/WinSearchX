use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use winsearchx::config::ConfigService;
use winsearchx::engine::SearchEngine;
use winsearchx::history::{current_utc_dotnet_ticks, format_relative_seconds, HistoryService};
use winsearchx::models::{AppConfig, SearchCategory};
use winsearchx::pinyin;
use winsearchx::providers::apps::AppSearchProvider;
use winsearchx::providers::calculator;
use winsearchx::providers::commands::SystemCallbacks;
use winsearchx::providers::files::FileSearchProvider;
use winsearchx::providers::preview;
use winsearchx::providers::settings;
use winsearchx::skins::{get_skin, next_skin_id, ALL_SKINS};

fn temp_test_dir(tag: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let p = std::env::temp_dir().join(format!("wsx_rust_test_{tag}_{nanos}"));
    fs::create_dir_all(&p).unwrap();
    p
}

#[test]
fn test_pinyin_initials_and_scoring() {
    assert_eq!(pinyin::get_initials("微信"), "wx");
    assert_eq!(pinyin::get_initials("任务管理器"), "rwglq");
    assert_eq!(pinyin::get_initials("计算器"), "jsq");
    assert!(pinyin::match_score("rwglq", "任务管理器", None, None) >= 800);
    assert!(pinyin::match_score("wx", "微信", None, None) >= 800);
    assert_eq!(pinyin::match_score("zzzznonexist", "微信", None, None), 0);
}

#[test]
fn test_highlight_utf16_ranges() {
    let r1 = pinyin::find_highlight_utf16_ranges("Visual Studio Code", "studio");
    assert_eq!(r1, vec![(7, 6)]);

    let r2 = pinyin::find_highlight_utf16_ranges("任务管理器", "rwglq");
    assert_eq!(r2, vec![(0, 5)]);

    let r3 = pinyin::find_highlight_utf16_ranges("Visual Studio Code", "vis code");
    assert_eq!(r3.len(), 2);
}

#[test]
fn test_calculator_and_color_parser() {
    assert_eq!(calculator::try_evaluate("(12 + 8) * 3.5").unwrap().1, "70");
    assert_eq!(calculator::try_evaluate("sqrt(144) + 2^3").unwrap().1, "20");
    assert_eq!(calculator::try_evaluate("0xFF").unwrap().1, "255");
    assert_eq!(calculator::try_evaluate("0.1 + 0.2").unwrap().1, "0.3");

    let calc_res = calculator::search("12 + 34");
    assert_eq!(calc_res.len(), 1);
    assert!(calc_res[0].arguments.as_deref().unwrap().starts_with("CALC|"));

    let c1 = calculator::try_parse_color("#4CC2FF").unwrap();
    assert_eq!(c1.normalized_hex, "#4CC2FF");
    assert_eq!(c1.rgb_text, "rgb(76, 194, 255)");
    assert_eq!(c1.hsl_text, "hsl(200°, 100%, 65%)");

    let c2 = calculator::try_parse_color("#0af").unwrap();
    assert_eq!(c2.normalized_hex, "#00AAFF");

    let c3 = calculator::try_parse_color("rgb(20, 30, 40)").unwrap();
    assert!(!c3.is_light);
}

#[test]
fn test_relative_time_formatting() {
    assert_eq!(format_relative_seconds(15), "刚刚");
    assert_eq!(format_relative_seconds(8 * 60), "8 分钟前");
    assert_eq!(format_relative_seconds(2 * 3600), "2 小时前");
    assert_eq!(format_relative_seconds(4 * 86_400), "4 天前");
    assert_eq!(format_relative_seconds(65 * 86_400), "2 个月前");
}

#[test]
fn test_skins_and_contrast() {
    assert_eq!(ALL_SKINS.len(), 8);
    let mut cur = "Acrylic";
    for _ in 0..ALL_SKINS.len() {
        cur = next_skin_id(cur);
    }
    assert_eq!(cur, "Acrylic");

    for s in ALL_SKINS {
        assert!(s.default_opacity > 0.15 && s.default_opacity <= 1.0);
        let found = get_skin(s.id);
        assert_eq!(found.id, s.id);
    }

    assert!(get_skin("FrostedWhite").is_light);
    assert!(get_skin("LightMica").is_light);
    assert!(!get_skin("Acrylic").is_light);

    let light_fg = get_skin("FrostedWhite").build_palette(None).primary_text;
    let dark_fg = get_skin("Acrylic").build_palette(None).primary_text;
    let light_sum = light_fg.r + light_fg.g + light_fg.b;
    let dark_sum = dark_fg.r + dark_fg.g + dark_fg.b;
    assert!(light_sum < 0.5 && dark_sum > 2.5);
}

#[test]
fn test_config_pascal_case_compatibility() {
    let legacy_json = r#"{
        "Hotkey": "Alt + F",
        "InterceptWinS": true,
        "Skin": "FrostedWhite",
        "LayoutMode": "Win11Adaptive",
        "BackgroundOpacity": 0.72,
        "LaunchCounts": { "app:lnk:Test": 3 }
    }"#;
    let cfg: AppConfig = serde_json::from_str(legacy_json).unwrap();
    assert_eq!(cfg.hotkey, "Alt + F");
    assert_eq!(cfg.skin, "FrostedWhite");
    assert_eq!(cfg.layout_mode, "Win11Adaptive");
    assert_eq!(cfg.launch_counts.get("app:lnk:Test"), Some(&3));
    assert_eq!(AppConfig::default().layout_mode, "Win11Adaptive");
}

#[test]
fn test_settings_search_and_preview_safety() {
    let dir = temp_test_dir("settings");
    let cfg = ConfigService::load_from_dir(dir.clone());
    let hist = HistoryService::new(cfg);
    assert!(!settings::search("网络", &hist).is_empty());
    assert!(settings::search("rwglq", &hist)
        .iter()
        .any(|r| r.title.contains("任务管理器")));
    assert!(!settings::search("taskmgr", &hist).is_empty());

    // 二进制含零字节文件拒绝预览
    let bin_path = dir.join("fake.txt");
    fs::write(&bin_path, b"hello\0world").unwrap();
    assert!(preview::load_text_preview(&bin_path).is_none());

    // 正常多行代码安全截取 12 行
    let txt_path = dir.join("sample.rs");
    let body = (1..=20).map(|i| format!("let x{i} = {i};")).collect::<Vec<_>>().join("\n");
    fs::write(&txt_path, body).unwrap();
    let p = preview::load_text_preview(&txt_path).unwrap();
    assert_eq!(p.shown_lines, 12);
    assert!(p.truncated);

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn test_engine_feeds_and_ranking_and_history() {
    let dir = temp_test_dir("engine");
    let cfg = ConfigService::load_from_dir(dir.clone());
    let hist = HistoryService::new(cfg.clone());
    let apps = AppSearchProvider::new(hist.clone(), Vec::new());
    let files = FileSearchProvider::new(cfg.clone(), hist.clone());
    let cb = SystemCallbacks {
        open_settings: Arc::new(|| true),
        refresh_apps: Arc::new(|| true),
        exit_app: Arc::new(|| true),
    };
    let engine = SearchEngine::new(apps, files, cfg, hist.clone(), cb);

    hist.record_launch("app:lnk:test_demo");
    let ticks = hist.get_last_launch_ticks("app:lnk:test_demo").unwrap();
    assert!(ticks <= current_utc_dotnet_ticks());

    let compact = engine.get_compact_home_feed(6);
    assert!(!compact.is_empty());
    assert!(compact.last().unwrap().is_quick_action);

    let start_recent = engine.get_minimal_start_recent_feed(8);
    assert!(start_recent.len() <= 8);

    // 直接路径搜索应返回 Tier 0 的本地文件/目录
    let path_hits = engine.search(&dir.to_string_lossy(), SearchCategory::All);
    assert!(!path_hits.is_empty());
    assert_eq!(path_hits[0].category, SearchCategory::File);

    // 若本机存在 Microsoft 应用且同时存在文件，应用必须排在文件之前
    let ms_hits = engine.search("Microsoft", SearchCategory::All);
    let first_app = ms_hits.iter().position(|r| r.category == SearchCategory::App);
    let first_file = ms_hits.iter().position(|r| r.category == SearchCategory::File);
    if let (Some(a), Some(f)) = (first_app, first_file) {
        assert!(a < f, "应用(idx={a})必须严格排在文件(idx={f})之前");
    }

    // 确认本机能扫到 > 10 个真实应用
    assert!(engine.indexed_app_count() > 10);

    engine.dispose();
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn test_app_watcher_clean_lifecycle() {
    let dir = temp_test_dir("watch");
    let cfg = ConfigService::load_from_dir(dir.clone());
    let hist = HistoryService::new(cfg);
    let apps = AppSearchProvider::new(hist, vec![dir.clone()]);
    apps.refresh_index();
    apps.start_auto_watch();
    std::thread::sleep(Duration::from_millis(100));
    apps.dispose();
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn test_ntfs_volume_detection_and_compact_index() {
    use winsearchx::native::ntfs::{list_ntfs_fixed_volumes, VolumeIndex};

    // 确认能检测到至少一个固定 NTFS 卷（CI 与本机 Windows 均满足）
    let vols = list_ntfs_fixed_volumes();
    assert!(!vols.is_empty(), "应至少检测到 1 个固定 NTFS 卷");

    // 构建模拟多级目录树，验证 FRN 父链还原、大小写不敏感匹配、路径片段过滤与增量重命名/删除
    const ROOT: u64 = 0x0005_0000_0000_0005;
    let mut idx = VolumeIndex::new('D');
    idx.upsert_node(10, ROOT, "Projects", true);
    idx.upsert_node(20, 10, "WinSearchX", true);
    idx.upsert_node(30, 20, "src", true);
    idx.upsert_node(40, 30, "ntfs_engine.rs", false);
    idx.upsert_node(41, 30, "$MFT", false); // 系统保留项应被忽略

    assert_eq!(idx.entry_count(), 4);

    let mut hits = Vec::new();
    idx.search("ntfs_engine", 10, &mut hits);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].full_path, r"D:\Projects\WinSearchX\src\ntfs_engine.rs");

    // 路径片段过滤
    hits.clear();
    idx.search(r"WinSearchX\src\ntfs", 10, &mut hits);
    assert_eq!(hits.len(), 1);

    // 模拟 USN 重命名
    idx.upsert_node(40, 30, "ntfs_fast.rs", false);
    hits.clear();
    idx.search("ntfs_engine", 10, &mut hits);
    assert!(hits.is_empty());
    idx.search("ntfs_fast", 10, &mut hits);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].full_path, r"D:\Projects\WinSearchX\src\ntfs_fast.rs");

    // 模拟 USN 删除
    idx.remove_node(40);
    hits.clear();
    idx.search("ntfs_fast", 10, &mut hits);
    assert!(hits.is_empty());
}

#[test]
fn test_file_search_engine_config_default() {
    let cfg = AppConfig::default();
    assert_eq!(cfg.file_search_engine, "Auto");
    let legacy: AppConfig = serde_json::from_str(r#"{"Skin":"Acrylic"}"#).unwrap();
    assert_eq!(legacy.file_search_engine, "Auto");
}

#[test]
fn test_remove_from_recent_and_rich_app_actions() {
    let dir = temp_test_dir("recent_hide");
    let cfg = ConfigService::load_from_dir(dir.clone());
    let hist = HistoryService::new(cfg.clone());
    let apps = AppSearchProvider::new(hist.clone(), Vec::new());
    apps.refresh_index();

    let initial = apps.get_recent_or_popular_apps(6);
    assert!(!initial.is_empty(), "应返回至少 1 个应用用于测试");

    let target = initial[0].clone();
    let titles: Vec<&str> = target
        .secondary_actions
        .iter()
        .map(|a| a.title.as_str())
        .collect();
    for expected in [
        "以管理员身份运行",
        "固定到“开始”屏幕",
        "固定到任务栏",
        "应用设置",
        "卸载",
        "从列表中移除",
    ] {
        assert!(
            titles.contains(&expected),
            "应用菜单缺少快捷操作：{expected}，实际为：{titles:?}"
        );
    }

    // 验证“从列表中移除”会持久化 HiddenRecentIds 并立即过滤首页列表
    let target_id = target.id.clone();
    hist.record_launch(&target_id);
    assert!(!hist.is_hidden_recent(&target_id));

    hist.remove_from_recent(&target_id);
    assert!(hist.is_hidden_recent(&target_id));
    assert!(cfg.get().hidden_recent_ids.contains(&target_id));
    let after_hide = apps.get_recent_or_popular_apps(20);
    assert!(
        after_hide.iter().all(|r| r.id != target_id),
        "隐藏的应用不应继续出现在最近使用列表中"
    );

    // 重新启动该应用应自动解除隐藏
    hist.record_launch(&target_id);
    assert!(!hist.is_hidden_recent(&target_id));

    apps.dispose();
    let _ = fs::remove_dir_all(dir);
}
