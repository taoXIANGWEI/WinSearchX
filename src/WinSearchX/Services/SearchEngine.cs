using WinSearchX.Models;
using WinSearchX.Providers;

namespace WinSearchX.Services;

/// <summary>
/// 统一搜索调度引擎：并行查询多源提供器、支持分类过滤、应用优先分层排序与自动索引监听联动。
/// </summary>
public sealed class SearchEngine
{
    private readonly AppSearchProvider _appProvider;
    private readonly FileSearchProvider _fileProvider;
    private readonly WindowsSettingsProvider _settingsProvider;
    private readonly CalculatorProvider _calculatorProvider;
    private readonly SystemCommandProvider _commandProvider;
    private readonly WebSearchProvider _webProvider;
    private readonly HistoryService _history;

    public SearchEngine(
        AppSearchProvider appProvider,
        FileSearchProvider fileProvider,
        WindowsSettingsProvider settingsProvider,
        CalculatorProvider calculatorProvider,
        SystemCommandProvider commandProvider,
        WebSearchProvider webProvider,
        HistoryService history)
    {
        _appProvider = appProvider;
        _fileProvider = fileProvider;
        _settingsProvider = settingsProvider;
        _calculatorProvider = calculatorProvider;
        _commandProvider = commandProvider;
        _webProvider = webProvider;
        _history = history;

        _appProvider.IndexRefreshed += () => AppIndexRefreshed?.Invoke();
    }

    public bool IsEverythingReady => _fileProvider.IsEverythingReady;
    public int IndexedAppCount => _appProvider.IndexedCount;

    /// <summary>当应用索引完成后台刷新（含自动监听新安装程序）时触发。</summary>
    public event Action? AppIndexRefreshed;

    public void WarmUp() => Task.Run(() => _appProvider.RefreshIndex());

    public void StartAutoWatch() => _appProvider.StartAutoWatch();

    public void RefreshAppsIfStale(TimeSpan minInterval) => _appProvider.RefreshIfStale(minInterval);

    /// <summary>获取首页启动台常用应用网格数据。</summary>
    public IReadOnlyList<SearchResult> GetPopularApps(int maxCount = 10) => _appProvider.GetPopularApps(maxCount);

    /// <summary>获取首页启动台快捷系统工具。</summary>
    public IReadOnlyList<SearchResult> GetQuickTools() => _settingsProvider.GetQuickTools();

    /// <summary>
    /// 空输入时返回首页推荐项目（常用应用 + 快捷系统工具）。
    /// </summary>
    public IReadOnlyList<SearchResult> GetHomeRecommendations(SearchCategory filter)
    {
        var list = new List<SearchResult>();
        if (filter == SearchCategory.All || filter == SearchCategory.App)
        {
            list.AddRange(_appProvider.GetPopularApps(10));
        }
        if (filter == SearchCategory.All || filter == SearchCategory.Setting)
        {
            list.AddRange(_settingsProvider.GetQuickTools());
        }
        return list.Take(16).ToList();
    }

    /// <summary>
    /// 并行执行搜索；在“全部”标签下确保应用/设置/命令稳定优先于普通文件展示。
    /// </summary>
    public async Task<IReadOnlyList<SearchResult>> SearchAsync(
        string query,
        SearchCategory filter,
        CancellationToken cancellationToken)
    {
        if (string.IsNullOrWhiteSpace(query))
        {
            return GetHomeRecommendations(filter);
        }

        string trimmed = query.Trim();

        var activeProviders = new List<ISearchProvider>();
        switch (filter)
        {
            case SearchCategory.App:
                activeProviders.Add(_appProvider);
                break;
            case SearchCategory.File:
                activeProviders.Add(_fileProvider);
                break;
            case SearchCategory.Setting:
                activeProviders.Add(_settingsProvider);
                break;
            case SearchCategory.Command:
                activeProviders.Add(_commandProvider);
                break;
            default:
                activeProviders.Add(_calculatorProvider);
                activeProviders.Add(_appProvider);
                activeProviders.Add(_settingsProvider);
                activeProviders.Add(_commandProvider);
                activeProviders.Add(_fileProvider);
                activeProviders.Add(_webProvider);
                break;
        }

        var tasks = filter == SearchCategory.File
            ? new[] { SafeRunAsync(() => _fileProvider.SearchAsync(trimmed, 80, cancellationToken), cancellationToken) }
            : activeProviders.Select(p => SafeRunProviderAsync(p, trimmed, cancellationToken)).ToArray();
        var chunks = await Task.WhenAll(tasks).ConfigureAwait(false);

        cancellationToken.ThrowIfCancellationRequested();

        var merged = new List<SearchResult>();
        foreach (var chunk in chunks)
        {
            merged.AddRange(chunk);
        }

        int finalLimit = filter == SearchCategory.File ? 80 : 60;
        if (filter != SearchCategory.All)
        {
            return merged
                .OrderByDescending(r => r.Score)
                .ThenBy(r => r.Title.Length)
                .Take(finalLimit)
                .ToList();
        }

        bool isLocalPath = IsLocalPathQuery(trimmed);

        // “全部”标签采用分层排序：计算/色彩与直达路径(0) -> 应用/设置/命令(1) -> 普通文件(2) -> 网页搜索(3)
        var sorted = merged
            .OrderBy(r => GetAllTabTier(r, isLocalPath))
            .ThenByDescending(r => r.Score)
            .ThenBy(r => (int)r.Category)
            .ThenBy(r => r.Title.Length);

        var capped = new List<SearchResult>(finalLimit);
        int appCount = 0, settingCount = 0, cmdCount = 0, fileCount = 0, webCount = 0;

        foreach (var r in sorted)
        {
            switch (r.Category)
            {
                case SearchCategory.App:
                    if (appCount >= 16) continue;
                    appCount++;
                    break;
                case SearchCategory.Setting:
                    if (settingCount >= 10) continue;
                    settingCount++;
                    break;
                case SearchCategory.Command:
                    if (cmdCount >= 8) continue;
                    cmdCount++;
                    break;
                case SearchCategory.File:
                    if (fileCount >= 35) continue;
                    fileCount++;
                    break;
                case SearchCategory.Web:
                    if (webCount >= 4) continue;
                    webCount++;
                    break;
            }

            capped.Add(r);
            if (capped.Count >= finalLimit) break;
        }

        return capped;
    }

    private static bool IsLocalPathQuery(string s) =>
        s.Length >= 3 && char.IsLetter(s[0]) && s[1] == ':' && (s[2] == '\\' || s[2] == '/');

    private static int GetAllTabTier(SearchResult result, bool queryIsLocalPath) => result.Category switch
    {
        SearchCategory.Calculator => 0,
        SearchCategory.File when queryIsLocalPath => 0,
        SearchCategory.App or SearchCategory.Setting or SearchCategory.Command => 1,
        SearchCategory.File => 2,
        _ => 3
    };

    private static async Task<IReadOnlyList<SearchResult>> SafeRunProviderAsync(
        ISearchProvider provider,
        string query,
        CancellationToken ct) =>
        await SafeRunAsync(() => provider.SearchAsync(query, ct), ct).ConfigureAwait(false);

    private static async Task<IReadOnlyList<SearchResult>> SafeRunAsync(
        Func<Task<IReadOnlyList<SearchResult>>> action,
        CancellationToken ct)
    {
        try
        {
            return await Task.Run(action, ct).ConfigureAwait(false);
        }
        catch (OperationCanceledException)
        {
            throw;
        }
        catch
        {
            return Array.Empty<SearchResult>();
        }
    }
}
