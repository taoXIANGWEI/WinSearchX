using System.Diagnostics;
using System.IO;
using WinSearchX.Models;
using WinSearchX.Native;
using WinSearchX.Services;

namespace WinSearchX.Providers;

/// <summary>
/// 已安装应用搜索提供器：扫描开始菜单/桌面快捷方式与 shell:AppsFolder，并自动监听目录变更即时增量刷新。
/// </summary>
public sealed class AppSearchProvider : ISearchProvider, IDisposable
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

    private static readonly HashSet<string> ExecutableExtensions = new(StringComparer.OrdinalIgnoreCase)
    {
        ".exe", ".msc", ".appref-ms"
    };

    private readonly IconService _icons;
    private readonly HistoryService _history;
    private readonly IReadOnlyList<string> _extraWatchRoots;
    private readonly object _lock = new();
    private readonly object _refreshGate = new();
    private readonly object _watchLock = new();
    private readonly List<FileSystemWatcher> _watchers = new();
    private System.Threading.Timer? _debounceTimer;
    private List<AppEntry> _entries = new();
    private bool _indexed;
    private bool _watchersStarted;
    private bool _disposed;
    private int _isBackgroundRefreshing;
    private int _pendingBackgroundRefresh;
    private long _lastIndexedUtcTicks;

    public AppSearchProvider(
        IconService icons,
        HistoryService history,
        IReadOnlyList<string>? extraWatchRoots = null)
    {
        _icons = icons;
        _history = history;
        _extraWatchRoots = extraWatchRoots ?? Array.Empty<string>();
    }

    public string Name => "应用";

    /// <summary>后台或手动索引刷新完成通知。</summary>
    public event Action? IndexRefreshed;

    /// <summary>
    /// 启动实时目录监听（开始菜单、桌面、Microsoft Store Packages 目录等），新安装应用无需重启或手动刷新即可搜到。
    /// </summary>
    public void StartAutoWatch()
    {
        lock (_watchLock)
        {
            if (_watchersStarted || _disposed) return;
            _watchersStarted = true;
            _debounceTimer = new System.Threading.Timer(_ => TriggerBackgroundRefresh(), null, Timeout.Infinite, Timeout.Infinite);

            // 1. 开始菜单目录（递归监听 *.lnk）
            TryAddWatcher(Environment.GetFolderPath(Environment.SpecialFolder.StartMenu), "*.lnk", includeSubdirs: true, NotifyFilters.FileName | NotifyFilters.LastWrite | NotifyFilters.CreationTime);
            TryAddWatcher(Environment.GetFolderPath(Environment.SpecialFolder.CommonStartMenu), "*.lnk", includeSubdirs: true, NotifyFilters.FileName | NotifyFilters.LastWrite | NotifyFilters.CreationTime);

            // 2. 桌面快捷方式目录（部分安装器仅创建桌面快捷方式）
            TryAddWatcher(Environment.GetFolderPath(Environment.SpecialFolder.DesktopDirectory), "*.lnk", includeSubdirs: false, NotifyFilters.FileName | NotifyFilters.LastWrite);
            TryAddWatcher(Environment.GetFolderPath(Environment.SpecialFolder.CommonDesktopDirectory), "*.lnk", includeSubdirs: false, NotifyFilters.FileName | NotifyFilters.LastWrite);

            // 3. Microsoft Store / MSIX 应用包目录（感知商店应用新装与卸载）
            string packagesDir = Path.Combine(
                Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),
                "Packages");
            TryAddWatcher(packagesDir, "*", includeSubdirs: false, NotifyFilters.DirectoryName);

            // 4. 额外监听根目录（供自动化测试或自定义快捷方式目录使用）
            foreach (string extra in _extraWatchRoots)
            {
                TryAddWatcher(extra, "*.lnk", includeSubdirs: true, NotifyFilters.FileName | NotifyFilters.LastWrite | NotifyFilters.CreationTime);
            }
        }
    }

    private void TryAddWatcher(string? path, string filter, bool includeSubdirs, NotifyFilters notifyFilters)
    {
        if (string.IsNullOrWhiteSpace(path) || !Directory.Exists(path)) return;
        try
        {
            var watcher = new FileSystemWatcher(path, filter)
            {
                IncludeSubdirectories = includeSubdirs,
                NotifyFilter = notifyFilters
            };
            watcher.Created += OnWatchedFileSystemChanged;
            watcher.Deleted += OnWatchedFileSystemChanged;
            watcher.Renamed += OnWatchedFileSystemChanged;
            watcher.Changed += OnWatchedFileSystemChanged;
            watcher.EnableRaisingEvents = true;
            _watchers.Add(watcher);
        }
        catch
        {
            // 跳过受限或暂不可监听的目录，不影响其余目录正常监听
        }
    }

    private void OnWatchedFileSystemChanged(object? sender, FileSystemEventArgs e)
    {
        ScheduleDebouncedRefresh(1200);
    }

    private void ScheduleDebouncedRefresh(int delayMs)
    {
        lock (_watchLock)
        {
            if (_disposed || _debounceTimer == null) return;
            try
            {
                _debounceTimer.Change(delayMs, Timeout.Infinite);
            }
            catch
            {
            }
        }
    }

    /// <summary>
    /// 若距离上次索引重建已超过指定间隔，则在后台异步刷新（用于兜底非快捷方式类安装）。
    /// </summary>
    public void RefreshIfStale(TimeSpan minInterval)
    {
        if (_disposed) return;
        lock (_lock)
        {
            if (!_indexed) return;
        }
        long last = Interlocked.Read(ref _lastIndexedUtcTicks);
        if (last > 0 && (DateTime.UtcNow.Ticks - last) < minInterval.Ticks) return;

        _ = Task.Run(TriggerBackgroundRefresh);
    }

    private void TriggerBackgroundRefresh()
    {
        if (_disposed) return;
        Interlocked.Exchange(ref _pendingBackgroundRefresh, 1);
        if (Interlocked.CompareExchange(ref _isBackgroundRefreshing, 1, 0) != 0) return;

        try
        {
            while (!_disposed && Interlocked.Exchange(ref _pendingBackgroundRefresh, 0) == 1)
            {
                RefreshIndex();
                if (Volatile.Read(ref _pendingBackgroundRefresh) == 1)
                {
                    Thread.Sleep(250);
                }
            }
        }
        finally
        {
            Volatile.Write(ref _isBackgroundRefreshing, 0);
        }
    }

    /// <summary>
    /// 后台预加载或强制重建已安装应用索引。
    /// </summary>
    public void RefreshIndex()
    {
        lock (_refreshGate)
        {
            var list = new List<AppEntry>();
            var seenNames = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
            var seenPaths = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
            var seenTargets = new HashSet<string>(StringComparer.OrdinalIgnoreCase);

            // 1. 扫描开始菜单与额外监听目录快捷方式（.lnk）
            var startRoots = new List<string>
            {
                Environment.GetFolderPath(Environment.SpecialFolder.StartMenu),
                Environment.GetFolderPath(Environment.SpecialFolder.CommonStartMenu)
            };
            startRoots.AddRange(_extraWatchRoots);

            foreach (string root in startRoots)
            {
                ScanShortcutsDirectory(root, SearchOption.AllDirectories, requireExecutableTarget: false, list, seenNames, seenPaths, seenTargets);
            }

            // 2. 扫描桌面快捷方式（仅收录指向真实可执行程序的 .lnk，避免把文档快捷方式当作应用）
            string[] desktopRoots =
            {
                Environment.GetFolderPath(Environment.SpecialFolder.DesktopDirectory),
                Environment.GetFolderPath(Environment.SpecialFolder.CommonDesktopDirectory)
            };
            foreach (string desktop in desktopRoots)
            {
                ScanShortcutsDirectory(desktop, SearchOption.TopDirectoryOnly, requireExecutableTarget: true, list, seenNames, seenPaths, seenTargets);
            }

            // 3. 通过 Shell.Application COM 枚举 shell:AppsFolder 中的 UWP / 商店应用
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
            Interlocked.Exchange(ref _lastIndexedUtcTicks, DateTime.UtcNow.Ticks);
        }

        try
        {
            IndexRefreshed?.Invoke();
        }
        catch
        {
        }
    }

    private static void ScanShortcutsDirectory(
        string? root,
        SearchOption searchOption,
        bool requireExecutableTarget,
        List<AppEntry> list,
        HashSet<string> seenNames,
        HashSet<string> seenPaths,
        HashSet<string> seenTargets)
    {
        if (string.IsNullOrWhiteSpace(root) || !Directory.Exists(root)) return;
        try
        {
            foreach (string lnk in Directory.EnumerateFiles(root, "*.lnk", searchOption))
            {
                if (!seenPaths.Add(lnk)) continue;

                string rawName = Path.GetFileNameWithoutExtension(lnk);
                if (string.IsNullOrWhiteSpace(rawName) || IsNoiseEntry(rawName)) continue;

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

                if (requireExecutableTarget)
                {
                    if (string.IsNullOrWhiteSpace(resolvedTarget) ||
                        !File.Exists(resolvedTarget) ||
                        !ExecutableExtensions.Contains(Path.GetExtension(resolvedTarget)))
                    {
                        continue;
                    }
                }

                if (!string.IsNullOrWhiteSpace(resolvedTarget) && !seenTargets.Add(resolvedTarget))
                {
                    if (requireExecutableTarget) continue;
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

            // 应用享有显式优先权重，且略优先 Win32 桌面应用
            score += 120 + _history.GetLaunchBoost(app.Id) + (app.IsUwp ? 0 : 15);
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

            if (guidRecognized) return null;
        }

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

    public void Dispose()
    {
        lock (_watchLock)
        {
            if (_disposed) return;
            _disposed = true;
            _debounceTimer?.Dispose();
            _debounceTimer = null;
            foreach (var w in _watchers)
            {
                try
                {
                    w.EnableRaisingEvents = false;
                    w.Dispose();
                }
                catch
                {
                }
            }
            _watchers.Clear();
        }
    }
}
