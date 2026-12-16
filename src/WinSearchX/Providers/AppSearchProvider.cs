using System.Diagnostics;
using System.IO;
using WinSearchX.Models;
using WinSearchX.Native;
using WinSearchX.Services;

namespace WinSearchX.Providers;

/// <summary>
/// 已安装应用搜索提供器：自动扫描开始菜单快捷方式（.lnk）与系统 UWP/Store 应用。
/// </summary>
public sealed class AppSearchProvider : ISearchProvider
{
    private sealed class AppEntry
    {
        public string Id { get; init; } = string.Empty;
        public string Name { get; init; } = string.Empty;
        public string Initials { get; init; } = string.Empty;
        public string LaunchTarget { get; init; } = string.Empty;
        public string? LaunchArgs { get; init; }
        public string? DisplayPath { get; init; }
        public string? ShellAumid { get; init; }
        public bool IsUwp { get; init; }
        public bool HasLocalFile { get; init; }
    }

    private static readonly string[] ExcludedKeywords =
    {
        "uninstall", "卸载", "unins0", "readme", "帮助", "help", "documentation", "manual"
    };

    private readonly IconService _icons;
    private readonly HistoryService _history;
    private readonly object _lock = new();
    private List<AppEntry> _entries = new();
    private bool _indexed;

    public AppSearchProvider(IconService icons, HistoryService history)
    {
        _icons = icons;
        _history = history;
    }

    public string Name => "应用";

    /// <summary>
    /// 后台预加载或强制重建已安装应用索引。
    /// </summary>
    public void RefreshIndex()
    {
        var list = new List<AppEntry>();
        var seenNames = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
        var seenPaths = new HashSet<string>(StringComparer.OrdinalIgnoreCase);

        // 1. 扫描开始菜单快捷方式（用户目录 + 公共目录，含根目录及子文件夹）
        string[] roots =
        {
            Environment.GetFolderPath(Environment.SpecialFolder.StartMenu),
            Environment.GetFolderPath(Environment.SpecialFolder.CommonStartMenu)
        };

        foreach (string root in roots)
        {
            if (string.IsNullOrEmpty(root) || !Directory.Exists(root)) continue;
            try
            {
                foreach (string lnk in Directory.EnumerateFiles(root, "*.lnk", SearchOption.AllDirectories))
                {
                    if (!seenPaths.Add(lnk)) continue;

                    string rawName = Path.GetFileNameWithoutExtension(lnk);
                    if (string.IsNullOrWhiteSpace(rawName) || IsNoiseEntry(rawName)) continue;

                    // 优先读取系统本地化显示名称（如本地安全策略、打印管理等），避免优先命中英文文件名
                    string name = Win32Interop.GetShellDisplayName(lnk) ?? rawName;
                    if (string.IsNullOrWhiteSpace(name) || IsNoiseEntry(name)) continue;

                    // 过滤已卸载或指向不存在本地目标的残留死快捷方式
                    string? resolvedTarget = Win32Interop.ResolveShortcutTarget(lnk);
                    if (!string.IsNullOrWhiteSpace(resolvedTarget) &&
                        Path.IsPathRooted(resolvedTarget) &&
                        !File.Exists(resolvedTarget) &&
                        !Directory.Exists(resolvedTarget))
                    {
                        continue;
                    }

                    if (!seenNames.Add(name)) continue;

                    list.Add(new AppEntry
                    {
                        Id = "app:lnk:" + name,
                        Name = name,
                        Initials = PinyinHelper.GetInitials(name),
                        LaunchTarget = lnk,
                        DisplayPath = lnk,
                        IsUwp = false,
                        HasLocalFile = true
                    });
                }
            }
            catch
            {
                // 跳过无权访问的目录
            }
        }

        // 2. 通过 Shell.Application COM 枚举 shell:AppsFolder 中的 UWP / 商店应用
        try
        {
            foreach (var uwp in EnumerateAppsFolder())
            {
                if (IsNoiseEntry(uwp.Name)) continue;
                if (!seenNames.Add(uwp.Name)) continue;
                list.Add(uwp);
            }
        }
        catch
        {
            // COM 不可用时不影响 .lnk 应用检索
        }

        lock (_lock)
        {
            _entries = list;
            _indexed = true;
        }
    }

    public int IndexedCount
    {
        get
        {
            lock (_lock) return _entries.Count;
        }
    }

    public Task<IReadOnlyList<SearchResult>> SearchAsync(string query, CancellationToken cancellationToken)
    {
        EnsureIndexed();
        if (string.IsNullOrWhiteSpace(query))
        {
            return Task.FromResult<IReadOnlyList<SearchResult>>(Array.Empty<SearchResult>());
        }

        List<AppEntry> snapshot;
        lock (_lock) snapshot = _entries;

        var results = new List<SearchResult>();
        foreach (var app in snapshot)
        {
            cancellationToken.ThrowIfCancellationRequested();

            int score = PinyinHelper.MatchScore(query, app.Name, app.Initials);
            if (score <= 0) continue;

            // 让常用应用获得更高排名，且略优先匹配开始菜单 Win32 程序
            score += _history.GetLaunchBoost(app.Id) + (app.IsUwp ? 0 : 12);
            results.Add(ToSearchResult(app, score));
        }

        return Task.FromResult<IReadOnlyList<SearchResult>>(results);
    }

    /// <summary>
    /// 获取常用或热门默认应用（供空搜索首页展示）。
    /// </summary>
    public IReadOnlyList<SearchResult> GetPopularApps(int count = 6)
    {
        EnsureIndexed();
        List<AppEntry> snapshot;
        lock (_lock) snapshot = _entries;

        return snapshot
            .Select(a => (Entry: a, Boost: _history.GetLaunchBoost(a.Id)))
            .OrderByDescending(x => x.Boost)
            .ThenBy(x => x.Entry.IsUwp ? 1 : 0)
            .ThenBy(x => x.Entry.Name, StringComparer.CurrentCultureIgnoreCase)
            .Take(count)
            .Select(x => ToSearchResult(x.Entry, 300 + x.Boost))
            .ToList();
    }

    private void EnsureIndexed()
    {
        lock (_lock)
        {
            if (_indexed) return;
        }
        RefreshIndex();
    }

    private static string ResolveLocalFileForMenu(string rawPath)
    {
        string? resolved = Win32Interop.ResolveShortcutTarget(rawPath);
        if (!string.IsNullOrWhiteSpace(resolved) && (File.Exists(resolved) || Directory.Exists(resolved)))
        {
            return resolved;
        }
        return rawPath;
    }

    private SearchResult ToSearchResult(AppEntry app, int score)
    {
        var actions = new List<SearchAction>();
        if (app.HasLocalFile && !string.IsNullOrEmpty(app.DisplayPath))
        {
            string rawPath = app.DisplayPath;
            actions.Add(new SearchAction
            {
                Title = "以管理员身份运行",
                Glyph = "\uE7EF",
                ShortcutHint = "Ctrl+Enter",
                ShowInPreview = true,
                Execute = () =>
                {
                    _history.RecordLaunch(app.Id);
                    return StartProcess(app.LaunchTarget, app.LaunchArgs, asAdmin: true, fallbackAumid: app.ShellAumid);
                }
            });
            actions.Add(new SearchAction
            {
                Title = "打开文件所在位置",
                Glyph = "\uE8DA",
                ShowInPreview = true,
                Execute = () => OpenContainingFolder(ResolveLocalFileForMenu(rawPath))
            });
            actions.Add(new SearchAction
            {
                Title = "在此处打开终端",
                Glyph = "\uE756",
                ShowInPreview = false,
                Execute = () => Win32Interop.OpenTerminalAt(ResolveLocalFileForMenu(rawPath), isDirectory: false)
            });
            actions.Add(new SearchAction
            {
                Title = "复制路径",
                Glyph = "\uE8C8",
                ShowInPreview = false,
                Execute = () =>
                {
                    Win32Interop.CopyTextToClipboard(ResolveLocalFileForMenu(rawPath));
                    return true;
                }
            });
            actions.Add(new SearchAction
            {
                Title = "属性",
                Glyph = "\uE946",
                ShowInPreview = false,
                Execute = () =>
                {
                    Win32Interop.ShowFileProperties(ResolveLocalFileForMenu(rawPath));
                    return true;
                }
            });
        }
        else if (!app.HasLocalFile && !string.IsNullOrEmpty(app.DisplayPath))
        {
            actions.Add(new SearchAction
            {
                Title = "复制应用启动标识",
                Glyph = "\uE8C8",
                ShowInPreview = false,
                Execute = () =>
                {
                    Win32Interop.CopyTextToClipboard(app.DisplayPath);
                    return true;
                }
            });
            actions.Add(new SearchAction
            {
                Title = "打开应用文件夹 (AppsFolder)",
                Glyph = "\uE8DA",
                ShowInPreview = false,
                Execute = () => StartProcess("explorer.exe", "shell:AppsFolder", asAdmin: false)
            });
        }

        actions.Add(new SearchAction
        {
            Title = "管理 / 卸载应用",
            Glyph = "\uE71D",
            ShowInPreview = false,
            Execute = () => StartProcess("ms-settings:appsfeatures", null, asAdmin: false)
        });

        var icon = app.HasLocalFile
            ? _icons.GetIcon(app.LaunchTarget)
            : (!string.IsNullOrEmpty(app.ShellAumid)
                ? _icons.GetShellItemIcon($"shell:AppsFolder\\{app.ShellAumid}")
                : null);

        return new SearchResult
        {
            Id = app.Id,
            Title = app.Name,
            Subtitle = app.IsUwp ? "系统应用" : "应用程序",
            Category = SearchCategory.App,
            Score = score,
            Icon = icon,
            Glyph = app.IsUwp ? "\uE71D" : "\uE737",
            TargetPath = app.DisplayPath ?? app.LaunchTarget,
            DetailFields = new[]
            {
                ("应用类型", app.IsUwp ? "Microsoft Store / 系统应用" : "桌面应用程序")
            },
            PrimaryAction = () =>
            {
                _history.RecordLaunch(app.Id);
                return StartProcess(app.LaunchTarget, app.LaunchArgs, asAdmin: false, fallbackAumid: app.ShellAumid);
            },
            SecondaryActions = actions
        };
    }

    private static bool IsNoiseEntry(string name)
    {
        foreach (string kw in ExcludedKeywords)
        {
            if (name.Contains(kw, StringComparison.OrdinalIgnoreCase)) return true;
        }
        return false;
    }

    private static List<AppEntry> EnumerateAppsFolder()
    {
        var list = new List<AppEntry>();
        // 在独立 STA 线程枚举 Shell.Application，避免在后台 MTA 线程调用 Shell COM 失败
        Exception? error = null;
        var t = new Thread(() =>
        {
            try
            {
                Type? shellType = Type.GetTypeFromProgID("Shell.Application");
                if (shellType == null) return;
                dynamic shell = Activator.CreateInstance(shellType)!;
                dynamic folder = shell.NameSpace("shell:AppsFolder");
                if (folder == null) return;

                foreach (dynamic item in folder.Items())
                {
                    string name = item.Name as string ?? string.Empty;
                    string rawPath = item.Path as string ?? string.Empty;
                    if (string.IsNullOrWhiteSpace(name) || string.IsNullOrWhiteSpace(rawPath)) continue;

                    AppEntry? entry = CreateAppsFolderEntry(name, rawPath);
                    if (entry != null) list.Add(entry);
                }
            }
            catch (Exception ex)
            {
                error = ex;
            }
        });
        t.SetApartmentState(ApartmentState.STA);
        t.Start();
        t.Join(4000);
        _ = error;
        return list;
    }

    private static AppEntry? CreateAppsFolderEntry(string name, string rawPath)
    {
        // 1. 解析 KnownFolder GUID 路径（如 {1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\cleanmgr.exe）
        if (TryResolveKnownFolderPath(rawPath, out bool guidRecognized, out string? resolvedPath))
        {
            if (!string.IsNullOrWhiteSpace(resolvedPath) &&
                (File.Exists(resolvedPath) || Directory.Exists(resolvedPath)))
            {
                return new AppEntry
                {
                    Id = "app:shell:" + rawPath,
                    Name = name,
                    Initials = PinyinHelper.GetInitials(name),
                    LaunchTarget = resolvedPath,
                    DisplayPath = resolvedPath,
                    ShellAumid = rawPath,
                    IsUwp = false,
                    HasLocalFile = true
                };
            }

            // 目录本身解析成功但目标文件已不存在，说明是残留死条目，跳过
            if (guidRecognized) return null;
        }

        // 2. 普通绝对路径：若指向的本地文件/目录已不存在，同样跳过
        if (Path.IsPathRooted(rawPath))
        {
            if (!File.Exists(rawPath) && !Directory.Exists(rawPath)) return null;

            return new AppEntry
            {
                Id = "app:shell:" + rawPath,
                Name = name,
                Initials = PinyinHelper.GetInitials(name),
                LaunchTarget = rawPath,
                DisplayPath = rawPath,
                IsUwp = false,
                HasLocalFile = true
            };
        }

        // 3. 其余所有 Shell AUMID（含 *!*、Microsoft.AutoGenerated.*、com.qoder.app、Chrome 等）均通过 shell:AppsFolder 启动
        string shellUri = $"shell:AppsFolder\\{rawPath}";
        return new AppEntry
        {
            Id = "app:shell:" + rawPath,
            Name = name,
            Initials = PinyinHelper.GetInitials(name),
            LaunchTarget = "explorer.exe",
            LaunchArgs = shellUri,
            DisplayPath = shellUri,
            ShellAumid = rawPath,
            IsUwp = true,
            HasLocalFile = false
        };
    }

    private static bool TryResolveKnownFolderPath(string rawPath, out bool guidRecognized, out string? resolvedPath)
    {
        guidRecognized = false;
        resolvedPath = null;

        if (rawPath.Length < 40 || rawPath[0] != '{' || rawPath[37] != '}' || (rawPath[38] != '\\' && rawPath[38] != '/'))
        {
            return false;
        }

        if (!Guid.TryParse(rawPath.AsSpan(1, 36), out Guid folderId))
        {
            return false;
        }

        string? baseDir = Win32Interop.TryGetKnownFolderPath(folderId);
        if (string.IsNullOrWhiteSpace(baseDir))
        {
            return false;
        }

        guidRecognized = true;
        string rel = rawPath[39..].TrimStart('\\', '/');
        resolvedPath = string.IsNullOrEmpty(rel) ? baseDir : Path.Combine(baseDir, rel);
        return true;
    }

    private static bool StartProcess(string target, string? args, bool asAdmin, string? fallbackAumid = null)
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
            return true;
        }
        catch
        {
            if (!asAdmin &&
                !string.IsNullOrWhiteSpace(fallbackAumid) &&
                !string.Equals(target, "explorer.exe", StringComparison.OrdinalIgnoreCase))
            {
                try
                {
                    Process.Start(new ProcessStartInfo
                    {
                        FileName = "explorer.exe",
                        Arguments = $"shell:AppsFolder\\{fallbackAumid}",
                        UseShellExecute = true
                    });
                }
                catch
                {
                    // 兜底启动失败时静默处理
                }
            }
        }
        return true;
    }

    private static bool OpenContainingFolder(string? filePath)
    {
        if (string.IsNullOrWhiteSpace(filePath) || (!File.Exists(filePath) && !Directory.Exists(filePath)))
        {
            return true;
        }
        try
        {
            string args = Directory.Exists(filePath) ? $"\"{filePath}\"" : $"/select,\"{filePath}\"";
            Process.Start(new ProcessStartInfo
            {
                FileName = "explorer.exe",
                Arguments = args,
                UseShellExecute = true
            });
        }
        catch
        {
        }
        return true;
    }
}
