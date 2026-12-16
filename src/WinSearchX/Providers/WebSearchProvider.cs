using System.Diagnostics;
using WinSearchX.Models;
using WinSearchX.Native;
using WinSearchX.Services;

namespace WinSearchX.Providers;

/// <summary>
/// 网页直达搜索提供器：支持 bd/bing/g/gh 前缀定向搜索及默认引擎兜底搜索。
/// </summary>
public sealed class WebSearchProvider : ISearchProvider
{
    private readonly ConfigService _config;

    public WebSearchProvider(ConfigService config)
    {
        _config = config;
    }

    public string Name => "网页搜索";

    public Task<IReadOnlyList<SearchResult>> SearchAsync(string query, CancellationToken cancellationToken)
    {
        string trimmed = query.Trim();
        if (string.IsNullOrEmpty(trimmed))
        {
            return Task.FromResult<IReadOnlyList<SearchResult>>(Array.Empty<SearchResult>());
        }

        // 检查是否命中显式引擎前缀
        (string engineName, string searchTerm, int score) = ParsePrefix(trimmed);
        if (string.IsNullOrWhiteSpace(searchTerm))
        {
            return Task.FromResult<IReadOnlyList<SearchResult>>(Array.Empty<SearchResult>());
        }

        string url = BuildUrl(engineName, searchTerm);
        var result = new SearchResult
        {
            Id = "web:" + engineName,
            Title = $"使用 {engineName} 搜索 “{searchTerm}”",
            Subtitle = url,
            Category = SearchCategory.Web,
            Score = score,
            Glyph = "\uE774",
            TargetPath = url,
            DetailFields = new[]
            {
                ("搜索引擎", engineName),
                ("搜索内容", searchTerm)
            },
            PrimaryAction = () => OpenUrl(url),
            SecondaryActions = new[]
            {
                new SearchAction
                {
                    Title = "复制搜索链接",
                    Glyph = "\uE71B",
                    ShortcutHint = "Ctrl+Enter",
                    ShowInPreview = true,
                    Execute = () =>
                    {
                        Win32Interop.CopyTextToClipboard(url);
                        return true;
                    }
                }
            }
        };

        return Task.FromResult<IReadOnlyList<SearchResult>>(new[] { result });
    }

    private (string Engine, string Term, int Score) ParsePrefix(string input)
    {
        if (input.StartsWith("bd ", StringComparison.OrdinalIgnoreCase))
            return ("百度", input[3..].Trim(), 930);
        if (input.StartsWith("bing ", StringComparison.OrdinalIgnoreCase))
            return ("Bing", input[5..].Trim(), 930);
        if (input.StartsWith("g ", StringComparison.OrdinalIgnoreCase))
            return ("Google", input[2..].Trim(), 930);
        if (input.StartsWith("gh ", StringComparison.OrdinalIgnoreCase))
            return ("GitHub", input[3..].Trim(), 930);

        string defEngine = _config.Current.WebSearchEngine switch
        {
            "Baidu" or "百度" => "百度",
            "Google" => "Google",
            "GitHub" => "GitHub",
            _ => "Bing"
        };
        return (defEngine, input, 110);
    }

    private static string BuildUrl(string engine, string term)
    {
        string encoded = Uri.EscapeDataString(term);
        return engine switch
        {
            "百度" => $"https://www.baidu.com/s?wd={encoded}",
            "Google" => $"https://www.google.com/search?q={encoded}",
            "GitHub" => $"https://github.com/search?q={encoded}",
            _ => $"https://www.bing.com/search?q={encoded}"
        };
    }

    private static bool OpenUrl(string url)
    {
        try
        {
            Process.Start(new ProcessStartInfo { FileName = url, UseShellExecute = true });
        }
        catch
        {
            // 忽略浏览器启动异常
        }
        return true;
    }
}
