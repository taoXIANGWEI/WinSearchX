using System.Windows.Media;
using Brush = System.Windows.Media.Brush;
using Color = System.Windows.Media.Color;
using LinearGradientBrush = System.Windows.Media.LinearGradientBrush;
using Point = System.Windows.Point;

namespace WinSearchX.Services;

/// <summary>
/// 皮肤预设数据模型：支持深浅双色主题、按可调不透明度（0.15 ~ 1.0）动态生成主面板、卡片、高光与语义文字画刷。
/// </summary>
public sealed record SkinPreset(
    string Id,
    string DisplayName,
    double DefaultOpacity,
    string RootRgbHex,
    string? RootMidRgbHex,
    string? RootEndRgbHex,
    string PreviewSwatchHex,
    string RootBorderHex,
    double GlassSheenOpacity,
    string SearchBoxRgbHex,
    string SearchBoxBorderHex,
    string PreviewCardRgbHex,
    string PreviewCardBorderHex,
    string ItemTileRgbHex,
    string AccentColorHex,
    string AccentGradientStartHex,
    string AccentGradientEndHex,
    int DwmBorderBgr,
    bool IsLightTheme = false)
{
    public static Color ParseColor(string hex) =>
        (Color)System.Windows.Media.ColorConverter.ConvertFromString(hex);

    public static Color WithOpacity(string hex, double opacity)
    {
        Color c = ParseColor(hex);
        byte a = (byte)Math.Clamp((int)Math.Round(opacity * 255.0), 0, 255);
        return Color.FromArgb(a, c.R, c.G, c.B);
    }

    public static SolidColorBrush CreateFrozenBrush(string hex)
    {
        var b = new SolidColorBrush(ParseColor(hex));
        b.Freeze();
        return b;
    }

    public static SolidColorBrush CreateSurfaceBrush(
        string rgbHex,
        double baseOpacity,
        double factor = 1.0,
        double minAlpha = 0.16)
    {
        double alpha = Math.Clamp(baseOpacity * factor, minAlpha, 0.96);
        var b = new SolidColorBrush(WithOpacity(rgbHex, alpha));
        b.Freeze();
        return b;
    }

    public Brush CreateRootBrush(double? opacityOverride = null)
    {
        double op = Math.Clamp(opacityOverride ?? DefaultOpacity, 0.15, 1.0);
        if (!string.IsNullOrEmpty(RootMidRgbHex) && !string.IsNullOrEmpty(RootEndRgbHex))
        {
            var g = new LinearGradientBrush
            {
                StartPoint = new Point(0, 0),
                EndPoint = new Point(1, 1)
            };
            g.GradientStops.Add(new GradientStop(WithOpacity(RootRgbHex, op), 0.0));
            g.GradientStops.Add(new GradientStop(WithOpacity(RootMidRgbHex, Math.Max(0.14, op * 0.94)), 0.52));
            g.GradientStops.Add(new GradientStop(WithOpacity(RootEndRgbHex, op), 1.0));
            g.Freeze();
            return g;
        }

        var solid = new SolidColorBrush(WithOpacity(RootRgbHex, op));
        solid.Freeze();
        return solid;
    }

    public Brush CreateAccentGradientBrush()
    {
        var g = new LinearGradientBrush
        {
            StartPoint = new Point(0, 0),
            EndPoint = new Point(1, 0)
        };
        g.GradientStops.Add(new GradientStop(ParseColor(AccentGradientStartHex), 0.0));
        g.GradientStops.Add(new GradientStop(ParseColor(AccentColorHex), 0.5));
        g.GradientStops.Add(new GradientStop(ParseColor(AccentGradientEndHex), 1.0));
        g.Freeze();
        return g;
    }

    /// <summary>
    /// 按当前深浅主题与透明度构建全套已冻结语义画刷，供主面板 DynamicResource 即时换肤使用。
    /// </summary>
    public IReadOnlyDictionary<string, Brush> BuildThemeBrushes(double? opacityOverride = null)
    {
        double op = Math.Clamp(opacityOverride ?? DefaultOpacity, 0.15, 1.0);

        Brush tileBrush = IsLightTheme
            ? CreateSurfaceBrush("#FFFFFF", op, factor: 0.94, minAlpha: 0.56)
            : CreateSurfaceBrush(ItemTileRgbHex, op, factor: 1.12, minAlpha: 0.28);

        var hoverGrad = new LinearGradientBrush
        {
            StartPoint = new Point(0, 0),
            EndPoint = new Point(1, 0)
        };
        if (IsLightTheme)
        {
            hoverGrad.GradientStops.Add(new GradientStop(ParseColor("#220078D4"), 0.0));
            hoverGrad.GradientStops.Add(new GradientStop(ParseColor("#100067C0"), 0.52));
            hoverGrad.GradientStops.Add(new GradientStop(ParseColor("#040067C0"), 1.0));
        }
        else
        {
            hoverGrad.GradientStops.Add(new GradientStop(ParseColor("#344CC2FF"), 0.0));
            hoverGrad.GradientStops.Add(new GradientStop(ParseColor("#1EFFFFFF"), 0.45));
            hoverGrad.GradientStops.Add(new GradientStop(ParseColor("#06FFFFFF"), 1.0));
        }
        hoverGrad.Freeze();

        if (IsLightTheme)
        {
            return new Dictionary<string, Brush>(StringComparer.Ordinal)
            {
                ["WinSearchX_ItemTileBrush"] = tileBrush,
                ["WSX_ItemTileBrush"] = tileBrush,
                ["WSX_PrimaryTextBrush"] = CreateFrozenBrush("#161B22"),
                ["WSX_SecondaryTextBrush"] = CreateFrozenBrush("#4B5565"),
                ["WSX_MutedTextBrush"] = CreateFrozenBrush("#64748B"),
                ["WSX_PlaceholderBrush"] = CreateFrozenBrush("#6D7788"),
                ["WSX_AccentBrush"] = CreateFrozenBrush(AccentColorHex),
                ["WSX_AccentTextBrush"] = CreateFrozenBrush("#005FB8"),
                ["WSX_SubtleFillBrush"] = CreateFrozenBrush("#100F172A"),
                ["WSX_SubtleHoverFillBrush"] = CreateFrozenBrush("#1A0F172A"),
                ["WSX_SubtleBorderBrush"] = CreateFrozenBrush("#220F172A"),
                ["WSX_SeparatorBrush"] = CreateFrozenBrush("#1C0F172A"),
                ["WSX_HoverItemBgBrush"] = hoverGrad,
                ["WSX_HoverItemBorderBrush"] = CreateFrozenBrush("#480078D4"),
                ["WSX_SelectedItemBgBrush"] = CreateFrozenBrush("#220078D4"),
                ["WSX_SelectedItemBorderBrush"] = CreateFrozenBrush("#660078D4"),
                ["WSX_TabPillBgBrush"] = CreateFrozenBrush("#220078D4"),
                ["WSX_TabPillBorderBrush"] = CreateFrozenBrush("#700067C0"),
                ["WSX_KbdBgBrush"] = CreateFrozenBrush("#140F172A"),
                ["WSX_KbdBorderBrush"] = CreateFrozenBrush("#280F172A"),
                ["WSX_CodeBlockBgBrush"] = CreateSurfaceBrush("#E6EDF5", op, factor: 0.96, minAlpha: 0.72),
                ["WSX_CodeBlockTextBrush"] = CreateFrozenBrush("#1E293B"),
                ["WSX_ContextMenuBgBrush"] = CreateFrozenBrush("#FAFBFDFF"),
                ["WSX_ContextMenuBorderBrush"] = CreateFrozenBrush("#2C0F172A"),
                ["WSX_ContextMenuHoverBrush"] = CreateFrozenBrush("#180078D4"),
                ["WSX_GroupHeaderBrush"] = CreateFrozenBrush("#566376"),
                ["WSX_ChipBgBrush"] = CreateSurfaceBrush("#FFFFFF", op, factor: 0.96, minAlpha: 0.62),
                ["WSX_ChipBorderBrush"] = CreateFrozenBrush("#280F172A"),
                ["WSX_ChipHoverBgBrush"] = CreateFrozenBrush("#1C0078D4"),
                ["WSX_LaunchpadTileBgBrush"] = CreateSurfaceBrush("#FFFFFF", op, factor: 0.92, minAlpha: 0.56),
                ["WSX_LaunchpadTileBorderBrush"] = CreateFrozenBrush("#200F172A"),
                ["WSX_LaunchpadTileHoverBgBrush"] = CreateFrozenBrush("#180078D4"),
                ["WSX_LaunchpadTileHoverBorderBrush"] = CreateFrozenBrush("#580078D4"),
                ["WSX_BadgeBgBrush"] = CreateFrozenBrush("#1A0078D4"),
                ["WSX_BadgeBorderBrush"] = CreateFrozenBrush("#440078D4"),
                ["WSX_ScrollbarThumbBrush"] = CreateFrozenBrush("#5864748B")
            };
        }

        return new Dictionary<string, Brush>(StringComparer.Ordinal)
        {
            ["WinSearchX_ItemTileBrush"] = tileBrush,
            ["WSX_ItemTileBrush"] = tileBrush,
            ["WSX_PrimaryTextBrush"] = CreateFrozenBrush("#F5F7FA"),
            ["WSX_SecondaryTextBrush"] = CreateFrozenBrush("#A4AEBC"),
            ["WSX_MutedTextBrush"] = CreateFrozenBrush("#8E98A8"),
            ["WSX_PlaceholderBrush"] = CreateFrozenBrush("#9AA3B2"),
            ["WSX_AccentBrush"] = CreateFrozenBrush(AccentColorHex),
            ["WSX_AccentTextBrush"] = CreateFrozenBrush("#7CE0FF"),
            ["WSX_SubtleFillBrush"] = CreateFrozenBrush("#20FFFFFF"),
            ["WSX_SubtleHoverFillBrush"] = CreateFrozenBrush("#34FFFFFF"),
            ["WSX_SubtleBorderBrush"] = CreateFrozenBrush("#2EFFFFFF"),
            ["WSX_SeparatorBrush"] = CreateFrozenBrush("#2CFFFFFF"),
            ["WSX_HoverItemBgBrush"] = hoverGrad,
            ["WSX_HoverItemBorderBrush"] = CreateFrozenBrush("#4262C8FF"),
            ["WSX_SelectedItemBgBrush"] = CreateFrozenBrush("#32FFFFFF"),
            ["WSX_SelectedItemBorderBrush"] = CreateFrozenBrush("#48FFFFFF"),
            ["WSX_TabPillBgBrush"] = CreateFrozenBrush("#521E527D"),
            ["WSX_TabPillBorderBrush"] = CreateFrozenBrush("#994CC2FF"),
            ["WSX_KbdBgBrush"] = CreateFrozenBrush("#22FFFFFF"),
            ["WSX_KbdBorderBrush"] = CreateFrozenBrush("#3CFFFFFF"),
            ["WSX_CodeBlockBgBrush"] = CreateSurfaceBrush("#10141C", op, factor: 1.05, minAlpha: 0.45),
            ["WSX_CodeBlockTextBrush"] = CreateFrozenBrush("#D6E2F0"),
            ["WSX_ContextMenuBgBrush"] = CreateFrozenBrush("#FA22262E"),
            ["WSX_ContextMenuBorderBrush"] = CreateFrozenBrush("#48FFFFFF"),
            ["WSX_ContextMenuHoverBrush"] = CreateFrozenBrush("#363C46"),
            ["WSX_GroupHeaderBrush"] = CreateFrozenBrush("#8E9AB0"),
            ["WSX_ChipBgBrush"] = CreateFrozenBrush("#24FFFFFF"),
            ["WSX_ChipBorderBrush"] = CreateFrozenBrush("#34FFFFFF"),
            ["WSX_ChipHoverBgBrush"] = CreateFrozenBrush("#384CC2FF"),
            ["WSX_LaunchpadTileBgBrush"] = CreateSurfaceBrush(ItemTileRgbHex, op, factor: 0.92, minAlpha: 0.22),
            ["WSX_LaunchpadTileBorderBrush"] = CreateFrozenBrush("#2EFFFFFF"),
            ["WSX_LaunchpadTileHoverBgBrush"] = CreateFrozenBrush("#2A4CC2FF"),
            ["WSX_LaunchpadTileHoverBorderBrush"] = CreateFrozenBrush("#664CC2FF"),
            ["WSX_BadgeBgBrush"] = CreateFrozenBrush("#381E527D"),
            ["WSX_BadgeBorderBrush"] = CreateFrozenBrush("#554CC2FF"),
            ["WSX_ScrollbarThumbBrush"] = CreateFrozenBrush("#55808896")
        };
    }
}

/// <summary>
/// 皮肤预设注册表：提供 8 套深浅双色 Windows 11 磨砂、云母、液态透明与极光玻璃皮肤。
/// </summary>
public static class SkinService
{
    public static IReadOnlyList<SkinPreset> AllPresets { get; } = new SkinPreset[]
    {
        new(
            Id: "Acrylic",
            DisplayName: "亚克力磨砂",
            DefaultOpacity: 0.68,
            RootRgbHex: "#181C24",
            RootMidRgbHex: null,
            RootEndRgbHex: null,
            PreviewSwatchHex: "#CC232B38",
            RootBorderHex: "#44FFFFFF",
            GlassSheenOpacity: 0.50,
            SearchBoxRgbHex: "#232833",
            SearchBoxBorderHex: "#48FFFFFF",
            PreviewCardRgbHex: "#232833",
            PreviewCardBorderHex: "#38FFFFFF",
            ItemTileRgbHex: "#2C323E",
            AccentColorHex: "#4CC2FF",
            AccentGradientStartHex: "#38BDF8",
            AccentGradientEndHex: "#818CF8",
            DwmBorderBgr: 0x4E463E,
            IsLightTheme: false),
        new(
            Id: "Mica",
            DisplayName: "毛玻璃云母",
            DefaultOpacity: 0.74,
            RootRgbHex: "#1B2028",
            RootMidRgbHex: null,
            RootEndRgbHex: null,
            PreviewSwatchHex: "#CC2B313D",
            RootBorderHex: "#38FFFFFF",
            GlassSheenOpacity: 0.35,
            SearchBoxRgbHex: "#252A34",
            SearchBoxBorderHex: "#3EFFFFFF",
            PreviewCardRgbHex: "#252B36",
            PreviewCardBorderHex: "#32FFFFFF",
            ItemTileRgbHex: "#2F3541",
            AccentColorHex: "#60CDFF",
            AccentGradientStartHex: "#38BDF8",
            AccentGradientEndHex: "#60A5FA",
            DwmBorderBgr: 0x4A443C,
            IsLightTheme: false),
        new(
            Id: "LiquidGlass",
            DisplayName: "液态透明玻璃",
            DefaultOpacity: 0.42,
            RootRgbHex: "#141E2B",
            RootMidRgbHex: null,
            RootEndRgbHex: null,
            PreviewSwatchHex: "#AA1D3856",
            RootBorderHex: "#66FFFFFF",
            GlassSheenOpacity: 0.88,
            SearchBoxRgbHex: "#1B2738",
            SearchBoxBorderHex: "#629CD9FF",
            PreviewCardRgbHex: "#1B2738",
            PreviewCardBorderHex: "#50FFFFFF",
            ItemTileRgbHex: "#223146",
            AccentColorHex: "#70D6FF",
            AccentGradientStartHex: "#67E8F9",
            AccentGradientEndHex: "#A5B4FC",
            DwmBorderBgr: 0x705844,
            IsLightTheme: false),
        new(
            Id: "AuroraGlass",
            DisplayName: "极光幻彩玻璃",
            DefaultOpacity: 0.58,
            RootRgbHex: "#101F36",
            RootMidRgbHex: "#1F1738",
            RootEndRgbHex: "#0D2434",
            PreviewSwatchHex: "#CC24204A",
            RootBorderHex: "#56B892FF",
            GlassSheenOpacity: 0.68,
            SearchBoxRgbHex: "#1A2238",
            SearchBoxBorderHex: "#5C8AB4F8",
            PreviewCardRgbHex: "#182238",
            PreviewCardBorderHex: "#48B892FF",
            ItemTileRgbHex: "#222D48",
            AccentColorHex: "#7CE8FF",
            AccentGradientStartHex: "#38BDF8",
            AccentGradientEndHex: "#C084FC",
            DwmBorderBgr: 0x6E3C56,
            IsLightTheme: false),
        new(
            Id: "FrostedWhite",
            DisplayName: "冰白磨砂",
            DefaultOpacity: 0.78,
            RootRgbHex: "#F4F8FD",
            RootMidRgbHex: "#EBF3FC",
            RootEndRgbHex: "#F8FBFF",
            PreviewSwatchHex: "#EEEDF4FD",
            RootBorderHex: "#D8FFFFFF",
            GlassSheenOpacity: 0.82,
            SearchBoxRgbHex: "#FFFFFF",
            SearchBoxBorderHex: "#420067C0",
            PreviewCardRgbHex: "#FFFFFF",
            PreviewCardBorderHex: "#240F172A",
            ItemTileRgbHex: "#FFFFFF",
            AccentColorHex: "#0067C0",
            AccentGradientStartHex: "#0078D4",
            AccentGradientEndHex: "#38BDF8",
            DwmBorderBgr: 0xDDD4CC,
            IsLightTheme: true),
        new(
            Id: "LightMica",
            DisplayName: "浅色云母",
            DefaultOpacity: 0.88,
            RootRgbHex: "#F2F4F8",
            RootMidRgbHex: null,
            RootEndRgbHex: null,
            PreviewSwatchHex: "#F2F2F4F8",
            RootBorderHex: "#360F172A",
            GlassSheenOpacity: 0.36,
            SearchBoxRgbHex: "#FFFFFF",
            SearchBoxBorderHex: "#2A0F172A",
            PreviewCardRgbHex: "#FAFBFD",
            PreviewCardBorderHex: "#200F172A",
            ItemTileRgbHex: "#FFFFFF",
            AccentColorHex: "#0067C0",
            AccentGradientStartHex: "#0067C0",
            AccentGradientEndHex: "#2B88D8",
            DwmBorderBgr: 0xDCD8D4,
            IsLightTheme: true),
        new(
            Id: "PureTransparent",
            DisplayName: "极简透明",
            DefaultOpacity: 0.25,
            RootRgbHex: "#11151D",
            RootMidRgbHex: null,
            RootEndRgbHex: null,
            PreviewSwatchHex: "#66182230",
            RootBorderHex: "#54FFFFFF",
            GlassSheenOpacity: 0.58,
            SearchBoxRgbHex: "#1A202A",
            SearchBoxBorderHex: "#48FFFFFF",
            PreviewCardRgbHex: "#1B212B",
            PreviewCardBorderHex: "#40FFFFFF",
            ItemTileRgbHex: "#242B37",
            AccentColorHex: "#4CC2FF",
            AccentGradientStartHex: "#38BDF8",
            AccentGradientEndHex: "#60A5FA",
            DwmBorderBgr: 0x524B45,
            IsLightTheme: false),
        new(
            Id: "SolidDark",
            DisplayName: "深邃暗夜",
            DefaultOpacity: 0.96,
            RootRgbHex: "#1B1D22",
            RootMidRgbHex: null,
            RootEndRgbHex: null,
            PreviewSwatchHex: "#FF1B1D22",
            RootBorderHex: "#36FFFFFF",
            GlassSheenOpacity: 0.14,
            SearchBoxRgbHex: "#282B31",
            SearchBoxBorderHex: "#3C414B",
            PreviewCardRgbHex: "#24272D",
            PreviewCardBorderHex: "#353A44",
            ItemTileRgbHex: "#2A2E35",
            AccentColorHex: "#4CC2FF",
            AccentGradientStartHex: "#38BDF8",
            AccentGradientEndHex: "#60A5FA",
            DwmBorderBgr: 0x3D3D3D,
            IsLightTheme: false)
    };

    public static SkinPreset GetPreset(string? id)
    {
        if (!string.IsNullOrWhiteSpace(id))
        {
            foreach (var preset in AllPresets)
            {
                if (string.Equals(preset.Id, id, StringComparison.OrdinalIgnoreCase))
                {
                    return preset;
                }
            }
        }
        return AllPresets[0];
    }

    public static string GetNextSkinId(string? currentId)
    {
        for (int i = 0; i < AllPresets.Count; i++)
        {
            if (string.Equals(AllPresets[i].Id, currentId, StringComparison.OrdinalIgnoreCase))
            {
                return AllPresets[(i + 1) % AllPresets.Count].Id;
            }
        }
        return AllPresets[0].Id;
    }
}
