using System.Windows.Media;

namespace WinSearchX.Models;

/// <summary>
/// 搜索结果分类枚举。
/// </summary>
public enum SearchCategory
{
    All,
    App,
    File,
    Setting,
    Calculator,
    Command,
    Web
}

/// <summary>
/// 搜索结果附加动作（用于右键菜单、Ctrl+Enter 或右侧预览面板按钮）。
/// </summary>
public sealed class SearchAction
{
    /// <summary>动作显示名称。</summary>
    public string Title { get; init; } = string.Empty;

    /// <summary>菜单与按钮图标（Segoe Fluent Icons 字形）。</summary>
    public string Glyph { get; init; } = "\uE8A7";

    /// <summary>是否在右侧详情预览面板展示（false 时仅在右键上下文菜单展示）。</summary>
    public bool ShowInPreview { get; init; } = true;

    /// <summary>是否为危险操作（右键菜单以警示色显示）。</summary>
    public bool IsDanger { get; init; } = false;

    /// <summary>快捷键提示文本。</summary>
    public string ShortcutHint { get; init; } = string.Empty;

    /// <summary>点击或触发后执行的回调；返回 true 表示执行后关闭主窗口。</summary>
    public Func<bool> Execute { get; init; } = () => true;
}

/// <summary>
/// 统一搜索结果数据模型。
/// </summary>
public sealed class SearchResult
{
    /// <summary>唯一标识（用于统计常用启动频次与去重）。</summary>
    public string Id { get; init; } = string.Empty;

    /// <summary>主标题。</summary>
    public string Title { get; init; } = string.Empty;

    /// <summary>副标题（路径、说明或预览提示）。</summary>
    public string Subtitle { get; init; } = string.Empty;

    /// <summary>所属分类。</summary>
    public SearchCategory Category { get; init; }

    /// <summary>列表分段分组标题（仅分组首项赋值）。</summary>
    public string? GroupHeader { get; set; }

    /// <summary>是否存在分组标题。</summary>
    public bool HasGroupHeader => !string.IsNullOrEmpty(GroupHeader);

    /// <summary>用于标题关键词高亮的当前查询词。</summary>
    public string? HighlightQuery { get; set; }

    /// <summary>分类中文标签。</summary>
    public string CategoryLabel => Category switch
    {
        SearchCategory.App => "应用",
        SearchCategory.File => "文件",
        SearchCategory.Setting => "设置",
        SearchCategory.Calculator => "计算",
        SearchCategory.Command => "命令",
        SearchCategory.Web => "网页",
        _ => "其他"
    };

    /// <summary>综合匹配得分（越高越靠前）。</summary>
    public int Score { get; set; }

    /// <summary>WPF 原生图标（异步或同步提取）。</summary>
    public ImageSource? Icon { get; set; }

    /// <summary>无图标时的字体图标字符（Segoe Fluent Icons / Emoji 兜底）。</summary>
    public string Glyph { get; init; } = "\uE721";

    /// <summary>目标路径（用于图标提取与详情展示）。</summary>
    public string? TargetPath { get; init; }

    /// <summary>启动参数或附加信息。</summary>
    public string? Arguments { get; init; }

    /// <summary>详情面板展示的扩展键值对。</summary>
    public IReadOnlyList<(string Key, string Value)> DetailFields { get; init; } = Array.Empty<(string, string)>();

    /// <summary>主动作（回车或双击执行）；返回 true 表示执行后自动隐藏搜索窗。</summary>
    public Func<bool> PrimaryAction { get; init; } = () => true;

    /// <summary>次级动作列表（第一项默认绑定 Ctrl+Enter）。</summary>
    public IReadOnlyList<SearchAction> SecondaryActions { get; init; } = Array.Empty<SearchAction>();
}
