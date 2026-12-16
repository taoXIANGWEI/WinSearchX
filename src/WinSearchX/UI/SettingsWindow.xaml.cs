using System.Diagnostics;
using System.Windows;
using System.Windows.Input;
using WinSearchX.Native;
using WinSearchX.Services;
using KeyEventArgs = System.Windows.Input.KeyEventArgs;
using MessageBox = System.Windows.MessageBox;
using RadioButton = System.Windows.Controls.RadioButton;

namespace WinSearchX.UI;

/// <summary>
/// WinSearchX 设置窗口逻辑（无边框深色 Fluent + 皮肤卡片 + 实时透明度调节）。
/// </summary>
public partial class SettingsWindow : Window
{
    private readonly ConfigService _config;
    private readonly Action _onSettingsApplied;
    private readonly Action _onRefreshApps;
    private string _selectedSkin = "Acrylic";
    private bool _isLoading;

    public SettingsWindow(ConfigService config, Action onSettingsApplied, Action onRefreshApps)
    {
        _config = config;
        _onSettingsApplied = onSettingsApplied;
        _onRefreshApps = onRefreshApps;

        InitializeComponent();
        PreviewKeyDown += SettingsWindow_PreviewKeyDown;
        LoadValues();
    }

    private void LoadValues()
    {
        _isLoading = true;
        try
        {
            var cfg = _config.Current;
            ChkInterceptWinS.IsChecked = cfg.InterceptWinS;
            ChkAutoTakeoverSearch.IsChecked = cfg.AutoTakeoverSystemSearch;
            ChkTakeoverTaskbarSearch.IsChecked = cfg.TakeoverTaskbarSearch;
            ChkAutoAdaptSize.IsChecked = cfg.AutoAdaptStartMenuSize;
            ChkStartWithWindows.IsChecked = cfg.StartWithWindows;

            _selectedSkin = SkinService.GetPreset(cfg.Skin).Id;
            SelectSkinCard(_selectedSkin);

            int percent = (int)Math.Clamp(Math.Round(cfg.BackgroundOpacity * 100.0), 15, 100);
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
            CardSkinAcrylic, CardSkinMica, CardSkinLiquidGlass,
            CardSkinAuroraGlass, CardSkinPureTransparent, CardSkinSolidDark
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

    private void SkinCard_Checked(object sender, RoutedEventArgs e)
    {
        if (sender is not RadioButton rb || rb.Tag == null) return;
        _selectedSkin = rb.Tag.ToString()!;
        if (_isLoading) return;

        var preset = SkinService.GetPreset(_selectedSkin);
        SliderOpacity.Value = Math.Clamp(Math.Round(preset.DefaultOpacity * 100.0), 15, 100);
    }

    private void SliderOpacity_ValueChanged(object sender, RoutedPropertyChangedEventArgs<double> e)
    {
        if (TxtOpacityPercent == null) return;
        TxtOpacityPercent.Text = $"{(int)Math.Round(e.NewValue)}%";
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

        _config.ApplyStartupRegistry(ChkStartWithWindows.IsChecked == true);
        _onSettingsApplied();
        Close();
    }

    private void BtnCancel_Click(object sender, RoutedEventArgs e) => Close();
    private void BtnClose_Click(object sender, RoutedEventArgs e) => Close();
}
