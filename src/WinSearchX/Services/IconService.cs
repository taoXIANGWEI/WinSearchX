using System.Collections.Concurrent;
using System.Windows.Media;
using WinSearchX.Native;

namespace WinSearchX.Services;

/// <summary>
/// 线程安全的图标缓存服务，避免重复调用 Shell 接口提取相同路径图标。
/// </summary>
public sealed class IconService
{
    private readonly ConcurrentDictionary<string, ImageSource?> _cache = new(StringComparer.OrdinalIgnoreCase);

    public ImageSource? GetIcon(string? path, bool isDirectory = false)
    {
        if (string.IsNullOrWhiteSpace(path)) return null;
        string key = (isDirectory ? "DIR:" : "FILE:") + path;
        return _cache.GetOrAdd(key, _ => Win32Interop.ExtractFileIcon(path, isDirectory));
    }

    /// <summary>
    /// 从 Shell 命名空间路径（如 shell:AppsFolder\...）提取并缓存应用图标。
    /// </summary>
    public ImageSource? GetShellItemIcon(string? parsingName)
    {
        if (string.IsNullOrWhiteSpace(parsingName)) return null;
        string key = "SHELL:" + parsingName;
        return _cache.GetOrAdd(key, _ => Win32Interop.ExtractShellItemIcon(parsingName));
    }
}
