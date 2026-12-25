use crate::history::HistoryService;
use crate::models::{SearchAction, SearchCategory, SearchResult};
use crate::native::win32;
use crate::pinyin;
use std::sync::Arc;

struct SettingEntry {
    id: &'static str,
    title: &'static str,
    subtitle: &'static str,
    target: &'static str,
    args: Option<&'static str>,
    keywords: &'static str,
    glyph: &'static str,
    can_admin: bool,
}

const ENTRIES: &[SettingEntry] = &[
    SettingEntry { id: "set:settings", title: "Windows 设置", subtitle: "打开 Windows 系统设置主页", target: "ms-settings:", args: None, keywords: "shezhi sz settings system", glyph: "\u{E713}", can_admin: false },
    SettingEntry { id: "set:taskmgr", title: "任务管理器", subtitle: "查看进程、性能、启动应用与服务", target: "taskmgr.exe", args: None, keywords: "rwglq renwuguanliqi taskmgr process services 进程 服务", glyph: "\u{E9D9}", can_admin: true },
    SettingEntry { id: "set:services", title: "服务 (Services)", subtitle: "管理 Windows 系统后台服务", target: "services.msc", args: None, keywords: "fuwu fw services msc", glyph: "\u{E90F}", can_admin: true },
    SettingEntry { id: "set:devmgmt", title: "设备管理器", subtitle: "查看与管理硬件驱动程序", target: "devmgmt.msc", args: None, keywords: "sbglq shebeiguanliqi devmgmt device driver 驱动", glyph: "\u{E7F4}", can_admin: true },
    SettingEntry { id: "set:control", title: "控制面板", subtitle: "打开传统 Windows 控制面板", target: "control.exe", args: None, keywords: "kzmb kongzhimianban control panel", glyph: "\u{E770}", can_admin: false },
    SettingEntry { id: "set:network", title: "网络和 Internet 设置", subtitle: "Wi-Fi、以太网、代理与 VPN 配置", target: "ms-settings:network", args: None, keywords: "wangluo wl network wifi ethernet vpn 代理", glyph: "\u{E774}", can_admin: false },
    SettingEntry { id: "set:proxy", title: "代理服务器设置", subtitle: "配置系统 HTTP/HTTPS 代理", target: "ms-settings:network-proxy", args: None, keywords: "daili dl proxy wangluo", glyph: "\u{E774}", can_admin: false },
    SettingEntry { id: "set:wifi", title: "Wi-Fi 无线网络", subtitle: "管理无线网络连接与属性", target: "ms-settings:network-wifi", args: None, keywords: "wifi wuxian 无线网络", glyph: "\u{E701}", can_admin: false },
    SettingEntry { id: "set:bluetooth", title: "蓝牙和其他设备", subtitle: "配对蓝牙耳机、键鼠与外设", target: "ms-settings:bluetooth", args: None, keywords: "lanya ly bluetooth 设备", glyph: "\u{E702}", can_admin: false },
    SettingEntry { id: "set:display", title: "显示设置", subtitle: "调整分辨率、缩放比例、刷新率与多显示器", target: "ms-settings:display", args: None, keywords: "xianshi xs display fenbianlv suofang 分辨率 缩放 屏幕", glyph: "\u{E7F8}", can_admin: false },
    SettingEntry { id: "set:sound", title: "声音设置", subtitle: "切换扬声器、麦克风与音量控制", target: "ms-settings:sound", args: None, keywords: "shengyin sy yinliang yl sound audio 音频 麦克风", glyph: "\u{E767}", can_admin: false },
    SettingEntry { id: "set:apps", title: "已安装的应用", subtitle: "查看、修改或卸载电脑上的应用", target: "ms-settings:appsfeatures", args: None, keywords: "yingyong yy xiezai xz apps uninstall 卸载", glyph: "\u{E71D}", can_admin: false },
    SettingEntry { id: "set:startup", title: "启动应用", subtitle: "管理开机自动启动的程序", target: "ms-settings:startupapps", args: None, keywords: "kaiji qidong kj qdyy startup", glyph: "\u{E7B5}", can_admin: false },
    SettingEntry { id: "set:defaultapps", title: "默认应用", subtitle: "设置默认浏览器、图片与文件打开方式", target: "ms-settings:defaultapps", args: None, keywords: "moren mr defaultapps", glyph: "\u{E737}", can_admin: false },
    SettingEntry { id: "set:storage", title: "存储设置", subtitle: "查看各磁盘占用与清理临时文件", target: "ms-settings:storagesense", args: None, keywords: "cunchu cc cipan cp storage disk 磁盘清理", glyph: "\u{EDA2}", can_admin: false },
    SettingEntry { id: "set:power", title: "电源和电池", subtitle: "调整睡眠时间与电源模式", target: "ms-settings:powersleep", args: None, keywords: "dianyuan dy shuimian sm power sleep 电池", glyph: "\u{E83F}", can_admin: false },
    SettingEntry { id: "set:update", title: "Windows 更新", subtitle: "检查系统更新、历史记录与高级选项", target: "ms-settings:windowsupdate", args: None, keywords: "gengxin gx update winupdate", glyph: "\u{E895}", can_admin: false },
    SettingEntry { id: "set:defender", title: "Windows 安全中心", subtitle: "病毒防护、防火墙与设备安全性", target: "ms-settings:windowsdefender", args: None, keywords: "anquan aq defender firewall 防火墙 杀毒", glyph: "\u{EA18}", can_admin: false },
    SettingEntry { id: "set:personalization", title: "个性化与壁纸", subtitle: "桌面背景、颜色主题与锁屏设置", target: "ms-settings:personalization", args: None, keywords: "gexinghua gxh zhuti zt bizhi 主题 壁纸", glyph: "\u{E771}", can_admin: false },
    SettingEntry { id: "set:taskbar", title: "任务栏设置", subtitle: "隐藏原生搜索框、管理任务栏图标与对齐", target: "ms-settings:taskbar", args: None, keywords: "renwulan rwl taskbar sousuo 搜索框 隐藏", glyph: "\u{E75B}", can_admin: false },
    SettingEntry { id: "set:language", title: "时间和语言", subtitle: "日期时间、系统语言与输入法键盘", target: "ms-settings:regionlanguage", args: None, keywords: "yuyan yy shuru shijian 语言 输入法", glyph: "\u{E775}", can_admin: false },
    SettingEntry { id: "set:privacy", title: "隐私和安全性", subtitle: "应用权限（相机、麦克风、位置）管理", target: "ms-settings:privacy", args: None, keywords: "yinsi ys anquan privacy camera mic", glyph: "\u{E72E}", can_admin: false },
    SettingEntry { id: "set:about", title: "系统信息 (关于)", subtitle: "查看 CPU、内存、系统版本号与设备名称", target: "ms-settings:about", args: None, keywords: "guanyu gy banben bb about system info 版本", glyph: "\u{E946}", can_admin: false },
    SettingEntry { id: "set:accounts", title: "账户与登录选项", subtitle: "管理 Windows 用户账户、PIN 与密码", target: "ms-settings:yourinfo", args: None, keywords: "zhanghu zh denglu account pin", glyph: "\u{E77B}", can_admin: false },
    SettingEntry { id: "set:regedit", title: "注册表编辑器", subtitle: "打开 Windows 注册表编辑器 (regedit)", target: "regedit.exe", args: None, keywords: "zhucebiao zcb regedit registry", glyph: "\u{E713}", can_admin: true },
    SettingEntry { id: "set:env", title: "环境变量设置", subtitle: "打开系统属性设置 PATH 与环境变量", target: "rundll32.exe", args: Some("sysdm.cpl,EditEnvironmentVariables"), keywords: "huanjingbianliang hjbl env path", glyph: "\u{E943}", can_admin: false },
    SettingEntry { id: "set:diskmgmt", title: "磁盘管理", subtitle: "管理硬盘分区、盘符与卷", target: "diskmgmt.msc", args: None, keywords: "cipan cp diskmgmt partition 分区", glyph: "\u{EDA2}", can_admin: true },
    SettingEntry { id: "set:eventvwr", title: "事件查看器", subtitle: "排查系统与应用程序崩溃日志", target: "eventvwr.msc", args: None, keywords: "shijian sj rizhi rz eventvwr log", glyph: "\u{E7BA}", can_admin: true },
    SettingEntry { id: "set:resmon", title: "资源监视器", subtitle: "详细监控 CPU、内存、磁盘 I/O 与网络端口", target: "resmon.exe", args: None, keywords: "ziyuan zy resmon 监控 端口", glyph: "\u{E9D9}", can_admin: true },
    SettingEntry { id: "set:cmd", title: "命令提示符 (CMD)", subtitle: "启动 Windows 命令提示符", target: "cmd.exe", args: None, keywords: "cmd mingling minglitishifu 终端", glyph: "\u{E756}", can_admin: true },
    SettingEntry { id: "set:terminal", title: "Windows 终端 (Terminal)", subtitle: "打开新版 Windows Terminal", target: "wt.exe", args: None, keywords: "terminal wt zhongduan 终端", glyph: "\u{E756}", can_admin: true },
    SettingEntry { id: "set:powershell", title: "Windows PowerShell", subtitle: "启动 PowerShell 命令行环境", target: "powershell.exe", args: None, keywords: "powershell ps 命令行 终端", glyph: "\u{E756}", can_admin: true },
    SettingEntry { id: "set:mstsc", title: "远程桌面连接 (mstsc)", subtitle: "连接远程 Windows 电脑或服务器", target: "mstsc.exe", args: None, keywords: "yuancheng yc mstsc rdp", glyph: "\u{E8AF}", can_admin: false },
    SettingEntry { id: "set:snip", title: "截图工具", subtitle: "打开 Windows 屏幕截图工具", target: "explorer.exe", args: Some("ms-screenclip:"), keywords: "jietu jt snip screenclip 截屏", glyph: "\u{E722}", can_admin: false },
    SettingEntry { id: "set:calc", title: "Windows 计算器", subtitle: "打开系统原生计算器", target: "calc.exe", args: None, keywords: "jisuanqi jsq calc calculator", glyph: "\u{E8EF}", can_admin: false },
    SettingEntry { id: "set:notepad", title: "记事本", subtitle: "打开 Windows 记事本", target: "notepad.exe", args: None, keywords: "jishiben jsb notepad 文本", glyph: "\u{E70B}", can_admin: false },
];

pub fn search(query: &str, history: &HistoryService) -> Vec<SearchResult> {
    if query.trim().is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    for e in ENTRIES {
        let mut score = pinyin::match_score(query, e.title, None, Some(e.keywords));
        if score <= 0 {
            continue;
        }
        score += history.get_launch_boost(e.id);
        out.push(to_result(e, score, history.clone()));
    }
    out
}

pub fn get_quick_tools(history: &HistoryService) -> Vec<SearchResult> {
    const QUICK_IDS: &[&str] = &[
        "set:taskmgr",
        "set:settings",
        "set:network",
        "set:services",
        "set:taskbar",
        "set:terminal",
    ];
    ENTRIES
        .iter()
        .filter(|e| QUICK_IDS.contains(&e.id))
        .map(|e| to_result(e, 400 + history.get_launch_boost(e.id), history.clone()))
        .collect()
}

fn to_result(e: &'static SettingEntry, score: i32, history: HistoryService) -> SearchResult {
    let mut actions = Vec::new();
    if e.can_admin {
        let hist = history.clone();
        actions.push(SearchAction::new(
            "以管理员身份运行",
            "\u{E7EF}",
            "Ctrl+Enter",
            true,
            move || {
                hist.record_launch(e.id);
                win32::shell_open(e.target, e.args, true);
                true
            },
        ));
    }
    let cmd_text = match e.args {
        Some(a) => format!("{} {a}", e.target),
        None => e.target.to_string(),
    };
    let copy_cmd = cmd_text.clone();
    actions.push(SearchAction::new(
        "复制启动命令 / URI",
        "\u{E8C8}",
        "",
        false,
        move || {
            win32::copy_text_to_clipboard(&copy_cmd);
            true
        },
    ));

    let hist_primary = history;
    SearchResult {
        id: e.id.to_string(),
        title: e.title.to_string(),
        subtitle: e.subtitle.to_string(),
        category: SearchCategory::Setting,
        score,
        glyph: e.glyph,
        icon_key: None,
        icon_target: None,
        icon_is_uwp: false,
        target_path: Some(e.target.to_string()),
        arguments: e.args.map(|s| s.to_string()),
        detail_fields: vec![
            ("类型".to_string(), "Windows 系统设置 / 工具".to_string()),
            ("执行目标".to_string(), cmd_text),
        ],
        primary_action: Arc::new(move || {
            hist_primary.record_launch(e.id);
            win32::shell_open(e.target, e.args, false);
            true
        }),
        secondary_actions: actions,
        relative_time_text: String::new(),
        is_quick_action: false,
        highlight_query: None,
        group_header: None,
    }
}
