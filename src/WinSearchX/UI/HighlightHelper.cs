using System.Windows;
using System.Windows.Controls;
using System.Windows.Documents;
using System.Windows.Media;
using WinSearchX.Services;
using Brush = System.Windows.Media.Brush;

namespace WinSearchX.UI;

/// <summary>
/// 搜索结果标题关键词高亮附加属性：支持多词大小写不敏感子串高亮与拼音首字母定位高亮。
/// </summary>
public static class HighlightHelper
{
    public static readonly DependencyProperty SourceTextProperty =
        DependencyProperty.RegisterAttached(
            "SourceText",
            typeof(string),
            typeof(HighlightHelper),
            new PropertyMetadata(string.Empty, OnHighlightPropertyChanged));

    public static readonly DependencyProperty HighlightQueryProperty =
        DependencyProperty.RegisterAttached(
            "HighlightQuery",
            typeof(string),
            typeof(HighlightHelper),
            new PropertyMetadata(string.Empty, OnHighlightPropertyChanged));

    public static readonly DependencyProperty HighlightBrushProperty =
        DependencyProperty.RegisterAttached(
            "HighlightBrush",
            typeof(Brush),
            typeof(HighlightHelper),
            new PropertyMetadata(null, OnHighlightPropertyChanged));

    public static string GetSourceText(DependencyObject obj) => (string)obj.GetValue(SourceTextProperty);
    public static void SetSourceText(DependencyObject obj, string value) => obj.SetValue(SourceTextProperty, value);

    public static string GetHighlightQuery(DependencyObject obj) => (string)obj.GetValue(HighlightQueryProperty);
    public static void SetHighlightQuery(DependencyObject obj, string value) => obj.SetValue(HighlightQueryProperty, value);

    public static Brush? GetHighlightBrush(DependencyObject obj) => (Brush?)obj.GetValue(HighlightBrushProperty);
    public static void SetHighlightBrush(DependencyObject obj, Brush? value) => obj.SetValue(HighlightBrushProperty, value);

    private static void OnHighlightPropertyChanged(DependencyObject d, DependencyPropertyChangedEventArgs e)
    {
        if (d is not TextBlock tb) return;

        string source = GetSourceText(tb) ?? string.Empty;
        string query = GetHighlightQuery(tb) ?? string.Empty;
        Brush? highlightBrush = GetHighlightBrush(tb);

        tb.Inlines.Clear();
        if (string.IsNullOrEmpty(source)) return;

        var runs = SplitHighlightRuns(source, query);
        foreach (var (segment, isMatch) in runs)
        {
            var run = new Run(segment);
            if (isMatch)
            {
                run.FontWeight = FontWeights.Bold;
                if (highlightBrush != null) run.Foreground = highlightBrush;
            }
            tb.Inlines.Add(run);
        }
    }

    /// <summary>
    /// 将标题拆分为普通片段与高亮命中片段（纯函数，可直接自动化测试）。
    /// </summary>
    public static IReadOnlyList<(string Text, bool IsMatch)> SplitHighlightRuns(string text, string? query)
    {
        if (string.IsNullOrEmpty(text)) return Array.Empty<(string, bool)>();
        if (string.IsNullOrWhiteSpace(query)) return new[] { (text, false) };

        string trimmed = query.Trim();
        var spans = new List<(int Start, int Length)>();

        // 1. 多词子串匹配（空格分词）
        string[] tokens = trimmed.Split(' ', StringSplitOptions.RemoveEmptyEntries | StringSplitOptions.TrimEntries);
        foreach (string token in tokens)
        {
            int pos = 0;
            while (pos < text.Length)
            {
                int found = text.IndexOf(token, pos, StringComparison.OrdinalIgnoreCase);
                if (found < 0) break;
                spans.Add((found, token.Length));
                pos = found + token.Length;
            }
        }

        // 2. 若无直接子串命中且查询词为纯字母（长度 >= 2），尝试定位拼音首字母对应的汉字区间
        if (spans.Count == 0 && trimmed.Length >= 2 && IsAsciiLettersOrDigits(trimmed))
        {
            string qLower = trimmed.ToLowerInvariant();
            TryCollectPinyinSpans(text, qLower, spans);
        }

        if (spans.Count == 0)
        {
            return new[] { (text, false) };
        }

        // 合并重叠或相邻高亮区间
        spans.Sort((a, b) => a.Start != b.Start ? a.Start.CompareTo(b.Start) : a.Length.CompareTo(b.Length));
        var merged = new List<(int Start, int End)>();
        foreach (var (s, len) in spans)
        {
            int e = Math.Min(text.Length, s + len);
            if (len <= 0 || s >= text.Length) continue;
            if (merged.Count > 0 && s <= merged[^1].End)
            {
                merged[^1] = (merged[^1].Start, Math.Max(merged[^1].End, e));
            }
            else
            {
                merged.Add((s, e));
            }
        }

        var result = new List<(string Text, bool IsMatch)>();
        int cursor = 0;
        foreach (var (s, e) in merged)
        {
            if (s > cursor) result.Add((text[cursor..s], false));
            result.Add((text[s..e], true));
            cursor = e;
        }
        if (cursor < text.Length) result.Add((text[cursor..], false));

        return result;
    }

    private static bool IsAsciiLettersOrDigits(string s)
    {
        foreach (char c in s)
        {
            if (c is not ((>= 'a' and <= 'z') or (>= 'A' and <= 'Z') or (>= '0' and <= '9')))
                return false;
        }
        return true;
    }

    private static void TryCollectPinyinSpans(string text, string qLower, List<(int Start, int Length)> spans)
    {
        // 记录每个产生拼音字符的原始索引
        var charIndices = new List<int>(text.Length);
        var initialsBuilder = new System.Text.StringBuilder(text.Length);

        for (int i = 0; i < text.Length; i++)
        {
            string py = PinyinHelper.GetInitials(text[i].ToString());
            if (!string.IsNullOrEmpty(py))
            {
                foreach (char pc in py)
                {
                    initialsBuilder.Append(pc);
                    charIndices.Add(i);
                }
            }
        }

        string initials = initialsBuilder.ToString();
        int hit = initials.IndexOf(qLower, StringComparison.Ordinal);
        if (hit >= 0 && hit + qLower.Length - 1 < charIndices.Count)
        {
            int startChar = charIndices[hit];
            int endChar = charIndices[hit + qLower.Length - 1];
            spans.Add((startChar, endChar - startChar + 1));
        }
    }
}
