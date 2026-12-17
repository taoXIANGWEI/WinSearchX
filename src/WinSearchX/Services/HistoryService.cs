namespace WinSearchX.Services;

/// <summary>
/// 记录最近搜索关键词与常用启动项频次，用于排序加权与空搜索首页展示。
/// </summary>
public sealed class HistoryService
{
    private readonly ConfigService _configService;

    public HistoryService(ConfigService configService)
    {
        _configService = configService;
    }

    public IReadOnlyList<string> RecentQueries => _configService.Current.RecentQueries;

    public void RecordQuery(string query)
    {
        string trimmed = query.Trim();
        if (string.IsNullOrEmpty(trimmed) || trimmed.Length > 80) return;

        var list = _configService.Current.RecentQueries;
        list.RemoveAll(x => string.Equals(x, trimmed, StringComparison.OrdinalIgnoreCase));
        list.Insert(0, trimmed);
        if (list.Count > 12) list.RemoveRange(12, list.Count - 12);
        _configService.Save();
    }

    public void RecordLaunch(string id)
    {
        if (string.IsNullOrWhiteSpace(id)) return;
        var counts = _configService.Current.LaunchCounts;
        counts[id] = counts.TryGetValue(id, out int old) ? old + 1 : 1;
        _configService.Save();
    }

    public int GetLaunchBoost(string id)
    {
        if (string.IsNullOrWhiteSpace(id)) return 0;
        return _configService.Current.LaunchCounts.TryGetValue(id, out int count)
            ? Math.Min(count * 18, 220)
            : 0;
    }

    public void ClearRecentQueries()
    {
        _configService.Current.RecentQueries.Clear();
        _configService.Save();
    }
}
