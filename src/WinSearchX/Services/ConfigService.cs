using System.IO;
using System.Text.Json;
using Microsoft.Win32;
using WinSearchX.Models;
using WinSearchX.Native;

namespace WinSearchX.Services;

/// <summary>
/// 应用配置持久化、开机自启与快捷方式管理服务。
/// </summary>
public sealed class ConfigService
{
    private const string RunKeyPath = @"Software\Microsoft\Windows\CurrentVersion\Run";
    private const string RunValueName = "WinSearchX";

    private static readonly JsonSerializerOptions JsonOptions = new()
    {
        WriteIndented = true
    };

    public string ConfigDirectory { get; }
    public string ConfigFilePath { get; }
    public AppConfig Current { get; private set; }

    public ConfigService()
    {
        ConfigDirectory = Path.Combine(
            Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData),
            "WinSearchX");
        ConfigFilePath = Path.Combine(ConfigDirectory, "config.json");
        Current = Load();
    }

    private AppConfig Load()
    {
        try
        {
            if (File.Exists(ConfigFilePath))
            {
                string json = File.ReadAllText(ConfigFilePath);
                var cfg = JsonSerializer.Deserialize<AppConfig>(json);
                if (cfg != null)
                {
                    cfg.RecentQueries ??= new List<string>();
                    cfg.LaunchCounts ??= new Dictionary<string, int>();
                    return cfg;
                }
            }
        }
        catch
        {
            // 读取损坏时自动回退默认配置
        }
        return new AppConfig();
    }

    public void Save()
    {
        try
        {
            Directory.CreateDirectory(ConfigDirectory);
            string json = JsonSerializer.Serialize(Current, JsonOptions);
            File.WriteAllText(ConfigFilePath, json);
        }
        catch
        {
            // 忽略磁盘写入异常以免中断搜索操作
        }
    }

    /// <summary>
    /// 同步开机自启设置到当前用户注册表 Run 项。
    /// </summary>
    public void ApplyStartupRegistry(bool enabled)
    {
        Current.StartWithWindows = enabled;
        try
        {
            using RegistryKey? key = Registry.CurrentUser.OpenSubKey(RunKeyPath, writable: true);
            if (key == null) return;

            if (enabled)
            {
                string exePath = Environment.ProcessPath ?? Path.Combine(AppContext.BaseDirectory, "WinSearchX.exe");
                key.SetValue(RunValueName, $"\"{exePath}\"");
            }
            else
            {
                key.DeleteValue(RunValueName, throwOnMissingValue: false);
            }
        }
        catch
        {
            // 忽略注册表权限异常
        }
        Save();
    }

    /// <summary>
    /// 在当前用户开始菜单程序目录创建带放大镜图标的 WinSearchX 快捷方式，方便用户右键固定到任务栏。
    /// </summary>
    public (bool Success, string ShortcutPath) CreateStartMenuAndDesktopShortcut(bool createDesktopToo = false)
    {
        string exePath = Environment.ProcessPath ?? Path.Combine(AppContext.BaseDirectory, "WinSearchX.exe");
        string iconPath = Path.Combine(AppContext.BaseDirectory, "Assets", "app.ico");
        if (!File.Exists(iconPath)) iconPath = exePath;

        string startMenuLink = Path.Combine(
            Environment.GetFolderPath(Environment.SpecialFolder.Programs),
            "WinSearchX.lnk");
        bool ok = Win32Interop.CreateShortcut(startMenuLink, exePath, "WinSearchX 桌面搜索", iconPath);

        if (createDesktopToo)
        {
            string desktopLink = Path.Combine(
                Environment.GetFolderPath(Environment.SpecialFolder.DesktopDirectory),
                "WinSearchX.lnk");
            Win32Interop.CreateShortcut(desktopLink, exePath, "WinSearchX 桌面搜索", iconPath);
        }

        return (ok, startMenuLink);
    }
}
