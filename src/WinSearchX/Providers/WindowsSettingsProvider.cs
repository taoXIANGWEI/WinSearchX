using System.Diagnostics;
using WinSearchX.Models;
using WinSearchX.Native;
using WinSearchX.Services;

namespace WinSearchX.Providers;

/// <summary>
/// Windows 11 系统设置项与常用系统管理工具直达提供器。
/// </summary>
public sealed class WindowsSettingsProvider : ISearchProvider
{
    private sealed record SettingEntry(
        string Id,
        string Title,
        string Subtitle,
        string Target,
        string? Arguments,
        string Keywords,
        string Glyph,
        bool CanRunAsAdmin = false);

    private static readonly SettingEntry[] Entries =
    {
        new("set:settings", "Windows 设置", "打开 Windows 系统设置主页", "ms-settings:", null, "shezhi sz settings system", "\uE713"),
        new("set:taskmgr", "任务管理器", "查看进程、性能、启动应用与服务", "taskmgr.exe", null, "rwglq renwuguanliqi taskmgr process services 进程 服务", "\uE9D9", true),
        new("set:services", "服务 (Services)", "管理 Windows 系统后台服务", "services.msc", null, "fuwu fw services msc", "\uE90F", true),
        new("set:devmgmt", "设备管理器", "查看与管理硬件驱动程序", "devmgmt.msc", null, "sbglq shebeiguanliqi devmgmt device driver 驱动", "\uE7F4", true),
        new("set:control", "控制面板", "打开传统 Windows 控制面板", "control.exe", null, "kzmb kongzhimianban control panel", "\uE770"),
        new("set:network", "网络和 Internet 设置", "Wi-Fi、以太网、代理与 VPN 配置", "ms-settings:network", null, "wangluo wl network wifi ethernet vpn 代理", "\uE774"),
        new("set:proxy", "代理服务器设置", "配置系统 HTTP/HTTPS 代理", "ms-settings:network-proxy", null, "daili dl proxy wangluo", "\uE774"),
        new("set:wifi", "Wi-Fi 无线网络", "管理无线网络连接与属性", "ms-settings:network-wifi", null, "wifi wuxian 无线网络", "\uE701"),
        new("set:bluetooth", "蓝牙和其他设备", "配对蓝牙耳机、键鼠与外设", "ms-settings:bluetooth", null, "lanya ly bluetooth 设备", "\uE702"),
        new("set:display", "显示设置", "调整分辨率、缩放比例、刷新率与多显示器", "ms-settings:display", null, "xianshi xs display fenbianlv suofang 分辨率 缩放 屏幕", "\uE7F8"),
        new("set:sound", "声音设置", "切换扬声器、麦克风与音量控制", "ms-settings:sound", null, "shengyin sy yinliang yl sound audio 音频 麦克风", "\uE767"),
        new("set:apps", "已安装的应用", "查看、修改或卸载电脑上的应用", "ms-settings:appsfeatures", null, "yingyong yy xiezai xz apps uninstall 卸载", "\uE71D"),
        new("set:startup", "启动应用", "管理开机自动启动的程序", "ms-settings:startupapps", null, "kaiji qidong kj qdyy startup", "\uE7B5"),
        new("set:defaultapps", "默认应用", "设置默认浏览器、图片与文件打开方式", "ms-settings:defaultapps", null, "moren mr defaultapps", "\uE737"),
        new("set:storage", "存储设置", "查看各磁盘占用与清理临时文件", "ms-settings:storagesense", null, "cunchu cc cipan cp storage disk 磁盘清理", "\uEDA2"),
        new("set:power", "电源和电池", "调整睡眠时间与电源模式", "ms-settings:powersleep", null, "dianyuan dy shuimian sm power sleep 电池", "\uE83F"),
        new("set:update", "Windows 更新", "检查系统更新、历史记录与高级选项", "ms-settings:windowsupdate", null, "gengxin gx update winupdate", "\uE895"),
        new("set:defender", "Windows 安全中心", "病毒防护、防火墙与设备安全性", "ms-settings:windowsdefender", null, "anquan aq defender firewall 防火墙 杀毒", "\uEA18"),
        new("set:personalization", "个性化与壁纸", "桌面背景、颜色主题与锁屏设置", "ms-settings:personalization", null, "gexinghua gxh zhuti zt bizhi 主题 壁纸", "\uE771"),
        new("set:taskbar", "任务栏设置", "隐藏原生搜索框、管理任务栏图标与对齐", "ms-settings:taskbar", null, "renwulan rwl taskbar sousuo 搜索框 隐藏", "\uE75B"),
        new("set:language", "时间和语言", "日期时间、系统语言与输入法键盘", "ms-settings:regionlanguage", null, "yuyan yy shuru shijian 语 言 输入法", "\uE775"),
        new("set:privacy", "隐私和安全性", "应用权限（相机、麦克风、位置）管理", "ms-settings:privacy", null, "yinsi ys anquan privacy camera mic", "\uE72E"),
        new("set:about", "系统信息 (关于)", "查看 CPU、内存、系统版本号与设备名称", "ms-settings:about", null, "guanyu gy banben bb about system info 版本", "\uE946"),
        new("set:accounts", "账户与登录选项", "管理 Windows 用户账户、PIN 与密码", "ms-settings:yourinfo", null, "zhanghu zh denglu account pin", "\uE77B"),
        new("set:regedit", "注册表编辑器", "打开 Windows 注册表编辑器 (regedit)", "regedit.exe", null, "zhucebiao zcb regedit registry", "\uE713", true),
        new("set:env", "环境变量设置", "打开系统属性设置 PATH 与环境变量", "rundll32.exe", "sysdm.cpl,EditEnvironmentVariables", "huanjingbianliang hjbl env path", "\uE943"),
        new("set:diskmgmt", "磁盘管理", "管理硬盘分区、盘符与卷", "diskmgmt.msc", null, "cipan cp diskmgmt partition 分区", "\uEDA2", true),
        new("set:eventvwr", "事件查看器", "排查系统与应用程序崩溃日志", "eventvwr.msc", null, "shijian sj rizhi rz eventvwr log", "\uE7BA", true),
        new("set:resmon", "资源监视器", "详细监控 CPU、内存、磁盘 I/O 与网络端口", "resmon.exe", null, "ziyuan zy resmon 监控 端口", "\uE9D9", true),
        new("set:cmd", "命令提示符 (CMD)", "启动 Windows 命令提示符", "cmd.exe", null, "cmd mingling minglitishifu 终端", "\uE756", true),
        new("set:terminal", "Windows 终端 (Terminal)", "打开新版 Windows Terminal", "wt.exe", null, "terminal wt zhongduan 终端", "\uE756", true),
        new("set:powershell", "Windows PowerShell", "启动 PowerShell 命令行环境", "powershell.exe", null, "powershell ps 命令行 终端", "\uE756", true),
        new("set:mstsc", "远程桌面连接 (mstsc)", "连接远程 Windows 电脑或服务器", "mstsc.exe", null, "yuancheng yc mstsc rdp", "\uE8AF"),
        new("set:snip", "截图工具", "打开 Windows 屏幕截图工具", "explorer.exe", "ms-screenclip:", "jietu jt snip screenclip 截屏", "\uE722"),
        new("set:calc", "Windows 计算器", "打开系统原生计算器", "calc.exe", null, "jisuanqi jsq calc calculator", "\uE8EF"),
        new("set:notepad", "记事本", "打开 Windows 记事本", "notepad.exe", null, "jishiben jsb notepad 文本", "\uE70B")
    };

    private readonly HistoryService _history;

    public WindowsSettingsProvider(HistoryService history)
    {
        _history = history;
    }

    public string Name => "系统设置";

    public Task<IReadOnlyList<SearchResult>> SearchAsync(string query, CancellationToken cancellationToken)
    {
        var list = new List<SearchResult>();
        if (string.IsNullOrWhiteSpace(query))
        {
            return Task.FromResult<IReadOnlyList<SearchResult>>(list);
        }

        foreach (var e in Entries)
        {
            int score = PinyinHelper.MatchScore(query, e.Title, null, e.Keywords);
            if (score <= 0) continue;

            score += _history.GetLaunchBoost(e.Id);
            list.Add(ToSearchResult(e, score));
        }

        return Task.FromResult<IReadOnlyList<SearchResult>>(list);
    }

    /// <summary>
    /// 返回若干常用快捷工具（供空搜索首页展示）。
    /// </summary>
    public IReadOnlyList<SearchResult> GetQuickTools()
    {
        string[] quickIds = { "set:taskmgr", "set:settings", "set:network", "set:services", "set:taskbar", "set:terminal" };
        var list = new List<SearchResult>();
        foreach (var e in Entries)
        {
            if (quickIds.Contains(e.Id))
            {
                list.Add(ToSearchResult(e, 400 + _history.GetLaunchBoost(e.Id)));
            }
        }
        return list;
    }

    private SearchResult ToSearchResult(SettingEntry e, int score)
    {
        var actions = new List<SearchAction>();
        if (e.CanRunAsAdmin)
        {
            actions.Add(new SearchAction
            {
                Title = "以管理员身份运行",
                Glyph = "\uE7EF",
                ShortcutHint = "Ctrl+Enter",
                ShowInPreview = true,
                Execute = () =>
                {
                    _history.RecordLaunch(e.Id);
                    return LaunchTarget(e.Target, e.Arguments, asAdmin: true);
                }
            });
        }

        string cmdText = string.IsNullOrEmpty(e.Arguments) ? e.Target : $"{e.Target} {e.Arguments}";
        actions.Add(new SearchAction
        {
            Title = "复制启动命令 / URI",
            Glyph = "\uE8C8",
            ShowInPreview = false,
            Execute = () =>
            {
                Win32Interop.CopyTextToClipboard(cmdText);
                return true;
            }
        });

        return new SearchResult
        {
            Id = e.Id,
            Title = e.Title,
            Subtitle = e.Subtitle,
            Category = SearchCategory.Setting,
            Score = score,
            Glyph = e.Glyph,
            TargetPath = e.Target,
            Arguments = e.Arguments,
            DetailFields = new[]
            {
                ("类型", "Windows 系统设置 / 工具"),
                ("执行目标", string.IsNullOrEmpty(e.Arguments) ? e.Target : $"{e.Target} {e.Arguments}")
            },
            PrimaryAction = () =>
            {
                _history.RecordLaunch(e.Id);
                return LaunchTarget(e.Target, e.Arguments, asAdmin: false);
            },
            SecondaryActions = actions
        };
    }

    private static bool LaunchTarget(string target, string? args, bool asAdmin)
    {
        try
        {
            var psi = new ProcessStartInfo
            {
                FileName = target,
                Arguments = args ?? string.Empty,
                UseShellExecute = true
            };
            if (asAdmin) psi.Verb = "runas";
            Process.Start(psi);
        }
        catch
        {
            // 用户取消 UAC 或目标暂不可用时静默忽略
        }
        return true;
    }
}
