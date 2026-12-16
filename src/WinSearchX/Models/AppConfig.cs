namespace WinSearchX.Models;

/// <summary>
/// 应用程序持久化配置模型。
/// </summary>
public sealed class AppConfig
{
    /// <summary>备用全局快捷键（默认 Alt + S）。</summary>
    public string Hotkey { get; set; } = "Alt + S";

    /// <summary>是否启用低级键盘钩子接管系统 Win + S 快捷键。</summary>
    public bool InterceptWinS { get; set; } = true;

    /// <summary>是否自动接管点击开始菜单顶部搜索框。</summary>
    public bool AutoTakeoverSystemSearch { get; set; } = true;

    /// <summary>是否接管任务栏原生搜索图标 / 搜索框点击。</summary>
    public bool TakeoverTaskbarSearch { get; set; } = true;

    /// <summary>搜索面板是否贴合任务栏上方显示（false 时屏幕居中显示，向下兼容）。</summary>
    public bool DockToTaskbar { get; set; } = true;

    /// <summary>面板弹出对齐模式：Auto（自动跟随任务栏左对齐/居中）、Left、Center、ScreenCenter。</summary>
    public string PanelAlignment { get; set; } = "Auto";

    /// <summary>界面皮肤预设：Acrylic / Mica / LiquidGlass / AuroraGlass / PureTransparent / SolidDark。</summary>
    public string Skin { get; set; } = "Acrylic";

    /// <summary>主搜索面板背景不透明度（0.15 ~ 1.0），越低越通透。</summary>
    public double BackgroundOpacity { get; set; } = 0.65;

    /// <summary>贴合任务栏时是否自动适配系统开始菜单的高度与宽度。</summary>
    public bool AutoAdaptStartMenuSize { get; set; } = true;

    /// <summary>是否随 Windows 登录自动启动。</summary>
    public bool StartWithWindows { get; set; } = false;

    /// <summary>默认网页搜索引擎（Bing / Baidu / Google / GitHub）。</summary>
    public string WebSearchEngine { get; set; } = "Bing";

    /// <summary>文件搜索最大返回条数。</summary>
    public int MaxFileResults { get; set; } = 50;

    /// <summary>最近搜索关键词列表。</summary>
    public List<string> RecentQueries { get; set; } = new();

    /// <summary>各搜索项历史启动次数（键为 SearchResult.Id）。</summary>
    public Dictionary<string, int> LaunchCounts { get; set; } = new();
}
