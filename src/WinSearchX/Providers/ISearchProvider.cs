using WinSearchX.Models;

namespace WinSearchX.Providers;

/// <summary>
/// 搜索提供器统一接口，便于开源社区扩展更多本地或在线数据源。
/// </summary>
public interface ISearchProvider
{
    string Name { get; }

    Task<IReadOnlyList<SearchResult>> SearchAsync(string query, CancellationToken cancellationToken);
}
