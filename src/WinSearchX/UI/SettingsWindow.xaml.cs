using System.Diagnostics;
using System.Windows;
using System.Windows.Input;
using System.Windows.Media.Animation;
using WinSearchX.Native;
using WinSearchX.Services;
using Brush = System.Windows.Media.Brush;
using KeyEventArgs = System.Windows.Input.KeyEventArgs;
using MessageBox = System.Windows.MessageBox;
using RadioButton = System.Windows.Controls.RadioButton;

namespace WinSearchX.UI;

/// <summary>
/// WinSearchX 设置窗口逻辑（双栏左侧导航 + 内置实时迷你预览 + 主窗口同步预览与取消无痕回滚）。
/// </summary>
public partial class SettingsWindow : Window
{
    private readonly ConfigService _config;
    private readonly Action _onSettingsApplied;
    private readonly Action _onRefreshApps;
    private readonly Action<string?, double>? _onLivePreviewSkin;
    private readonly Action<bool, Window>? _onToggleLivePreview;

    private string _selectedSkin = "Acrylic";
    private string _originalSkin = "Acrylic";
    private double _originalOpacity = 0.68;
    private bool _saved;
    private bool _isLoading;

    public SettingsWindow(
        ConfigService config,
        Action onSettingsApplied,
        Action onRefreshApps,
        Action<string?, double>? onLivePreviewSkin = null,
        Action<bool, Window>? onToggleLivePreview = null)
    {
        _config = config;
        _onSettingsApplied = onSettingsApplied;
        _onRefreshApps = onRefreshApps;
        _onLivePreviewSkin = onLivePreviewSkin;
        _onToggleLivePreview = onToggleLivePreview;

        InitializeComponent();
        PreviewKeyDown += SettingsWindow_PreviewKeyDown;
        Closed += SettingsWindow_Closed;
        LoadValues();
    }

    private void LoadValues()
    {
        _isLoading = true;
        try
        {
            var cfg = _config.Current;
            _originalSkin = SkinService.GetPreset(cfg.Skin).Id;
            _originalOpacity = Math.Clamp(cfg.BackgroundOpacity, 0.15, 1.0);
            _selectedSkin = _originalSkin;

            ChkInterceptWinS.IsChecked = cfg.InterceptWinS;
            ChkAutoTakeoverSearch.IsChecked = cfg.AutoTakeoverSystemSearch;
            ChkTakeoverTaskbarSearch.IsChecked = cfg.TakeoverTaskbarSearch;
            ChkAutoAdaptSize.IsChecked = cfg.AutoAdaptStartMenuSize;
            ChkStartWithWindows.IsChecked = cfg.StartWithWindows;

            SelectSkinCard(_selectedSkin);

            int percent = (int)Math.Clamp(Math.Round(_originalOpacity * 100.0), 15, 100);
            SliderOpacity.Value = percent;
            TxtOpacityPercent.Text = $"{percent}%";

            TransparencyHintBar.Visibility = Win32Interop.IsSystemTransparencyEnabled()
                ? Visibility.Collapsed
                : Visibility.Visible;

            string align = string.IsNullOrWhiteSpace(cfg.PanelAlignment) ? "Auto" : cfg.PanelAlignment;
            if (string.Equals(align, "Auto", StringComparison.OrdinalIgnoreCase) && !cfg.DockToTaskbar)
            {
                align = "ScreenCenter";
            }
            CmbPanelAlignment.SelectedValue = align;
            if (CmbPanelAlignment.SelectedIndex < 0) CmbPanelAlignment.SelectedIndex = 0;

            CmbHotkey.SelectedValue = cfg.Hotkey;
            if (CmbHotkey.SelectedIndex < 0) CmbHotkey.Text = cfg.Hotkey;

            CmbWebEngine.SelectedValue = cfg.WebSearchEngine;
            if (CmbWebEngine.SelectedIndex < 0) CmbWebEngine.SelectedIndex = 0;

            CmbMaxFileResults.SelectedValue = cfg.MaxFileResults.ToString();
            if (CmbMaxFileResults.SelectedIndex < 0) CmbMaxFileResults.SelectedIndex = 1;

            UpdateMiniPreview();
            RefreshEverythingStatus();
        }
        finally
        {
            _isLoading = false;
        }
    }

    private void SelectSkinCard(string skinId)
    {
        RadioButton[] cards =
        {
            CardSkinAcrylic, CardSkinMica, CardSkinLiquidGlass, CardSkinAuroraGlass,
            CardSkinFrostedWhite, CardSkinLightMica, CardSkinPureTransparent, CardSkinSolidDark
        };
        foreach (var card in cards)
        {
            if (string.Equals(card.Tag?.ToString(), skinId, StringComparison.OrdinalIgnoreCase))
            {
                card.IsChecked = true;
                return;
            }
        }
        CardSkinAcrylic.IsChecked = true;
    }

    private void UpdateMiniPreview()
    {
        if (MiniPreviewCard == null || SliderOpacity == null) return;

        var preset = SkinService.GetPreset(_selectedSkin);
        double op = Math.Clamp(SliderOpacity.Value / 100.0, 0.15, 1.0);
        var theme = preset.BuildThemeBrushes(op);

        MiniPreviewCard.Background = preset.CreateRootBrush(op);
        MiniPreviewCard.BorderBrush = SkinPreset.CreateFrozenBrush(preset.RootBorderHex);

        double boxMinAlpha = preset.IsLightTheme ? 0.62 : 0.24;
        MiniPreviewSearchBar.Background = SkinPreset.CreateSurfaceBrush(preset.SearchBoxRgbHex, op, factor: 0.98, minAlpha: boxMinAlpha);
        MiniPreviewSearchBar.BorderBrush = SkinPreset.CreateFrozenBrush(preset.SearchBoxBorderHex);

        MiniPreviewSearchText.Foreground = theme["WSX_PlaceholderBrush"];
        MiniPreviewRow1.Background = theme["WSX_SelectedItemBgBrush"];
        MiniPreviewTitle.Foreground = theme["WSX_PrimaryTextBrush"];
        MiniPreviewTitle.Text = $"{preset.DisplayName} · {(preset.IsLightTheme ? "浅色主题" : "深色主题")}";
        MiniPreviewSub.Foreground = theme["WSX_AccentTextBrush"];
        MiniPreviewSub.Text = $"{(int)Math.Round(op * 100)}%";
    }

    private void TriggerLivePreviewUpdate()
    {
        UpdateMiniPreview();
        if (_isLoading) return;

        double op = Math.Clamp(SliderOpacity.Value / 100.0, 0.15, 1.0);
        _onLivePreviewSkin?.Invoke(_selectedSkin, op);
    }

    private void NavTab_Checked(object sender, RoutedEventArgs e)
    {
        if (PageAppearance == null || sender is not RadioButton rb || rb.Tag == null) return;

        string tag = rb.Tag.ToString()!;
        PageAppearance.Visibility = tag == "Appearance" ? Visibility.Visible : Visibility.Collapsed;
        PageShortcuts.Visibility = tag == "Shortcuts" ? Visibility.Visible : Visibility.Collapsed;
        PageSearch.Visibility = tag == "Search" ? Visibility.Visible : Visibility.Collapsed;
        PageAbout.Visibility = tag == "About" ? Visibility.Visible : Visibility.Collapsed;

        RightScroll?.ScrollToTop();

        var dur = TimeSpan.FromMilliseconds(160);
        var ease = new CubicEase { EasingMode = EasingMode.EaseOut };
        PageContainer.BeginAnimation(OpacityProperty, new DoubleAnimation(0.45, 1.0, dur));
        PageSlideTransform.BeginAnimation(System.Windows.Media.TranslateTransform.YProperty, new DoubleAnimation(10.0, 0.0, dur) { EasingFunction = ease });
    }

    private void ChkLivePreviewMain_Changed(object sender, RoutedEventArgs e)
    {
        if (_isLoading) return;
        bool enable = ChkLivePreviewMain.IsChecked == true;
        _onToggleLivePreview?.Invoke(enable, this);
        if (enable)
        {
            double op = Math.Clamp(SliderOpacity.Value / 100.0, 0.15, 1.0);
            _onLivePreviewSkin?.Invoke(_selectedSkin, op);
        }
    }

    private void SkinCard_Checked(object sender, RoutedEventArgs e)
    {
        if (sender is not RadioButton rb || rb.Tag == null) return;
        _selectedSkin = rb.Tag.ToString()!;
        if (_isLoading) return;

        var preset = SkinService.GetPreset(_selectedSkin);
        SliderOpacity.Value = Math.Clamp(Math.Round(preset.DefaultOpacity * 100.0), 15, 100);
        TriggerLivePreviewUpdate();
    }

    private void SliderOpacity_ValueChanged(object sender, RoutedPropertyChangedEventArgs<double> e)
    {
        if (TxtOpacityPercent == null) return;
        TxtOpacityPercent.Text = $"{(int)Math.Round(e.NewValue)}%";
        TriggerLivePreviewUpdate();
    }

    private void TitleBar_MouseLeftButtonDown(object sender, MouseButtonEventArgs e)
    {
        if (e.LeftButton == MouseButtonState.Pressed)
        {
            DragMove();
        }
    }

    private void SettingsWindow_PreviewKeyDown(object sender, KeyEventArgs e)
    {
        if (e.Key == Key.Escape)
        {
            Close();
            e.Handled = true;
        }
    }

    private void SettingsWindow_Closed(object? sender, EventArgs e)
    {
        _onToggleLivePreview?.Invoke(false, this);
        if (!_saved)
        {
            _onLivePreviewSkin?.Invoke(_originalSkin, _originalOpacity);
        }
    }

    private void RefreshEverythingStatus()
    {
        if (EverythingIpc.IsAvailable(out bool loaded))
        {
            TxtEverythingStatus.Text = loaded
                ? "已连接到桌面版 Everything IPC，正在使用全盘毫秒级秒搜。"
                : "已检测到 Everything 窗口，数据库正在加载中...";
            BtnStartEverything.IsEnabled = false;
        }
        else
        {
            string? exe = EverythingIpc.FindInstalledEverythingExe();
            TxtEverythingStatus.Text = exe != null
                ? $"未检测到当前用户桌面会话中的 Everything IPC 窗口（当前使用原生常用目录索引）。已在 {exe} 找到程序，可点击下方按钮以后台模式拉起。"
                : "未检测到 Everything 桌面实例，目前正在使用内置多线程常用目录索引（桌面、文档、下载等）。";
            BtnStartEverything.IsEnabled = exe != null;
        }
    }

    private void BtnOpenPersonalization_Click(object sender, RoutedEventArgs e)
    {
        try
        {
            Process.Start(new ProcessStartInfo { FileName = "ms-settings:personalization-colors", UseShellExecute = true });
        }
        catch
        {
        }
    }

    private void BtnOpenTaskbarSettings_Click(object sender, RoutedEventArgs e)
    {
        try
        {
            Process.Start(new ProcessStartInfo { FileName = "ms-settings:taskbar", UseShellExecute = true });
        }
        catch
        {
        }
    }

    private void BtnOpenGitHub_Click(object sender, RoutedEventArgs e)
    {
        try
        {
            Process.Start(new ProcessStartInfo { FileName = "https://github.com/taoXIANGWEI/WinSearchX", UseShellExecute = true });
        }
        catch
        {
        }
    }

    private void BtnOpenConfigDir_Click(object sender, RoutedEventArgs e)
    {
        try
        {
            Process.Start(new ProcessStartInfo
            {
                FileName = "explorer.exe",
                Arguments = _config.ConfigDirectory,
                UseShellExecute = true
            });
        }
        catch
        {
        }
    }

    private void BtnCreateShortcut_Click(object sender, RoutedEventArgs e)
    {
        var (ok, path) = _config.CreateStartMenuAndDesktopShortcut(createDesktopToo: true);
        if (ok)
        {
            MessageBox.Show(
                $"已在开始菜单和桌面生成 WinSearchX 放大镜快捷方式：\n{path}\n\n在开始菜单或桌面右键该图标 →“固定到任务栏”，即可拖到任务栏最左侧替代原生搜索按钮。",
                "创建成功",
                MessageBoxButton.OK,
                MessageBoxImage.Information);
        }
        else
        {
            MessageBox.Show("创建快捷方式失败，请检查文件权限。", "提示", MessageBoxButton.OK, MessageBoxImage.Warning);
        }
    }

    private void BtnRefreshApps_Click(object sender, RoutedEventArgs e)
    {
        Task.Run(_onRefreshApps);
        MessageBox.Show("已触发后台重新扫描开始菜单与系统应用索引。", "刷新索引", MessageBoxButton.OK, MessageBoxImage.Information);
    }

    private void BtnStartEverything_Click(object sender, RoutedEventArgs e)
    {
        if (EverythingIpc.TryStartEverythingBackground())
        {
            Task.Delay(1200).ContinueWith(_ => Dispatcher.Invoke(RefreshEverythingStatus));
        }
    }

    private void BtnSave_Click(object sender, RoutedEventArgs e)
    {
        var cfg = _config.Current;
        cfg.InterceptWinS = ChkInterceptWinS.IsChecked == true;
        cfg.AutoTakeoverSystemSearch = ChkAutoTakeoverSearch.IsChecked == true;
        cfg.TakeoverTaskbarSearch = ChkTakeoverTaskbarSearch.IsChecked == true;
        cfg.AutoAdaptStartMenuSize = ChkAutoAdaptSize.IsChecked == true;
        cfg.Skin = _selectedSkin;
        cfg.BackgroundOpacity = Math.Clamp(SliderOpacity.Value / 100.0, 0.15, 1.0);
        string alignment = CmbPanelAlignment.SelectedValue?.ToString() ?? "Auto";
        cfg.PanelAlignment = alignment;
        cfg.DockToTaskbar = !string.Equals(alignment, "ScreenCenter", StringComparison.OrdinalIgnoreCase);
        cfg.Hotkey = string.IsNullOrWhiteSpace(CmbHotkey.SelectedValue?.ToString() ?? CmbHotkey.Text)
            ? "Alt + S"
            : (CmbHotkey.SelectedValue?.ToString() ?? CmbHotkey.Text).Trim();
        cfg.WebSearchEngine = CmbWebEngine.SelectedValue?.ToString() ?? "Bing";
        if (int.TryParse(CmbMaxFileResults.SelectedValue?.ToString(), out int maxFiles) && maxFiles is >= 10 and <= 200)
        {
            cfg.MaxFileResults = maxFiles;
        }

        _config.ApplyStartupRegistry(ChkStartWithWindows.IsChecked == true);
        _saved = true;
        _onSettingsApplied();
        Close();
    }

    private void BtnCancel_Click(object sender, RoutedEventArgs e) => Close();
    private void BtnClose_Click(object sender, RoutedEventArgs e) => Close();
}
