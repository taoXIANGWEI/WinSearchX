using System.Windows.Media;
using Brush = System.Windows.Media.Brush;
using Color = System.Windows.Media.Color;
using LinearGradientBrush = System.Windows.Media.LinearGradientBrush;
using Point = System.Windows.Point;

namespace WinSearchX.Services;

/// <summary>
/// 皮肤预设数据模型：支持按可调不透明度（0.15 ~ 1.0）动态生成主面板、卡片与高光画刷。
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
    int DwmBorderBgr)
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
}

/// <summary>
/// 皮肤预设注册表：提供 6 套 Windows 11 磨砂、云母、液态透明与极光玻璃皮肤。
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
            DwmBorderBgr: 0x4E463E),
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
            DwmBorderBgr: 0x4A443C),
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
            DwmBorderBgr: 0x705844),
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
            DwmBorderBgr: 0x6E3C56),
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
            DwmBorderBgr: 0x524B45),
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
            DwmBorderBgr: 0x3D3D3D)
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
