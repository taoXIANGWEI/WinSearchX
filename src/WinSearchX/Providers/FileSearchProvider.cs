using System.Diagnostics;
using System.IO;
using WinSearchX.Models;
using WinSearchX.Native;
using WinSearchX.Services;

namespace WinSearchX.Providers;

/// <summary>
/// 文件与文件夹搜索提供器：优先对接本机 Everything IPC 毫秒级检索，未连接时自动无缝回退到快速本地目录搜索。
/// </summary>
public sealed class FileSearchProvider : ISearchProvider
{
    private readonly ConfigService _config;
    private readonly IconService _icons;
    private readonly HistoryService _history;

    public FileSearchProvider(ConfigService config, IconService icons, HistoryService history)
    {
        _config = config;
        _icons = icons;
        _history = history;
    }

    public string Name => "文件";

    public bool IsEverythingReady => EverythingIpc.IsAvailable(out bool loaded) && loaded;

    public Task<IReadOnlyList<SearchResult>> SearchAsync(string query, CancellationToken cancellationToken) =>
        SearchAsync(query, null, cancellationToken);

    public Task<IReadOnlyList<SearchResult>> SearchAsync(string query, int? maxOverride, CancellationToken cancellationToken)
    {
        string trimmed = query.Trim();
        if (trimmed.Length == 0 || (trimmed.Length == 1 && trimmed[0] <= 127))
        {
            return Task.FromResult<IReadOnlyList<SearchResult>>(Array.Empty<SearchResult>());
        }

        // 支持直接输入本地路径直达（如 C:\Users\jie 或 D:\）
        if (LooksLikeLocalPath(trimmed) && (File.Exists(trimmed) || Directory.Exists(trimmed)))
        {
            bool isDir = Directory.Exists(trimmed);
            return Task.FromResult<IReadOnlyList<SearchResult>>(new[]
            {
                BuildFileResult(
                    Path.GetFileName(trimmed.TrimEnd('\\')) is { Length: > 0 } n ? n : trimmed,
                    trimmed,
                    isDir,
                    980,
                    "本地直达路径")
            });
        }

        int maxResults = Math.Clamp(maxOverride ?? _config.Current.MaxFileResults, 5, 80);

        // 1. 优先使用 Everything IPC（要求目标实例处于当前用户会话并已开启 IPC 窗口）
        if (EverythingIpc.IsAvailable(out bool dbLoaded) && dbLoaded)
        {
            var res = EverythingIpc.QueryWithMeta(trimmed, Math.Max(maxResults * 3, 120));
            if (res.IpcSucceeded)
            {
                if (res.Hits.Count == 0)
                {
                    return Task.FromResult<IReadOnlyList<SearchResult>>(Array.Empty<SearchResult>());
                }

                var scored = new List<(EverythingHit Hit, int Score)>(res.Hits.Count);
                foreach (var h in res.Hits)
                {
                    cancellationToken.ThrowIfCancellationRequested();
                    scored.Add((h, ScoreEverythingHit(trimmed, h)));
                }

                var topHits = scored
                    .OrderByDescending(x => x.Score)
                    .ThenBy(x => x.Hit.Name.Length)
                    .Take(maxResults)
                    .ToList();

                string? summaryBadge = res.TotalCount > topHits.Count
                    ? $"显示前 {topHits.Count} / 共 {res.TotalCount} 项"
                    : null;

                var list = new List<SearchResult>(topHits.Count);
                foreach (var item in topHits)
                {
                    cancellationToken.ThrowIfCancellationRequested();
                    list.Add(BuildFileResult(
                        item.Hit.Name,
                        item.Hit.FullPath,
                        item.Hit.IsFolder,
                        item.Score,
                        "Everything 全盘秒搜",
                        summaryBadge,
                        trimmed));
                }
                return Task.FromResult<IReadOnlyList<SearchResult>>(list);
            }
        }

        // 2. 回退模式：并发浅层快速遍历常用用户目录（桌面、文档、下载、图片、用户目录），不卡顿界面
        var fallback = SearchCommonFolders(trimmed, maxResults, cancellationToken);
        return Task.FromResult<IReadOnlyList<SearchResult>>(fallback);
    }

    private int ScoreEverythingHit(string query, EverythingHit hit)
    {
        int rawMatch = PinyinHelper.MatchScore(query, hit.Name);
        if (rawMatch <= 0) rawMatch = 460;

        int score = (int)(rawMatch * 0.56);

        if (string.Equals(hit.Name, query, StringComparison.OrdinalIgnoreCase))
        {
            score += 115;
        }
        else if (hit.Name.StartsWith(query, StringComparison.OrdinalIgnoreCase))
        {
            score += 60;
        }

        string fullPath = hit.FullPath;
        string userProfile = Environment.GetFolderPath(Environment.SpecialFolder.UserProfile);
        if (fullPath.Contains(@"\node_modules\", StringComparison.OrdinalIgnoreCase) ||
            fullPath.Contains(@"\AppData\Local\Temp\", StringComparison.OrdinalIgnoreCase) ||
            fullPath.Contains(@"\Windows\WinSxS\", StringComparison.OrdinalIgnoreCase) ||
            fullPath.Contains(@"\$Recycle.Bin\", StringComparison.OrdinalIgnoreCase))
        {
            score -= 140;
        }
        else if (!string.IsNullOrEmpty(userProfile) &&
                 fullPath.StartsWith(userProfile, StringComparison.OrdinalIgnoreCase) &&
                 !fullPath.Contains(@"\AppData\", StringComparison.OrdinalIgnoreCase) &&
                 !fullPath.Contains(@"\.git\", StringComparison.OrdinalIgnoreCase))
        {
            score += 35;
        }

        score = Math.Max(100, score) + Math.Min(_history.GetLaunchBoost("file:" + fullPath), 140);
        return score;
    }

    private List<SearchResult> SearchCommonFolders(string query, int maxResults, CancellationToken ct)
    {
        var results = new List<SearchResult>();
        var seen = new HashSet<string>(StringComparer.OrdinalIgnoreCase);

        string[] searchRoots =
        {
            Environment.GetFolderPath(Environment.SpecialFolder.DesktopDirectory),
            Environment.GetFolderPath(Environment.SpecialFolder.MyDocuments),
            Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.UserProfile), "Downloads"),
            Environment.GetFolderPath(Environment.SpecialFolder.MyPictures),
            Environment.GetFolderPath(Environment.SpecialFolder.UserProfile)
        };

        foreach (string root in searchRoots)
        {
            if (ct.IsCancellationRequested || results.Count >= maxResults) break;
            if (string.IsNullOrEmpty(root) || !Directory.Exists(root)) continue;

            // 对用户根目录只扫描 2 层，对桌面/文档/下载扫描 4 层以兼顾速度
            int maxDepth = string.Equals(root, Environment.GetFolderPath(Environment.SpecialFolder.UserProfile), StringComparison.OrdinalIgnoreCase)
                ? 2
                : 4;

            ScanDirectory(root, 0, maxDepth, query, maxResults, seen, results, ct);
        }

        return results;
    }

    private void ScanDirectory(
        string dir,
        int depth,
        int maxDepth,
        string query,
        int maxResults,
        HashSet<string> seen,
        List<SearchResult> results,
        CancellationToken ct)
    {
        if (ct.IsCancellationRequested || results.Count >= maxResults || depth > maxDepth) return;

        IEnumerable<string> entries;
        try
        {
            entries = Directory.EnumerateFileSystemEntries(dir);
        }
        catch
        {
            return;
        }

        var subDirs = new List<string>();
        foreach (string entry in entries)
        {
            if (ct.IsCancellationRequested || results.Count >= maxResults) return;

            string name = Path.GetFileName(entry);
            if (string.IsNullOrEmpty(name) || name.StartsWith('.')) continue;

            bool isDir = false;
            try
            {
                var attrs = File.GetAttributes(entry);
                if ((attrs & FileAttributes.Hidden) != 0 || (attrs & FileAttributes.System) != 0) continue;
                isDir = (attrs & FileAttributes.Directory) != 0;
            }
            catch
            {
                continue;
            }

            int score = PinyinHelper.MatchScore(query, name);
            if (score > 0 && seen.Add(entry))
            {
                // 跳过太冷门的节点目录（如 node_modules / AppData）
                if (!entry.Contains(@"\node_modules\", StringComparison.OrdinalIgnoreCase))
                {
                    score = Math.Min(score, 680) + _history.GetLaunchBoost("file:" + entry);
                    results.Add(BuildFileResult(name, entry, isDir, score, "原生常用目录索引"));
                }
            }

            if (isDir && depth < maxDepth && !IsSkippedFolderName(name))
            {
                subDirs.Add(entry);
            }
        }

        foreach (string sub in subDirs)
        {
            if (ct.IsCancellationRequested || results.Count >= maxResults) return;
            ScanDirectory(sub, depth + 1, maxDepth, query, maxResults, seen, results, ct);
        }
    }

    private static bool IsSkippedFolderName(string name) =>
        name.Equals("node_modules", StringComparison.OrdinalIgnoreCase) ||
        name.Equals("AppData", StringComparison.OrdinalIgnoreCase) ||
        name.Equals(".git", StringComparison.OrdinalIgnoreCase) ||
        name.Equals("$Recycle.Bin", StringComparison.OrdinalIgnoreCase);

    private static bool LooksLikeLocalPath(string s) =>
        s.Length >= 3 && char.IsLetter(s[0]) && s[1] == ':' && (s[2] == '\\' || s[2] == '/');

    private SearchResult BuildFileResult(
        string name,
        string fullPath,
        bool isFolder,
        int score,
        string engineTag,
        string? everythingSummary = null,
        string? rawQuery = null)
    {
        string id = "file:" + fullPath;
        var details = new List<(string, string)>
        {
            ("类型", isFolder ? "文件夹" : "文件"),
            ("引擎", engineTag),
            ("完整路径", fullPath)
        };
        if (!string.IsNullOrEmpty(everythingSummary))
        {
            details.Add(("Everything 命中数", everythingSummary));
        }

        try
        {
            if (!isFolder && File.Exists(fullPath))
            {
                var fi = new FileInfo(fullPath);
                details.Add(("大小", FormatBytes(fi.Length)));
                details.Add(("修改时间", fi.LastWriteTime.ToString("yyyy-MM-dd HH:mm:ss")));
            }
            else if (isFolder && Directory.Exists(fullPath))
            {
                var di = new DirectoryInfo(fullPath);
                details.Add(("修改时间", di.LastWriteTime.ToString("yyyy-MM-dd HH:mm:ss")));
            }
        }
        catch
        {
            // 忽略无权读取属性的文件
        }

        var secondaryActions = new List<SearchAction>
        {
            new()
            {
                Title = "打开所在文件夹并选中",
                Glyph = "\uE8DA",
                ShortcutHint = "Ctrl+Enter",
                ShowInPreview = true,
                Execute = () =>
                {
                    _history.RecordLaunch(id);
                    return SelectInExplorer(fullPath);
                }
            },
            new()
            {
                Title = "复制文件",
                Glyph = "\uE8C8",
                ShowInPreview = true,
                Execute = () =>
                {
                    Win32Interop.CopyFileDropToClipboard(fullPath);
                    return true;
                }
            },
            new()
            {
                Title = "复制完整路径",
                Glyph = "\uE71B",
                ShowInPreview = true,
                Execute = () =>
                {
                    Win32Interop.CopyTextToClipboard(fullPath);
                    return true;
                }
            },
            new()
            {
                Title = "复制文件名",
                Glyph = "\uE8AC",
                ShowInPreview = false,
                Execute = () =>
                {
                    Win32Interop.CopyTextToClipboard(name);
                    return true;
                }
            },
            new()
            {
                Title = "在此处打开终端",
                Glyph = "\uE756",
                ShowInPreview = false,
                Execute = () => Win32Interop.OpenTerminalAt(fullPath, isFolder)
            },
            new()
            {
                Title = "属性",
                Glyph = "\uE946",
                ShowInPreview = false,
                Execute = () =>
                {
                    Win32Interop.ShowFileProperties(fullPath);
                    return true;
                }
            }
        };

        if (!string.IsNullOrEmpty(everythingSummary) && !string.IsNullOrWhiteSpace(rawQuery))
        {
            string capturedQuery = rawQuery;
            secondaryActions.Add(new SearchAction
            {
                Title = "在 Everything 中查看全部",
                Glyph = "\uE721",
                ShowInPreview = true,
                Execute = () => EverythingIpc.OpenInEverything(capturedQuery)
            });
        }

        secondaryActions.Add(new SearchAction
        {
            Title = "移至回收站",
            Glyph = "\uE74D",
            IsDanger = true,
            ShowInPreview = false,
            Execute = () =>
            {
                Win32Interop.MoveToRecycleBin(fullPath);
                return true;
            }
        });

        return new SearchResult
        {
            Id = id,
            Title = name,
            Subtitle = fullPath,
            Category = SearchCategory.File,
            Score = score,
            Icon = _icons.GetIcon(fullPath, isFolder),
            Glyph = isFolder ? "\uE8B7" : "\uE8A5",
            TargetPath = fullPath,
            DetailFields = details,
            PrimaryAction = () =>
            {
                _history.RecordLaunch(id);
                return OpenPath(fullPath);
            },
            SecondaryActions = secondaryActions
        };
    }

    private static string FormatBytes(long bytes)
    {
        string[] units = { "B", "KB", "MB", "GB", "TB" };
        double val = bytes;
        int idx = 0;
        while (val >= 1024 && idx < units.Length - 1)
        {
            val /= 1024;
            idx++;
        }
        return $"{val:0.##} {units[idx]}";
    }

    private static bool OpenPath(string path)
    {
        try
        {
            Process.Start(new ProcessStartInfo { FileName = path, UseShellExecute = true });
        }
        catch
        {
        }
        return true;
    }

    private static bool SelectInExplorer(string path)
    {
        try
        {
            Process.Start(new ProcessStartInfo
            {
                FileName = "explorer.exe",
                Arguments = $"/select,\"{path}\"",
                UseShellExecute = true
            });
        }
        catch
        {
        }
        return true;
    }
}
