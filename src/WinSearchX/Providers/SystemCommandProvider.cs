using System.Diagnostics;
using WinSearchX.Models;
using WinSearchX.Native;
using WinSearchX.Services;

namespace WinSearchX.Providers;

/// <summary>
/// 系统与电源命令提供器（锁屏、睡眠、清空回收站、重启资源管理器、刷新索引、打开设置及带确认的关机/重启）。
/// </summary>
public sealed class SystemCommandProvider : ISearchProvider
{
    private readonly Action _openSettings;
    private readonly Action _refreshAppIndex;
    private readonly Action _exitApp;

    public SystemCommandProvider(Action openSettings, Action refreshAppIndex, Action exitApp)
    {
        _openSettings = openSettings;
        _refreshAppIndex = refreshAppIndex;
        _exitApp = exitApp;
    }

    public string Name => "命令";

    public Task<IReadOnlyList<SearchResult>> SearchAsync(string query, CancellationToken cancellationToken)
    {
        if (string.IsNullOrWhiteSpace(query))
        {
            return Task.FromResult<IReadOnlyList<SearchResult>>(Array.Empty<SearchResult>());
        }

        var items = new (string Id, string Title, string Sub, string Keywords, string Glyph, Func<bool> Act)[]
        {
            ("cmd:settings", "WinSearchX 设置", "修改快捷键、Win+S 接管、任务栏隐藏引导与开机自启", "shezhi sz settings config winsearchx 设置", "\uE713", () =>
            {
                _openSettings();
                return true;
            }),
            ("cmd:reindex", "刷新应用搜索索引", "重新扫描开始菜单与 UWP 已安装应用列表", "shuaxin sx reindex refresh 索引 刷新", "\uE72C", () =>
            {
                Task.Run(_refreshAppIndex);
                return true;
            }),
            ("cmd:lock", "锁定屏幕 (Lock)", "立即锁定当前 Windows 桌面会话", "suoping sp lock 锁屏", "\uE72E", () =>
            {
                Win32Interop.LockWorkStation();
                return true;
            }),
            ("cmd:sleep", "睡眠 (Sleep)", "让电脑进入低功耗睡眠状态", "shuimian sm sleep 睡眠 休眠", "\uE708", () =>
            {
                System.Windows.Forms.Application.SetSuspendState(System.Windows.Forms.PowerState.Suspend, false, false);
                return true;
            }),
            ("cmd:emptybin", "清空回收站", "清理 Windows 回收站中的所有已删除文件", "huishouzhan hsz qingkong recycle bin 回收站", "\uE74D", () =>
            {
                Win32Interop.SHEmptyRecycleBin(IntPtr.Zero, null, 0);
                return true;
            }),
            ("cmd:restartexplorer", "重启 Windows 资源管理器", "结束并重新拉起 explorer.exe 刷新任务栏与桌面", "ziyuanguanliqi explorer restart 重启资源管理器", "\uE777", () =>
            {
                try
                {
                    foreach (var p in Process.GetProcessesByName("explorer")) p.Kill();
                    Process.Start("explorer.exe");
                }
                catch { }
                return true;
            }),
            ("cmd:restartpc", "重启电脑 (Restart)", "弹出确认后重新启动计算机", "chongqi cq zq restart reboot 重启", "\uE777", () =>
            {
                if (ConfirmDanger("确定要立即重启电脑吗？请先保存好未保存的工作。"))
                {
                    Process.Start(new ProcessStartInfo("shutdown.exe", "/r /t 0") { CreateNoWindow = true, UseShellExecute = false });
                }
                return true;
            }),
            ("cmd:shutdownpc", "关机 (Shutdown)", "弹出确认后关闭计算机", "guanji gj shutdown 关机", "\uE7E8", () =>
            {
                if (ConfirmDanger("确定要立即关闭电脑吗？请先保存好未保存的工作。"))
                {
                    Process.Start(new ProcessStartInfo("shutdown.exe", "/s /t 0") { CreateNoWindow = true, UseShellExecute = false });
                }
                return true;
            }),
            ("cmd:exit", "退出 WinSearchX", "完全关闭 WinSearchX 后台搜索服务", "tuichu tc exit quit 退出", "\uE8BB", () =>
            {
                _exitApp();
                return true;
            })
        };

        var results = new List<SearchResult>();
        foreach (var item in items)
        {
            int score = PinyinHelper.MatchScore(query, item.Title, null, item.Keywords);
            if (score <= 0) continue;

            results.Add(new SearchResult
            {
                Id = item.Id,
                Title = item.Title,
                Subtitle = item.Sub,
                Category = SearchCategory.Command,
                Score = score,
                Glyph = item.Glyph,
                DetailFields = new[]
                {
                    ("类型", "系统快捷命令"),
                    ("说明", item.Sub)
                },
                PrimaryAction = item.Act
            });
        }

        return Task.FromResult<IReadOnlyList<SearchResult>>(results);
    }

    private static bool ConfirmDanger(string message)
    {
        var r = System.Windows.MessageBox.Show(
            message,
            "WinSearchX 安全确认",
            System.Windows.MessageBoxButton.YesNo,
            System.Windows.MessageBoxImage.Warning);
        return r == System.Windows.MessageBoxResult.Yes;
    }
}
