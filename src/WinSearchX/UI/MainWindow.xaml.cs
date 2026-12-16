using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Interop;
using System.Windows.Media;
using System.Windows.Media.Animation;
using WinSearchX.Models;
using WinSearchX.Native;
using WinSearchX.Services;
using Brush = System.Windows.Media.Brush;
using Color = System.Windows.Media.Color;
using ContextMenu = System.Windows.Controls.ContextMenu;
using FontFamily = System.Windows.Media.FontFamily;
using KeyEventArgs = System.Windows.Input.KeyEventArgs;
using MenuItem = System.Windows.Controls.MenuItem;
using MouseEventArgs = System.Windows.Input.MouseEventArgs;
using Point = System.Windows.Point;
using RadioButton = System.Windows.Controls.RadioButton;
using Separator = System.Windows.Controls.Separator;

namespace WinSearchX.UI;

/// <summary>
/// WinSearchX 主搜索面板窗口（Win11 原生磨砂/云母/液态玻璃 + Fluent 分层动效）。
/// </summary>
public partial class MainWindow : Window
{
    private readonly SearchEngine _engine;
    private readonly ConfigService _config;
    private readonly HistoryService _history;
    private readonly Action _openSettingsAction;

    private CancellationTokenSource? _searchCts;
    private CancellationTokenSource? _hideAnimCts;
    private CancellationTokenSource? _toastCts;
    private SearchCategory _activeFilter = SearchCategory.All;
    private DateTime _lastShownUtc = DateTime.MinValue;
    private bool _isInitializing = true;
    private bool _isContextMenuOpen;
    private bool _openedFromStartMenu;
    private bool _isHiding;
    private string? _lastPreviewItemId;
    private double _targetTopDip;
    private ScrollViewer? _resultsScrollViewer;
    private double _targetScrollOffset;
    private bool _isSmoothScrolling;
    private bool _topGlowVisible;
    private bool _bottomGlowVisible;

    public sealed record DetailFieldItem(string Key, string Value);

    public MainWindow(
        SearchEngine engine,
        ConfigService config,
        HistoryService history,
        Action openSettingsAction)
    {
        _engine = engine;
        _config = config;
        _history = history;
        _openSettingsAction = openSettingsAction;

        InitializeComponent();

        // 预先确保底层窗口句柄存在，以便即便主窗体未显示也能立即挂载 WM_HOTKEY 监听
        new WindowInteropHelper(this).EnsureHandle();

        PreviewKeyDown += MainWindow_PreviewKeyDown;
        Deactivated += MainWindow_Deactivated;
        SourceInitialized += (_, _) => ApplySkin(_config.Current.Skin, _config.Current.BackgroundOpacity, animate: false);

        _isInitializing = false;
    }

    public IntPtr Handle => new WindowInteropHelper(this).Handle;

    /// <summary>
    /// 实时应用皮肤预设与背景不透明度（0.15 ~ 1.0），透明模式下直接透出背后桌面内容。
    /// </summary>
    public void ApplySkin(string? skinId, double? opacityOverride = null, bool animate = true)
    {
        var preset = SkinService.GetPreset(skinId);
        double op = Math.Clamp(opacityOverride ?? _config.Current.BackgroundOpacity, 0.15, 1.0);

        RootCard.Background = preset.CreateRootBrush(op);
        RootCard.BorderBrush = SkinPreset.CreateFrozenBrush(preset.RootBorderHex);
        GlassSheenBorder.Opacity = preset.GlassSheenOpacity;

        SearchBoxBorder.Background = SkinPreset.CreateSurfaceBrush(preset.SearchBoxRgbHex, op, factor: 1.05, minAlpha: 0.24);
        SearchBoxBorder.BorderBrush = SkinPreset.CreateFrozenBrush(preset.SearchBoxBorderHex);

        PreviewCardBorder.Background = SkinPreset.CreateSurfaceBrush(preset.PreviewCardRgbHex, op, factor: 0.85, minAlpha: 0.16);
        PreviewCardBorder.BorderBrush = SkinPreset.CreateFrozenBrush(preset.PreviewCardBorderHex);

        FocusAccentBar.Background = preset.CreateAccentGradientBrush();
        Resources["WinSearchX_ItemTileBrush"] = SkinPreset.CreateSurfaceBrush(preset.ItemTileRgbHex, op, factor: 1.12, minAlpha: 0.28);

        Win32Interop.ApplyWin11Backdrop(this, preset.Id, op, preset.DwmBorderBgr);
        SkinLabelFooter.Text = $"WinSearchX · {preset.DisplayName}";

        if (animate && IsVisible)
        {
            var dur = TimeSpan.FromMilliseconds(220);
            var ease = new CubicEase { EasingMode = EasingMode.EaseOut };
            RootCard.BeginAnimation(OpacityProperty, new DoubleAnimation(0.72, 1.0, dur));
            RootScale.BeginAnimation(ScaleTransform.ScaleXProperty, new DoubleAnimation(0.985, 1.0, dur) { EasingFunction = ease });
            RootScale.BeginAnimation(ScaleTransform.ScaleYProperty, new DoubleAnimation(0.985, 1.0, dur) { EasingFunction = ease });
            ShowSkinToast($"已切换：{preset.DisplayName} ({(int)Math.Round(op * 100)}%)");
        }
    }

    private void ShowSkinToast(string text)
    {
        _toastCts?.Cancel();
        var cts = new CancellationTokenSource();
        _toastCts = cts;

        SkinToastText.Text = text;
        SkinToastBadge.BeginAnimation(OpacityProperty, new DoubleAnimation(0.0, 1.0, TimeSpan.FromMilliseconds(160)));

        _ = Task.Run(async () =>
        {
            try
            {
                await Task.Delay(1800, cts.Token);
                if (cts.IsCancellationRequested) return;
                Dispatcher.Invoke(() =>
                    SkinToastBadge.BeginAnimation(OpacityProperty, new DoubleAnimation(1.0, 0.0, TimeSpan.FromMilliseconds(280))));
            }
            catch (OperationCanceledException)
            {
            }
        });
    }

    /// <summary>
    /// 切换显示或隐藏主搜索面板。
    /// </summary>
    public void ToggleVisibility()
    {
        if (IsVisible && !_isHiding)
        {
            HideWindow();
        }
        else
        {
            ShowAndFocus();
        }
    }

    /// <summary>
    /// 先发送 Esc 收起开始菜单与可能残留的 SearchHost，再弹出 WinSearchX 搜索面板并聚焦输入框。
    /// </summary>
    public async Task ShowAfterClosingStartMenuAsync()
    {
        if (IsVisible)
        {
            HideWindow(immediate: true);
        }

        Win32Interop.SendEscapeKey();
        await Task.Delay(65);
        if (Win32Interop.IsStartMenuOpen() || Win32Interop.IsSearchHostOpen())
        {
            Win32Interop.SendEscapeKey();
            await Task.Delay(65);
        }
        ShowAndFocus(fromStartMenu: true);
    }

    /// <summary>
    /// 按当前用户配置定位并弹出搜索面板，同时聚焦输入框并播放明显 Fluent 分层动效。
    /// </summary>
    public void ShowAndFocus(bool fromStartMenu = false)
    {
        _hideAnimCts?.Cancel();
        _isHiding = false;
        _openedFromStartMenu = fromStartMenu;
        _lastPreviewItemId = null;

        ApplySkin(_config.Current.Skin, _config.Current.BackgroundOpacity, animate: false);
        UpdateStartMenuEntryIndicator(fromStartMenu);
        PositionWindow(fromStartMenu);
        UpdateEngineBadge();

        // 清除可能残留的动画属性锁，准备新一轮入场
        ClearAllTransformAnimations();
        RootCard.Opacity = 0;

        _lastShownUtc = DateTime.UtcNow;
        Show();
        Win32Interop.ForceForegroundWindow(this);
        Activate();

        PlayShowAnimation(fromStartMenu);

        SearchBox.Focus();
        SearchBox.SelectAll();

        // 触发一次刷新（空搜索时呈现推荐首页）
        _ = RunSearchAsync(SearchBox.Text);
    }

    public void HideWindow(bool immediate = false)
    {
        _searchCts?.Cancel();

        // 防止退场动画进行中因 Deactivated 再次进入把正在倒计时的隐藏任务取消，造成主窗体残留透明边框
        if (!immediate && _isHiding) return;

        _hideAnimCts?.Cancel();
        StopSmoothScroll();

        if (!IsVisible)
        {
            _isHiding = false;
            return;
        }

        if (immediate)
        {
            _isHiding = false;
            ClearAllTransformAnimations();
            BeginAnimation(TopProperty, null);
            Hide();
            return;
        }

        if (_isHiding) return;
        _isHiding = true;

        var cts = new CancellationTokenSource();
        _hideAnimCts = cts;

        var dur = TimeSpan.FromMilliseconds(150);
        var ease = new CubicEase { EasingMode = EasingMode.EaseIn };

        RootCard.BeginAnimation(OpacityProperty, new DoubleAnimation(RootCard.Opacity, 0.0, dur));
        RootTranslate.BeginAnimation(TranslateTransform.YProperty, new DoubleAnimation(RootTranslate.Y, 24.0, dur) { EasingFunction = ease });
        RootScale.BeginAnimation(ScaleTransform.ScaleXProperty, new DoubleAnimation(RootScale.ScaleX, 0.95, dur) { EasingFunction = ease });
        RootScale.BeginAnimation(ScaleTransform.ScaleYProperty, new DoubleAnimation(RootScale.ScaleY, 0.95, dur) { EasingFunction = ease });

        _ = FinishHideAfterAnimationAsync(cts.Token);
    }

    private async Task FinishHideAfterAnimationAsync(CancellationToken ct)
    {
        try
        {
            await Task.Delay(155, ct);
            if (ct.IsCancellationRequested) return;
            _isHiding = false;
            Hide();
            ClearAllTransformAnimations();
            BeginAnimation(TopProperty, null);
        }
        catch (OperationCanceledException)
        {
        }
    }

    private void ClearAllTransformAnimations()
    {
        RootCard.BeginAnimation(OpacityProperty, null);
        RootTranslate.BeginAnimation(TranslateTransform.YProperty, null);
        RootScale.BeginAnimation(ScaleTransform.ScaleXProperty, null);
        RootScale.BeginAnimation(ScaleTransform.ScaleYProperty, null);
        RootCard.Opacity = 1.0;
        RootTranslate.Y = 0;
        RootScale.ScaleX = 1.0;
        RootScale.ScaleY = 1.0;

        SearchBoxBorder.BeginAnimation(OpacityProperty, null);
        SearchBarTranslate.BeginAnimation(TranslateTransform.YProperty, null);
        SearchBoxBorder.Opacity = 1.0;
        SearchBarTranslate.Y = 0;

        FilterRowContainer.BeginAnimation(OpacityProperty, null);
        FilterRowTranslate.BeginAnimation(TranslateTransform.YProperty, null);
        FilterRowContainer.Opacity = 1.0;
        FilterRowTranslate.Y = 0;

        ResultsList.BeginAnimation(OpacityProperty, null);
        ResultsListTranslate.BeginAnimation(TranslateTransform.YProperty, null);
        ResultsList.Opacity = 1.0;
        ResultsListTranslate.Y = 0;

        PreviewCardBorder.BeginAnimation(OpacityProperty, null);
        PreviewCardTranslate.BeginAnimation(TranslateTransform.XProperty, null);
        PreviewCardBorder.Opacity = 1.0;
        PreviewCardTranslate.X = 0;

        PointerGlow.BeginAnimation(OpacityProperty, null);
        PointerGlow.Opacity = 0.0;

        PreviewIconScale.BeginAnimation(ScaleTransform.ScaleXProperty, null);
        PreviewIconScale.BeginAnimation(ScaleTransform.ScaleYProperty, null);
        PreviewIconTranslate.BeginAnimation(TranslateTransform.YProperty, null);
        PreviewIconScale.ScaleX = 1.0;
        PreviewIconScale.ScaleY = 1.0;
        PreviewIconTranslate.Y = 0;
    }

    private void PlayShowAnimation(bool fromStartMenu)
    {
        double targetTop = _targetTopDip;
        double startTop = targetTop + (fromStartMenu ? 20.0 : 38.0);
        var slideEase = new ExponentialEase { Exponent = 5.0, EasingMode = EasingMode.EaseOut };
        var topAnim = new DoubleAnimation(startTop, targetTop, TimeSpan.FromMilliseconds(300))
        {
            EasingFunction = slideEase
        };
        topAnim.Completed += (_, _) =>
        {
            if (!_isHiding)
            {
                BeginAnimation(TopProperty, null);
                Top = targetTop;
            }
        };
        BeginAnimation(TopProperty, topAnim);

        var scaleEase = new BackEase { EasingMode = EasingMode.EaseOut, Amplitude = 0.22 };
        double startScale = fromStartMenu ? 0.96 : 0.93;
        var rootDur = TimeSpan.FromMilliseconds(300);

        RootCard.BeginAnimation(OpacityProperty, new DoubleAnimation(0.0, 1.0, TimeSpan.FromMilliseconds(220)));
        RootScale.BeginAnimation(ScaleTransform.ScaleXProperty, new DoubleAnimation(startScale, 1.0, rootDur) { EasingFunction = scaleEase });
        RootScale.BeginAnimation(ScaleTransform.ScaleYProperty, new DoubleAnimation(startScale, 1.0, rootDur) { EasingFunction = scaleEase });

        // 级联分层错峰浮现
        var cascadeEase = new CubicEase { EasingMode = EasingMode.EaseOut };

        SearchBoxBorder.Opacity = 0;
        SearchBoxBorder.BeginAnimation(OpacityProperty, new DoubleAnimation(0.0, 1.0, TimeSpan.FromMilliseconds(210)));
        SearchBarTranslate.BeginAnimation(TranslateTransform.YProperty, new DoubleAnimation(-10.0, 0.0, TimeSpan.FromMilliseconds(240)) { EasingFunction = cascadeEase });

        FilterRowContainer.Opacity = 0;
        FilterRowContainer.BeginAnimation(OpacityProperty, new DoubleAnimation(0.0, 1.0, TimeSpan.FromMilliseconds(220)) { BeginTime = TimeSpan.FromMilliseconds(40) });
        FilterRowTranslate.BeginAnimation(TranslateTransform.YProperty, new DoubleAnimation(14.0, 0.0, TimeSpan.FromMilliseconds(250))
        {
            BeginTime = TimeSpan.FromMilliseconds(40),
            EasingFunction = cascadeEase
        });

        ResultsList.Opacity = 0;
        ResultsList.BeginAnimation(OpacityProperty, new DoubleAnimation(0.0, 1.0, TimeSpan.FromMilliseconds(240)) { BeginTime = TimeSpan.FromMilliseconds(60) });
        ResultsListTranslate.BeginAnimation(TranslateTransform.YProperty, new DoubleAnimation(22.0, 0.0, TimeSpan.FromMilliseconds(270))
        {
            BeginTime = TimeSpan.FromMilliseconds(60),
            EasingFunction = cascadeEase
        });

        PreviewCardBorder.Opacity = 0;
        PreviewCardBorder.BeginAnimation(OpacityProperty, new DoubleAnimation(0.0, 1.0, TimeSpan.FromMilliseconds(250)) { BeginTime = TimeSpan.FromMilliseconds(80) });
        PreviewCardTranslate.BeginAnimation(TranslateTransform.XProperty, new DoubleAnimation(22.0, 0.0, TimeSpan.FromMilliseconds(280))
        {
            BeginTime = TimeSpan.FromMilliseconds(80),
            EasingFunction = cascadeEase
        });
    }

    private void UpdateStartMenuEntryIndicator(bool fromStartMenu)
    {
        if (fromStartMenu)
        {
            BackToStartGlyph.Text = "\uE72B"; // 返回箭头 ←
            BackToStartGlyph.Foreground = new SolidColorBrush(Color.FromRgb(0x4C, 0xC2, 0xFF));
            BackToStartButton.ToolTip = "返回开始菜单 (Alt + ←)";
            StatusFooterText.Text = "← / Alt+← 返回开始菜单  ·  ↑↓ 选择  ·  Enter 打开  ·  右键 更多  ·  Esc 关闭";
        }
        else
        {
            BackToStartGlyph.Text = "\uE80A"; // 开始网格图标
            BackToStartGlyph.Foreground = new SolidColorBrush(Color.FromRgb(0xB8, 0xC2, 0xD0));
            BackToStartButton.ToolTip = "打开开始菜单 (Alt + ←)";
            StatusFooterText.Text = "↑↓ 选择  ·  Enter 打开  ·  右键 更多操作  ·  Tab 切分类  ·  Esc 关闭";
        }
    }

    /// <summary>
    /// 丝滑退场并重新唤起 Windows 11 开始菜单，实现与原开始菜单的无缝往返。
    /// </summary>
    private async Task ReturnToStartMenuAsync()
    {
        HideWindow();
        await Task.Delay(155);
        Win32Interop.SendWinKey();
    }

    private void PositionWindow(bool fromStartMenu)
    {
        BeginAnimation(TopProperty, null);

        var cursor = System.Windows.Forms.Control.MousePosition;
        var screen = System.Windows.Forms.Screen.FromPoint(cursor);
        var wa = screen.WorkingArea;

        double dpiScale = 1.0;
        var src = PresentationSource.FromVisual(this);
        if (src?.CompositionTarget != null)
        {
            dpiScale = src.CompositionTarget.TransformToDevice.M11;
        }
        else
        {
            dpiScale = Win32Interop.GetWindowDpiScale(Handle);
        }
        if (dpiScale <= 0) dpiScale = 1.0;

        double workLeft = wa.Left / dpiScale;
        double workTop = wa.Top / dpiScale;
        double workWidth = wa.Width / dpiScale;
        double workHeight = wa.Height / dpiScale;

        var cfg = _config.Current;
        string mode = string.IsNullOrWhiteSpace(cfg.PanelAlignment) ? "Auto" : cfg.PanelAlignment;
        if (string.Equals(mode, "Auto", StringComparison.OrdinalIgnoreCase) && !cfg.DockToTaskbar)
        {
            mode = "ScreenCenter";
        }

        bool isDocked = !string.Equals(mode, "ScreenCenter", StringComparison.OrdinalIgnoreCase);

        // 1. 自适应开始菜单高度与宽度
        double targetWidth = 780.0;
        double targetHeight = 560.0;
        bool hasStartRect = Win32Interop.TryGetLastStartSearchRect(out int srLeft, out int srTop, out int srRight, out _);

        if (isDocked && cfg.AutoAdaptStartMenuSize)
        {
            if (hasStartRect && srTop > 0 && srRight > srLeft)
            {
                double startTopDip = (srTop / dpiScale) - 28.0;
                double idealBottom = workTop + workHeight - 10.0;
                double rawHeight = idealBottom - startTopDip;
                targetHeight = Math.Clamp(rawHeight, 580.0, Math.Min(900.0, workHeight - 36.0));

                double rawWidth = ((srRight - srLeft) / dpiScale) + 112.0;
                targetWidth = Math.Clamp(rawWidth, 780.0, Math.Min(880.0, workWidth - 24.0));
            }
            else
            {
                targetHeight = Math.Clamp(workHeight * 0.78, 580.0, Math.Min(880.0, workHeight - 36.0));
                targetWidth = Math.Clamp(workWidth * 0.42, 780.0, Math.Min(860.0, workWidth - 24.0));
            }
        }
        else
        {
            targetWidth = 780.0;
            targetHeight = Math.Clamp(workHeight * 0.56, 540.0, 660.0);
        }

        Width = targetWidth;
        Height = targetHeight;

        // 2. 计算贴合坐标与动画原点
        double targetLeft;
        double targetTop;

        if (!isDocked)
        {
            targetLeft = workLeft + (workWidth - Width) / 2.0;
            targetTop = workTop + Math.Max(24, (workHeight - Height) * 0.26);
            RootCard.RenderTransformOrigin = new Point(0.5, 0.5);
        }
        else if (string.Equals(mode, "Left", StringComparison.OrdinalIgnoreCase))
        {
            targetLeft = workLeft + 12;
            targetTop = Math.Max(workTop + 12, workTop + workHeight - Height - 10);
            RootCard.RenderTransformOrigin = new Point(0.25, 1.0);
        }
        else if (string.Equals(mode, "Center", StringComparison.OrdinalIgnoreCase))
        {
            targetLeft = workLeft + (workWidth - Width) / 2.0;
            targetTop = Math.Max(workTop + 12, workTop + workHeight - Height - 10);
            RootCard.RenderTransformOrigin = new Point(0.5, 1.0);
        }
        else
        {
            if (Win32Interop.IsTaskbarLeftAligned())
            {
                targetLeft = workLeft + 12;
                if (fromStartMenu && hasStartRect)
                {
                    double aligned = (srLeft / dpiScale) - 34;
                    if (aligned >= workLeft && aligned <= workLeft + Math.Min(160, workWidth * 0.25))
                    {
                        targetLeft = Math.Max(workLeft + 10, aligned);
                    }
                }
                RootCard.RenderTransformOrigin = new Point(0.25, 1.0);
            }
            else
            {
                targetLeft = workLeft + (workWidth - Width) / 2.0;
                RootCard.RenderTransformOrigin = new Point(0.5, 1.0);
            }
            targetTop = Math.Max(workTop + 12, workTop + workHeight - Height - 10);
        }

        Left = Math.Max(workLeft + 4, Math.Min(targetLeft, workLeft + Math.Max(4, workWidth - Width - 4)));
        _targetTopDip = Math.Max(workTop + 4, Math.Min(targetTop, workTop + Math.Max(4, workHeight - Height - 4)));
        Top = _targetTopDip;
    }

    private void UpdateEngineBadge()
    {
        if (_engine.IsEverythingReady)
        {
            EngineBadge.Background = new SolidColorBrush(Color.FromArgb(0x5A, 0x1D, 0x48, 0x2F));
            EngineBadgeDot.Fill = new SolidColorBrush(Color.FromRgb(0x6C, 0xCB, 0x5F));
            EngineBadgeText.Text = "Everything 已连接";
            EngineBadgeText.Foreground = new SolidColorBrush(Color.FromRgb(0x88, 0xEE, 0x7A));
        }
        else
        {
            EngineBadge.Background = new SolidColorBrush(Color.FromArgb(0x36, 0xFF, 0xFF, 0xFF));
            EngineBadgeDot.Fill = new SolidColorBrush(Color.FromRgb(0xB4, 0xBC, 0xC8));
            EngineBadgeText.Text = "原生目录索引";
            EngineBadgeText.Foreground = new SolidColorBrush(Color.FromRgb(0xCF, 0xD6, 0xE0));
        }
    }

    private void SearchBox_GotKeyboardFocus(object sender, KeyboardFocusChangedEventArgs e)
    {
        var dur = TimeSpan.FromMilliseconds(280);
        var ease = new BackEase { EasingMode = EasingMode.EaseOut, Amplitude = 0.25 };
        FocusAccentBar.BeginAnimation(OpacityProperty, new DoubleAnimation(1.0, TimeSpan.FromMilliseconds(160)));
        FocusAccentScale.BeginAnimation(ScaleTransform.ScaleXProperty, new DoubleAnimation(0.15, 1.0, dur) { EasingFunction = ease });
    }

    private void SearchBox_LostKeyboardFocus(object sender, KeyboardFocusChangedEventArgs e)
    {
        var dur = TimeSpan.FromMilliseconds(150);
        var ease = new CubicEase { EasingMode = EasingMode.EaseOut };
        FocusAccentBar.BeginAnimation(OpacityProperty, new DoubleAnimation(0.0, dur));
        FocusAccentScale.BeginAnimation(ScaleTransform.ScaleXProperty, new DoubleAnimation(FocusAccentScale.ScaleX, 0.0, dur) { EasingFunction = ease });
    }

    private void MainWindow_Deactivated(object? sender, EventArgs e)
    {
        // 打开右键菜单时不隐藏主窗口
        if (_isContextMenuOpen) return;

        // 避免刚弹出 180ms 内焦点切换引起的误关闭
        if ((DateTime.UtcNow - _lastShownUtc).TotalMilliseconds < 180) return;
        HideWindow();
    }

    private void SearchBox_TextChanged(object sender, TextChangedEventArgs e)
    {
        bool empty = string.IsNullOrEmpty(SearchBox.Text);
        PlaceholderText.Visibility = empty ? Visibility.Visible : Visibility.Collapsed;
        ClearButton.Visibility = empty ? Visibility.Collapsed : Visibility.Visible;
        _ = RunSearchAsync(SearchBox.Text);
    }

    private void FilterTab_Checked(object sender, RoutedEventArgs e)
    {
        if (_isInitializing) return;
        if (sender is RadioButton rb && Enum.TryParse<SearchCategory>(rb.Tag?.ToString(), out var cat))
        {
            _activeFilter = cat;
            _ = RunSearchAsync(SearchBox.Text);
            SearchBox.Focus();
        }
    }

    private async Task RunSearchAsync(string query)
    {
        _searchCts?.Cancel();
        var cts = new CancellationTokenSource();
        _searchCts = cts;

        try
        {
            // 对有输入内容执行极短防抖，空搜索立即渲染推荐列表
            if (!string.IsNullOrWhiteSpace(query))
            {
                await Task.Delay(55, cts.Token);
            }

            var results = await _engine.SearchAsync(query, _activeFilter, cts.Token);
            if (cts.IsCancellationRequested) return;

            SectionHeaderText.Text = string.IsNullOrWhiteSpace(query)
                ? $"常用推荐（已索引 {_engine.IndexedAppCount} 个应用）"
                : $"共找到 {results.Count} 项结果";

            ResultsList.ItemsSource = results;
            if ((DateTime.UtcNow - _lastShownUtc).TotalMilliseconds > 280)
            {
                ResultsList.BeginAnimation(OpacityProperty, new DoubleAnimation(0.7, 1.0, TimeSpan.FromMilliseconds(140)));
                ResultsListTranslate.BeginAnimation(TranslateTransform.YProperty, new DoubleAnimation(6.0, 0.0, TimeSpan.FromMilliseconds(160))
                {
                    EasingFunction = new CubicEase { EasingMode = EasingMode.EaseOut }
                });
            }

            if (results.Count > 0)
            {
                ResultsList.SelectedIndex = 0;
            }
            else
            {
                UpdatePreview(null);
            }

            _ = Dispatcher.BeginInvoke(() =>
            {
                var sv = GetResultsScrollViewer();
                if (sv != null)
                {
                    StopSmoothScroll();
                    sv.ScrollToTop();
                    _targetScrollOffset = 0;
                    UpdateScrollEdgeGlows(sv);
                }
            }, System.Windows.Threading.DispatcherPriority.Loaded);
        }
        catch (OperationCanceledException)
        {
            // 被后续输入取消属正常行为
        }
    }

    private void ResultsList_SelectionChanged(object sender, SelectionChangedEventArgs e)
    {
        UpdatePreview(ResultsList.SelectedItem as SearchResult);
    }

    private void UpdatePreview(SearchResult? item)
    {
        if (item == null)
        {
            _lastPreviewItemId = null;
            DetailScroll.Visibility = Visibility.Collapsed;
            EmptyPreviewHint.Visibility = Visibility.Visible;
            return;
        }

        bool itemChanged = !string.Equals(_lastPreviewItemId, item.Id, StringComparison.Ordinal);
        _lastPreviewItemId = item.Id;

        EmptyPreviewHint.Visibility = Visibility.Collapsed;
        DetailScroll.Visibility = Visibility.Visible;

        PreviewTitle.Text = item.Title;
        PreviewCategory.Text = item.CategoryLabel;

        if (item.Icon != null)
        {
            PreviewImage.Source = item.Icon;
            PreviewImage.Visibility = Visibility.Visible;
            PreviewGlyph.Visibility = Visibility.Collapsed;
        }
        else
        {
            PreviewImage.Source = null;
            PreviewImage.Visibility = Visibility.Collapsed;
            PreviewGlyph.Text = item.Glyph;
            PreviewGlyph.Visibility = Visibility.Visible;
        }

        SecondaryActionsList.ItemsSource = item.SecondaryActions.Where(a => a.ShowInPreview).ToList();
        DetailFieldsList.ItemsSource = item.DetailFields.Select(x => new DetailFieldItem(x.Key, x.Value)).ToList();

        if (itemChanged)
        {
            var slideDur = TimeSpan.FromMilliseconds(220);
            var ease = new CubicEase { EasingMode = EasingMode.EaseOut };
            DetailContentPanel.BeginAnimation(OpacityProperty, new DoubleAnimation(0.25, 1.0, slideDur));
            DetailTranslate.BeginAnimation(TranslateTransform.XProperty, new DoubleAnimation(22.0, 0.0, slideDur) { EasingFunction = ease });

            var popDur = TimeSpan.FromMilliseconds(280);
            var popEase = new BackEase { EasingMode = EasingMode.EaseOut, Amplitude = 0.4 };
            PreviewIconScale.BeginAnimation(ScaleTransform.ScaleXProperty, new DoubleAnimation(0.80, 1.0, popDur) { EasingFunction = popEase });
            PreviewIconScale.BeginAnimation(ScaleTransform.ScaleYProperty, new DoubleAnimation(0.80, 1.0, popDur) { EasingFunction = popEase });
        }
    }

    private void ResultsList_PreviewMouseRightButtonDown(object sender, MouseButtonEventArgs e)
    {
        if (e.OriginalSource is not DependencyObject dep) return;
        var container = FindVisualParent<ListBoxItem>(dep);
        if (container == null) return;

        container.IsSelected = true;
        if (container.DataContext is SearchResult item)
        {
            ShowResultContextMenu(item, container);
            e.Handled = true;
        }
    }

    private static T? FindVisualParent<T>(DependencyObject child) where T : DependencyObject
    {
        DependencyObject? cur = child;
        while (cur != null)
        {
            if (cur is T match) return match;
            cur = VisualTreeHelper.GetParent(cur);
        }
        return null;
    }

    private void ShowResultContextMenu(SearchResult item, UIElement? placementTarget)
    {
        var menu = new ContextMenu
        {
            Style = (Style)FindResource("FluentContextMenuStyle"),
            PlacementTarget = placementTarget ?? ResultsList
        };
        var itemStyle = (Style)FindResource("FluentMenuItemStyle");
        var sepStyle = (Style)FindResource("FluentMenuSeparatorStyle");
        var iconFont = new FontFamily("Segoe Fluent Icons, Segoe MDL2 Assets");

        // 1. 主操作项
        var primaryMi = new MenuItem
        {
            Header = "打开 / 执行",
            InputGestureText = "Enter",
            FontWeight = FontWeights.SemiBold,
            Style = itemStyle,
            Icon = new TextBlock
            {
                Text = "\uE8A7",
                FontFamily = iconFont,
                FontSize = 13,
                Foreground = new SolidColorBrush(Color.FromRgb(0x4C, 0xC2, 0xFF))
            }
        };
        primaryMi.Click += (_, _) => ExecuteSelected(secondary: false);
        menu.Items.Add(primaryMi);

        // 2. 全部次级操作项
        if (item.SecondaryActions.Count > 0)
        {
            menu.Items.Add(new Separator { Style = sepStyle });

            foreach (var act in item.SecondaryActions)
            {
                if (act.IsDanger && menu.Items.Count > 2)
                {
                    menu.Items.Add(new Separator { Style = sepStyle });
                }

                var fg = act.IsDanger
                    ? new SolidColorBrush(Color.FromRgb(0xFF, 0x7B, 0x72))
                    : new SolidColorBrush(Color.FromRgb(0xEE, 0xF1, 0xF6));
                var iconColor = act.IsDanger
                    ? new SolidColorBrush(Color.FromRgb(0xFF, 0x7B, 0x72))
                    : new SolidColorBrush(Color.FromRgb(0x9E, 0xC7, 0xE8));

                var mi = new MenuItem
                {
                    Header = act.Title,
                    InputGestureText = act.ShortcutHint,
                    Foreground = fg,
                    Style = itemStyle,
                    Icon = new TextBlock
                    {
                        Text = act.Glyph,
                        FontFamily = iconFont,
                        FontSize = 13,
                        Foreground = iconColor
                    }
                };
                var captured = act;
                mi.Click += (_, _) =>
                {
                    if (captured.Execute()) HideWindow();
                };
                menu.Items.Add(mi);
            }
        }

        _isContextMenuOpen = true;
        menu.Closed += (_, _) =>
        {
            _isContextMenuOpen = false;
            if (IsVisible) SearchBox.Focus();
        };
        menu.IsOpen = true;
    }

    private void MainWindow_PreviewKeyDown(object sender, KeyEventArgs e)
    {
        if ((Keyboard.Modifiers & ModifierKeys.Alt) != 0 &&
            (e.Key == Key.Left || (e.Key == Key.System && e.SystemKey == Key.Left)))
        {
            _ = ReturnToStartMenuAsync();
            e.Handled = true;
            return;
        }

        if (e.Key == Key.Escape)
        {
            HideWindow();
            e.Handled = true;
            return;
        }

        if (e.Key == Key.Tab)
        {
            CycleFilterTab();
            e.Handled = true;
            return;
        }

        if (e.Key == Key.Down)
        {
            MoveSelection(1);
            e.Handled = true;
            return;
        }

        if (e.Key == Key.Up)
        {
            MoveSelection(-1);
            e.Handled = true;
            return;
        }

        if (e.Key == Key.Enter)
        {
            bool ctrl = (Keyboard.Modifiers & ModifierKeys.Control) != 0;
            ExecuteSelected(ctrl);
            e.Handled = true;
            return;
        }

        if (e.Key == Key.Apps || (e.Key == Key.F10 && (Keyboard.Modifiers & ModifierKeys.Shift) != 0))
        {
            if (ResultsList.SelectedItem is SearchResult item)
            {
                var container = ResultsList.ItemContainerGenerator.ContainerFromItem(item) as UIElement;
                ShowResultContextMenu(item, container);
                e.Handled = true;
            }
        }
    }

    private void CycleFilterTab()
    {
        RadioButton[] tabs = { TabAll, TabApp, TabFile, TabSetting, TabCommand };
        int idx = Array.FindIndex(tabs, t => t.IsChecked == true);
        int next = (idx + 1) % tabs.Length;
        tabs[next].IsChecked = true;
    }

    private void MoveSelection(int delta)
    {
        int count = ResultsList.Items.Count;
        if (count == 0) return;

        int next = ResultsList.SelectedIndex + delta;
        if (next < 0) next = count - 1;
        else if (next >= count) next = 0;

        ResultsList.SelectedIndex = next;
        ResultsList.ScrollIntoView(ResultsList.SelectedItem);

        _ = Dispatcher.BeginInvoke(() =>
        {
            var sv = GetResultsScrollViewer();
            if (sv != null)
            {
                _targetScrollOffset = sv.VerticalOffset;
                UpdateScrollEdgeGlows(sv);
            }
        }, System.Windows.Threading.DispatcherPriority.Background);
    }

    private void ExecuteSelected(bool secondary)
    {
        if (ResultsList.SelectedItem is not SearchResult item) return;

        if (!string.IsNullOrWhiteSpace(SearchBox.Text))
        {
            _history.RecordQuery(SearchBox.Text);
        }

        bool shouldClose = true;
        if (secondary && item.SecondaryActions.Count > 0)
        {
            shouldClose = item.SecondaryActions[0].Execute();
        }
        else
        {
            shouldClose = item.PrimaryAction();
        }

        if (shouldClose) HideWindow();
    }

    private void ResultsList_MouseDoubleClick(object sender, MouseButtonEventArgs e)
    {
        ExecuteSelected(secondary: false);
    }

    private void PrimaryActionButton_Click(object sender, RoutedEventArgs e)
    {
        ExecuteSelected(secondary: false);
    }

    private void SecondaryAction_Click(object sender, RoutedEventArgs e)
    {
        if (sender is FrameworkElement fe && fe.Tag is SearchAction action)
        {
            if (action.Execute()) HideWindow();
        }
    }

    private void BackToStartButton_Click(object sender, RoutedEventArgs e)
    {
        _ = ReturnToStartMenuAsync();
    }

    private void SkinButton_Click(object sender, RoutedEventArgs e)
    {
        string next = SkinService.GetNextSkinId(_config.Current.Skin);
        var preset = SkinService.GetPreset(next);
        _config.Current.Skin = next;
        _config.Current.BackgroundOpacity = preset.DefaultOpacity;
        _config.Save();
        ApplySkin(next, preset.DefaultOpacity, animate: true);
        SearchBox.Focus();
    }

    private void ClearButton_Click(object sender, RoutedEventArgs e)
    {
        SearchBox.Clear();
        SearchBox.Focus();
    }

    private void SettingsButton_Click(object sender, RoutedEventArgs e)
    {
        HideWindow(immediate: true);
        _openSettingsAction();
    }

    private void RootCard_MouseEnter(object sender, MouseEventArgs e)
    {
        UpdatePointerGlowPosition(e);
        PointerGlow.BeginAnimation(OpacityProperty, new DoubleAnimation(1.0, TimeSpan.FromMilliseconds(200)));
    }

    private void RootCard_MouseLeave(object sender, MouseEventArgs e)
    {
        PointerGlow.BeginAnimation(OpacityProperty, new DoubleAnimation(0.0, TimeSpan.FromMilliseconds(240)));
    }

    private void RootCard_PreviewMouseMove(object sender, MouseEventArgs e)
    {
        UpdatePointerGlowPosition(e);
    }

    private void UpdatePointerGlowPosition(MouseEventArgs e)
    {
        Point pos = e.GetPosition(RootCard);
        PointerGlowTransform.X = pos.X - PointerGlow.Width / 2.0;
        PointerGlowTransform.Y = pos.Y - PointerGlow.Height / 2.0;
    }

    private void PreviewIconBorder_MouseEnter(object sender, MouseEventArgs e)
    {
        var dur = TimeSpan.FromMilliseconds(220);
        var ease = new BackEase { EasingMode = EasingMode.EaseOut, Amplitude = 0.35 };
        PreviewIconScale.BeginAnimation(ScaleTransform.ScaleXProperty, new DoubleAnimation(1.08, dur) { EasingFunction = ease });
        PreviewIconScale.BeginAnimation(ScaleTransform.ScaleYProperty, new DoubleAnimation(1.08, dur) { EasingFunction = ease });
        PreviewIconTranslate.BeginAnimation(TranslateTransform.YProperty, new DoubleAnimation(-3.0, dur) { EasingFunction = ease });
        PreviewIconBorder.BorderBrush = SkinPreset.CreateFrozenBrush("#884CC2FF");
    }

    private void PreviewIconBorder_MouseLeave(object sender, MouseEventArgs e)
    {
        var dur = TimeSpan.FromMilliseconds(180);
        var ease = new CubicEase { EasingMode = EasingMode.EaseOut };
        PreviewIconScale.BeginAnimation(ScaleTransform.ScaleXProperty, new DoubleAnimation(1.0, dur) { EasingFunction = ease });
        PreviewIconScale.BeginAnimation(ScaleTransform.ScaleYProperty, new DoubleAnimation(1.0, dur) { EasingFunction = ease });
        PreviewIconTranslate.BeginAnimation(TranslateTransform.YProperty, new DoubleAnimation(0.0, dur) { EasingFunction = ease });
        PreviewIconBorder.BorderBrush = SkinPreset.CreateFrozenBrush("#42FFFFFF");
    }

    private ScrollViewer? GetResultsScrollViewer()
    {
        _resultsScrollViewer ??= FindVisualChild<ScrollViewer>(ResultsList);
        return _resultsScrollViewer;
    }

    private static T? FindVisualChild<T>(DependencyObject? parent) where T : DependencyObject
    {
        if (parent == null) return null;
        int count = VisualTreeHelper.GetChildrenCount(parent);
        for (int i = 0; i < count; i++)
        {
            var child = VisualTreeHelper.GetChild(parent, i);
            if (child is T match) return match;
            var nested = FindVisualChild<T>(child);
            if (nested != null) return nested;
        }
        return null;
    }

    private void ResultsList_PreviewMouseWheel(object sender, MouseWheelEventArgs e)
    {
        var sv = GetResultsScrollViewer();
        if (sv == null) return;

        e.Handled = true;
        if (sv.ScrollableHeight <= 0.5)
        {
            TriggerBoundaryBounce(e.Delta > 0 ? 1 : -1);
            return;
        }

        if (!_isSmoothScrolling)
        {
            _targetScrollOffset = sv.VerticalOffset;
        }

        // 到顶继续上滚或到底继续下滚时触发果冻回弹特效
        if ((e.Delta > 0 && _targetScrollOffset <= 0.5) ||
            (e.Delta < 0 && _targetScrollOffset >= sv.ScrollableHeight - 0.5))
        {
            TriggerBoundaryBounce(e.Delta > 0 ? 1 : -1);
            UpdateScrollEdgeGlows(sv);
            return;
        }

        _targetScrollOffset = Math.Clamp(_targetScrollOffset - e.Delta * 0.9, 0.0, sv.ScrollableHeight);
        StartSmoothScroll();
    }

    private void TriggerBoundaryBounce(int direction)
    {
        double peak = direction > 0 ? 10.0 : -10.0;
        var anim = new DoubleAnimationUsingKeyFrames();
        anim.KeyFrames.Add(new EasingDoubleKeyFrame(
            peak,
            KeyTime.FromTimeSpan(TimeSpan.FromMilliseconds(95)),
            new CubicEase { EasingMode = EasingMode.EaseOut }));
        anim.KeyFrames.Add(new EasingDoubleKeyFrame(
            0.0,
            KeyTime.FromTimeSpan(TimeSpan.FromMilliseconds(260)),
            new BackEase { EasingMode = EasingMode.EaseOut, Amplitude = 0.45 }));
        ResultsListTranslate.BeginAnimation(TranslateTransform.YProperty, anim);
    }

    private void StartSmoothScroll()
    {
        if (_isSmoothScrolling) return;
        _isSmoothScrolling = true;
        CompositionTarget.Rendering += OnSmoothScrollRendering;
    }

    private void StopSmoothScroll()
    {
        if (!_isSmoothScrolling) return;
        _isSmoothScrolling = false;
        CompositionTarget.Rendering -= OnSmoothScrollRendering;
    }

    private void OnSmoothScrollRendering(object? sender, EventArgs e)
    {
        var sv = GetResultsScrollViewer();
        if (sv == null || !IsVisible)
        {
            StopSmoothScroll();
            return;
        }

        double cur = sv.VerticalOffset;
        double diff = _targetScrollOffset - cur;
        if (Math.Abs(diff) < 0.4)
        {
            sv.ScrollToVerticalOffset(_targetScrollOffset);
            UpdateScrollEdgeGlows(sv);
            StopSmoothScroll();
            return;
        }

        sv.ScrollToVerticalOffset(cur + diff * 0.22);
        UpdateScrollEdgeGlows(sv);
    }

    private void UpdateScrollEdgeGlows(ScrollViewer sv)
    {
        bool showTop = sv.VerticalOffset > 2.0;
        bool showBottom = sv.ScrollableHeight > 2.0 && sv.VerticalOffset < sv.ScrollableHeight - 2.0;

        if (showTop != _topGlowVisible)
        {
            _topGlowVisible = showTop;
            ScrollTopGlow.BeginAnimation(OpacityProperty, new DoubleAnimation(showTop ? 1.0 : 0.0, TimeSpan.FromMilliseconds(150)));
        }
        if (showBottom != _bottomGlowVisible)
        {
            _bottomGlowVisible = showBottom;
            ScrollBottomGlow.BeginAnimation(OpacityProperty, new DoubleAnimation(showBottom ? 1.0 : 0.0, TimeSpan.FromMilliseconds(150)));
        }
    }

    private void EngineBadge_Click(object sender, MouseButtonEventArgs e)
    {
        if (_engine.IsEverythingReady) return;
        if (EverythingIpc.TryStartEverythingBackground())
        {
            EngineBadgeText.Text = "正在连接 Everything...";
            Task.Delay(1200).ContinueWith(_ => Dispatcher.Invoke(UpdateEngineBadge));
        }
        else
        {
            System.Windows.MessageBox.Show(
                "当前未检测到桌面版 Everything IPC 窗口，正在使用原生常用目录索引。\n如果已安装 Everything，请确保以当前用户桌面托盘方式运行一次 Everything 即可自动对接全盘秒搜。",
                "Everything 状态提示",
                MessageBoxButton.OK,
                MessageBoxImage.Information);
        }
    }
}