using System.IO;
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
using Button = System.Windows.Controls.Button;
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
/// WinSearchX 主搜索面板窗口（Win11 Fluent 2 深浅双色玻璃、启动台、滑动胶囊与富媒体预览）。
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
    private CancellationTokenSource? _previewCts;
    private SearchCategory _activeFilter = SearchCategory.All;
    private DateTime _lastShownUtc = DateTime.MinValue;
    private bool _isInitializing = true;
    private bool _isContextMenuOpen;
    private bool _openedFromStartMenu;
    private bool _isHiding;
    private bool _isLightTheme;
    private bool _isLivePreviewMode;
    private bool _forceResultsView;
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
        Loaded += (_, _) => UpdateTabPillPosition(GetActiveTab(), animate: false);
        SourceInitialized += (_, _) => ApplySkin(_config.Current.Skin, _config.Current.BackgroundOpacity, animate: false);
        _engine.AppIndexRefreshed += OnAppIndexRefreshed;

        _isInitializing = false;
    }

    private void OnAppIndexRefreshed()
    {
        _ = Dispatcher.BeginInvoke(() =>
        {
            if (!IsVisible || _isHiding) return;
            if (IsLaunchpadMode)
            {
                RefreshHomeLaunchpad();
            }
            else if (_activeFilter == SearchCategory.All || _activeFilter == SearchCategory.App)
            {
                _ = RunSearchAsync(SearchBox.Text);
            }
        });
    }

    public IntPtr Handle => new WindowInteropHelper(this).Handle;

    private bool IsLaunchpadMode =>
        !_forceResultsView &&
        _activeFilter == SearchCategory.All &&
        string.IsNullOrWhiteSpace(SearchBox.Text);

    /// <summary>
    /// 实时应用皮肤预设与背景不透明度（0.15 ~ 1.0），完整同步深浅双色语义画刷。
    /// </summary>
    public void ApplySkin(string? skinId, double? opacityOverride = null, bool animate = true)
    {
        var preset = SkinService.GetPreset(skinId);
        double op = Math.Clamp(opacityOverride ?? _config.Current.BackgroundOpacity, 0.15, 1.0);
        _isLightTheme = preset.IsLightTheme;

        foreach (var kv in preset.BuildThemeBrushes(op))
        {
            Resources[kv.Key] = kv.Value;
        }

        RootCard.Background = preset.CreateRootBrush(op);
        RootCard.BorderBrush = SkinPreset.CreateFrozenBrush(preset.RootBorderHex);
        GlassSheenBorder.Opacity = preset.GlassSheenOpacity;

        double boxMinAlpha = preset.IsLightTheme ? 0.62 : 0.24;
        double cardMinAlpha = preset.IsLightTheme ? 0.56 : 0.16;
        SearchBoxBorder.Background = SkinPreset.CreateSurfaceBrush(preset.SearchBoxRgbHex, op, factor: preset.IsLightTheme ? 0.96 : 1.05, minAlpha: boxMinAlpha);
        SearchBoxBorder.BorderBrush = SkinPreset.CreateFrozenBrush(preset.SearchBoxBorderHex);

        PreviewCardBorder.Background = SkinPreset.CreateSurfaceBrush(preset.PreviewCardRgbHex, op, factor: preset.IsLightTheme ? 0.92 : 0.85, minAlpha: cardMinAlpha);
        PreviewCardBorder.BorderBrush = SkinPreset.CreateFrozenBrush(preset.PreviewCardBorderHex);

        FocusAccentBar.Background = preset.CreateAccentGradientBrush();

        // 更新光标跟随光晕色调，适配深浅双色
        if (preset.IsLightTheme)
        {
            PointerGlowStop0.Color = Color.FromArgb(0x28, 0x00, 0x78, 0xD4);
            PointerGlowStop1.Color = Color.FromArgb(0x10, 0x38, 0xBD, 0xF8);
            PointerGlowStop2.Color = Color.FromArgb(0x00, 0x00, 0x78, 0xD4);
        }
        else
        {
            PointerGlowStop0.Color = Color.FromArgb(0x24, 0x4C, 0xC2, 0xFF);
            PointerGlowStop1.Color = Color.FromArgb(0x10, 0x70, 0xA8, 0xFF);
            PointerGlowStop2.Color = Color.FromArgb(0x00, 0x4C, 0xC2, 0xFF);
        }

        Win32Interop.ApplyWin11Backdrop(this, preset.Id, op, preset.DwmBorderBgr);
        SkinLabelFooter.Text = $"WinSearchX · {preset.DisplayName}";

        UpdateEngineBadge();
        UpdateStartMenuEntryIndicator(_openedFromStartMenu);

        if (animate && IsVisible)
        {
            var dur = TimeSpan.FromMilliseconds(220);
            var ease = new CubicEase { EasingMode = EasingMode.EaseOut };
            RootCard.BeginAnimation(OpacityProperty, new DoubleAnimation(0.76, 1.0, dur));
            RootScale.BeginAnimation(ScaleTransform.ScaleXProperty, new DoubleAnimation(0.985, 1.0, dur) { EasingFunction = ease });
            RootScale.BeginAnimation(ScaleTransform.ScaleYProperty, new DoubleAnimation(0.985, 1.0, dur) { EasingFunction = ease });
            ShowSkinToast($"已切换：{preset.DisplayName} ({(int)Math.Round(op * 100)}%)");
        }
    }

    /// <summary>
    /// 供设置窗口在拖动滑块或点击皮肤卡片时零弹窗实时预览主窗口效果。
    /// </summary>
    public void ApplyLivePreviewSkin(string? skinId, double opacity) =>
        ApplySkin(skinId, opacity, animate: false);

    /// <summary>
    /// 供设置窗口开关“联动预览主窗口”使用，开启时保持设置窗口焦点不自动隐藏。
    /// </summary>
    public void SetLivePreviewVisible(bool visible, Window? settingsOwner = null)
    {
        if (visible)
        {
            _isLivePreviewMode = true;
            _hideAnimCts?.Cancel();
            _isHiding = false;
            ClearAllTransformAnimations();
            PositionWindow(fromStartMenu: false);

            // 若设置窗口处于屏幕上，尽量让主窗口向右侧或下方避让，避免完全遮挡滑块区
            if (settingsOwner != null && settingsOwner.IsVisible)
            {
                var screen = System.Windows.Forms.Screen.FromPoint(System.Windows.Forms.Control.MousePosition);
                double dpi = Win32Interop.GetWindowDpiScale(Handle);
                if (dpi <= 0) dpi = 1.0;
                double waRight = (screen.WorkingArea.Right) / dpi;
                double waLeft = (screen.WorkingArea.Left) / dpi;
                double preferredLeft = settingsOwner.Left + settingsOwner.Width + 14;
                if (preferredLeft + Width <= waRight - 6)
                {
                    Left = preferredLeft;
                }
                else
                {
                    double leftSide = settingsOwner.Left - Width - 14;
                    if (leftSide >= waLeft + 6) Left = leftSide;
                }
            }

            if (!IsVisible)
            {
                Show();
                RootCard.Opacity = 1.0;
                _ = RunSearchAsync(SearchBox.Text);
                _ = Dispatcher.BeginInvoke(() => UpdateTabPillPosition(GetActiveTab(), animate: false),
                    System.Windows.Threading.DispatcherPriority.Loaded);
            }
        }
        else
        {
            _isLivePreviewMode = false;
            if (IsVisible)
            {
                HideWindow(immediate: true);
            }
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

    public void ShowAndFocus(bool fromStartMenu = false)
    {
        _hideAnimCts?.Cancel();
        _isHiding = false;
        _isLivePreviewMode = false;
        _forceResultsView = false;
        _openedFromStartMenu = fromStartMenu;
        _lastPreviewItemId = null;

        if (string.IsNullOrWhiteSpace(SearchBox.Text))
        {
            _activeFilter = SearchCategory.All;
            if (TabAll.IsChecked != true)
            {
                _isInitializing = true;
                TabAll.IsChecked = true;
                _isInitializing = false;
            }
        }

        ApplySkin(_config.Current.Skin, _config.Current.BackgroundOpacity, animate: false);
        PositionWindow(fromStartMenu);

        ClearAllTransformAnimations();
        RootCard.Opacity = 0;

        _lastShownUtc = DateTime.UtcNow;
        Show();
        Win32Interop.ForceForegroundWindow(this);
        Activate();

        PlayShowAnimation(fromStartMenu);

        SearchBox.Focus();
        SearchBox.SelectAll();

        _ = Dispatcher.BeginInvoke(() => UpdateTabPillPosition(GetActiveTab(), animate: false),
            System.Windows.Threading.DispatcherPriority.Loaded);

        _engine.RefreshAppsIfStale(TimeSpan.FromSeconds(45));
        _ = RunSearchAsync(SearchBox.Text);
    }

    public void HideWindow(bool immediate = false)
    {
        _searchCts?.Cancel();
        _previewCts?.Cancel();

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

        HomeLaunchpadView.BeginAnimation(OpacityProperty, null);
        LaunchpadTranslate.BeginAnimation(TranslateTransform.YProperty, null);
        HomeLaunchpadView.Opacity = 1.0;
        LaunchpadTranslate.Y = 0;

        SearchResultsView.BeginAnimation(OpacityProperty, null);
        SearchResultsView.Opacity = 1.0;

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

        HomeLaunchpadView.Opacity = 0;
        HomeLaunchpadView.BeginAnimation(OpacityProperty, new DoubleAnimation(0.0, 1.0, TimeSpan.FromMilliseconds(240)) { BeginTime = TimeSpan.FromMilliseconds(60) });
        LaunchpadTranslate.BeginAnimation(TranslateTransform.YProperty, new DoubleAnimation(18.0, 0.0, TimeSpan.FromMilliseconds(260))
        {
            BeginTime = TimeSpan.FromMilliseconds(60),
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
            BackToStartGlyph.Foreground = TryFindResource("WSX_AccentBrush") as Brush
                ?? new SolidColorBrush(Color.FromRgb(0x4C, 0xC2, 0xFF));
            BackToStartButton.ToolTip = "返回开始菜单 (Alt + ←)";
            KbdStartReturnGroup.Visibility = Visibility.Visible;
        }
        else
        {
            BackToStartGlyph.Text = "\uE80A"; // 开始网格图标
            BackToStartGlyph.Foreground = TryFindResource("WSX_SecondaryTextBrush") as Brush
                ?? new SolidColorBrush(Color.FromRgb(0xB8, 0xC2, 0xD0));
            BackToStartButton.ToolTip = "打开开始菜单 (Alt + ←)";
            KbdStartReturnGroup.Visibility = Visibility.Collapsed;
        }
    }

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

        double targetWidth = 800.0;
        double targetHeight = 580.0;
        bool hasStartRect = Win32Interop.TryGetLastStartSearchRect(out int srLeft, out int srTop, out int srRight, out _);

        if (isDocked && cfg.AutoAdaptStartMenuSize)
        {
            if (hasStartRect && srTop > 0 && srRight > srLeft)
            {
                double startTopDip = (srTop / dpiScale) - 28.0;
                double idealBottom = workTop + workHeight - 10.0;
                double rawHeight = idealBottom - startTopDip;
                targetHeight = Math.Clamp(rawHeight, 590.0, Math.Min(900.0, workHeight - 36.0));

                double rawWidth = ((srRight - srLeft) / dpiScale) + 124.0;
                targetWidth = Math.Clamp(rawWidth, 800.0, Math.Min(900.0, workWidth - 24.0));
            }
            else
            {
                targetHeight = Math.Clamp(workHeight * 0.78, 590.0, Math.Min(880.0, workHeight - 36.0));
                targetWidth = Math.Clamp(workWidth * 0.42, 800.0, Math.Min(880.0, workWidth - 24.0));
            }
        }
        else
        {
            targetWidth = 800.0;
            targetHeight = Math.Clamp(workHeight * 0.58, 560.0, 680.0);
        }

        Width = targetWidth;
        Height = targetHeight;

        double targetLeft;
        double targetTop;

        if (!isDocked)
        {
            targetLeft = workLeft + (workWidth - Width) / 2.0;
            targetTop = workTop + Math.Max(24, (workHeight - Height) * 0.25);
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
            EngineBadge.Background = SkinPreset.CreateFrozenBrush(_isLightTheme ? "#2016A34A" : "#5A1D482F");
            EngineBadgeDot.Fill = SkinPreset.CreateFrozenBrush(_isLightTheme ? "#16A34A" : "#6CCB5F");
            EngineBadgeText.Text = "Everything 已连接";
            EngineBadgeText.Foreground = SkinPreset.CreateFrozenBrush(_isLightTheme ? "#15803D" : "#88EE7A");
        }
        else
        {
            EngineBadge.Background = TryFindResource("WSX_SubtleFillBrush") as Brush
                ?? SkinPreset.CreateFrozenBrush("#36FFFFFF");
            EngineBadgeDot.Fill = TryFindResource("WSX_MutedTextBrush") as Brush
                ?? SkinPreset.CreateFrozenBrush("#B4BCC8");
            EngineBadgeText.Text = "原生目录索引";
            EngineBadgeText.Foreground = TryFindResource("WSX_SecondaryTextBrush") as Brush
                ?? SkinPreset.CreateFrozenBrush("#CFD6E0");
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
        if (_isContextMenuOpen || _isLivePreviewMode) return;
        if ((DateTime.UtcNow - _lastShownUtc).TotalMilliseconds < 180) return;
        HideWindow();
    }

    private void SearchBox_TextChanged(object sender, TextChangedEventArgs e)
    {
        _forceResultsView = false;
        bool empty = string.IsNullOrEmpty(SearchBox.Text);
        PlaceholderText.Visibility = empty ? Visibility.Visible : Visibility.Collapsed;
        ClearButton.Visibility = empty ? Visibility.Collapsed : Visibility.Visible;
        _ = RunSearchAsync(SearchBox.Text);
    }

    private RadioButton GetActiveTab()
    {
        RadioButton[] tabs = { TabAll, TabApp, TabFile, TabSetting, TabCommand };
        foreach (var t in tabs)
        {
            if (t.IsChecked == true) return t;
        }
        return TabAll;
    }

    private void FilterTab_Checked(object sender, RoutedEventArgs e)
    {
        if (_isInitializing) return;
        if (sender is RadioButton rb && Enum.TryParse<SearchCategory>(rb.Tag?.ToString(), out var cat))
        {
            _forceResultsView = false;
            _activeFilter = cat;
            UpdateTabPillPosition(rb, animate: IsVisible);
            _ = RunSearchAsync(SearchBox.Text);
            if (IsVisible && !_isLivePreviewMode) SearchBox.Focus();
        }
    }

    private void FilterTab_Click(object sender, RoutedEventArgs e)
    {
        // 允许在当前“全部”列表视图下点击“全部”回到首页启动台
        if (sender == TabAll && _forceResultsView && string.IsNullOrWhiteSpace(SearchBox.Text))
        {
            _forceResultsView = false;
            _ = RunSearchAsync(string.Empty);
        }
    }

    private void UpdateTabPillPosition(RadioButton tab, bool animate)
    {
        if (!tab.IsLoaded || tab.ActualWidth <= 0 || !TabHostGrid.IsLoaded)
        {
            _ = Dispatcher.BeginInvoke(() => UpdateTabPillPosition(tab, animate: false),
                System.Windows.Threading.DispatcherPriority.Loaded);
            return;
        }

        Point origin = tab.TransformToAncestor(TabHostGrid).Transform(new Point(0, 0));
        double targetX = origin.X;
        double targetW = tab.ActualWidth;

        if (!animate || !IsVisible)
        {
            TabPillIndicator.BeginAnimation(WidthProperty, null);
            TabPillTranslate.BeginAnimation(TranslateTransform.XProperty, null);
            TabPillIndicator.Width = targetW;
            TabPillTranslate.X = targetX;
            return;
        }

        var dur = TimeSpan.FromMilliseconds(220);
        var ease = new CubicEase { EasingMode = EasingMode.EaseOut };
        TabPillTranslate.BeginAnimation(TranslateTransform.XProperty, new DoubleAnimation(targetX, dur) { EasingFunction = ease });
        TabPillIndicator.BeginAnimation(WidthProperty, new DoubleAnimation(targetW, dur) { EasingFunction = ease });
    }

    private void RefreshHomeLaunchpad()
    {
        var popular = _engine.GetPopularApps(10);
        LaunchpadAppsGrid.ItemsSource = popular;
        LaunchpadAppCountText.Text = $"已索引 {_engine.IndexedAppCount} 个应用";

        var recents = _history.RecentQueries.Take(8).ToList();
        RecentQueriesWrap.ItemsSource = recents;
        RecentSection.Visibility = recents.Count > 0 ? Visibility.Visible : Visibility.Collapsed;

        LaunchpadToolsGrid.ItemsSource = _engine.GetQuickTools();
        SectionHeaderText.Text = $"启动台 · 已索引 {_engine.IndexedAppCount} 个应用";
    }

    private void SwitchToLaunchpadView()
    {
        RefreshHomeLaunchpad();

        if (HomeLaunchpadView.Visibility != Visibility.Visible)
        {
            SearchResultsView.Visibility = Visibility.Collapsed;
            HomeLaunchpadView.Opacity = 0;
            HomeLaunchpadView.Visibility = Visibility.Visible;
            HomeLaunchpadView.BeginAnimation(OpacityProperty, new DoubleAnimation(0.0, 1.0, TimeSpan.FromMilliseconds(160)));
            LaunchpadTranslate.BeginAnimation(TranslateTransform.YProperty, new DoubleAnimation(8.0, 0.0, TimeSpan.FromMilliseconds(180))
            {
                EasingFunction = new CubicEase { EasingMode = EasingMode.EaseOut }
            });
        }
        HomeLaunchpadView.ScrollToTop();
    }

    private void SwitchToResultsView()
    {
        if (SearchResultsView.Visibility != Visibility.Visible)
        {
            HomeLaunchpadView.Visibility = Visibility.Collapsed;
            SearchResultsView.Opacity = 0;
            SearchResultsView.Visibility = Visibility.Visible;
            SearchResultsView.BeginAnimation(OpacityProperty, new DoubleAnimation(0.0, 1.0, TimeSpan.FromMilliseconds(160)));
        }
    }

    private async Task RunSearchAsync(string query)
    {
        _searchCts?.Cancel();
        var cts = new CancellationTokenSource();
        _searchCts = cts;

        try
        {
            if (IsLaunchpadMode)
            {
                SwitchToLaunchpadView();
                return;
            }

            if (!string.IsNullOrWhiteSpace(query))
            {
                await Task.Delay(55, cts.Token);
            }

            var rawResults = await _engine.SearchAsync(query, _activeFilter, cts.Token);
            if (cts.IsCancellationRequested) return;

            var results = DecorateSearchResults(rawResults, query, _activeFilter);

            SwitchToResultsView();

            SectionHeaderText.Text = string.IsNullOrWhiteSpace(query)
                ? $"分类推荐（共 {results.Count} 项）"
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
        }
    }

    private static IReadOnlyList<SearchResult> DecorateSearchResults(
        IReadOnlyList<SearchResult> raw,
        string query,
        SearchCategory filter)
    {
        string trimmed = query?.Trim() ?? string.Empty;
        if (raw.Count == 0) return raw;

        foreach (var item in raw)
        {
            item.GroupHeader = null;
            item.HighlightQuery = string.IsNullOrEmpty(trimmed) ? null : trimmed;
        }

        // 仅在“全部”Tab 下有搜索词时进行语义分组（最佳匹配 + 按分类聚合）
        if (!string.IsNullOrEmpty(trimmed) && filter == SearchCategory.All)
        {
            var ordered = new List<SearchResult>(raw.Count);
            raw[0].GroupHeader = "最佳匹配";
            ordered.Add(raw[0]);

            if (raw.Count > 1)
            {
                var groups = raw
                    .Skip(1)
                    .GroupBy(r => r.Category)
                    .OrderBy(g => GetGroupDisplayOrder(g.Key))
                    .ThenByDescending(g => g.Max(x => x.Score));

                foreach (var group in groups)
                {
                    bool firstInGroup = true;
                    foreach (var item in group)
                    {
                        if (firstInGroup)
                        {
                            item.GroupHeader = GetGroupTitle(group.Key);
                            firstInGroup = false;
                        }
                        ordered.Add(item);
                    }
                }
            }
            return ordered;
        }

        if (filter != SearchCategory.All && raw.Count > 0)
        {
            raw[0].GroupHeader = GetGroupTitle(filter);
        }

        return raw;
    }

    private static string GetGroupTitle(SearchCategory category) => category switch
    {
        SearchCategory.App => "应用程序",
        SearchCategory.File => "文件与文件夹",
        SearchCategory.Setting => "系统设置与工具",
        SearchCategory.Calculator => "数学计算与色彩",
        SearchCategory.Command => "系统命令",
        SearchCategory.Web => "网页搜索",
        _ => "其他结果"
    };

    private static int GetGroupDisplayOrder(SearchCategory category) => category switch
    {
        SearchCategory.Calculator => 0,
        SearchCategory.App => 1,
        SearchCategory.Setting => 2,
        SearchCategory.Command => 3,
        SearchCategory.File => 4,
        SearchCategory.Web => 5,
        _ => 9
    };

    private void ResultsList_SelectionChanged(object sender, SelectionChangedEventArgs e)
    {
        UpdatePreview(ResultsList.SelectedItem as SearchResult);
    }

    private void UpdatePreview(SearchResult? item)
    {
        _previewCts?.Cancel();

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

        // 重置富媒体预览区域
        CalcHeroCard.Visibility = Visibility.Collapsed;
        ColorHeroCard.Visibility = Visibility.Collapsed;
        ImagePreviewCard.Visibility = Visibility.Collapsed;
        TextPreviewCard.Visibility = Visibility.Collapsed;
        PreviewMediaImage.Source = null;
        TextPreviewCode.Text = string.Empty;
        DefaultPreviewHeader.Visibility = Visibility.Visible;

        string? args = item.Arguments;
        if (!string.IsNullOrEmpty(args) && args.StartsWith("CALC|", StringComparison.Ordinal))
        {
            ApplyCalcHeroPreview(args);
        }
        else if (!string.IsNullOrEmpty(args) && args.StartsWith("COLOR|", StringComparison.Ordinal))
        {
            ApplyColorHeroPreview(args);
        }
        else
        {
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

            if (item.Category == SearchCategory.File && !string.IsNullOrWhiteSpace(item.TargetPath))
            {
                TriggerAsyncFileRichPreview(item);
            }
        }

        SecondaryActionsList.ItemsSource = item.SecondaryActions.Where(a => a.ShowInPreview).ToList();
        DetailFieldsList.ItemsSource = item.DetailFields.Select(x => new DetailFieldItem(x.Key, x.Value)).ToList();

        if (itemChanged)
        {
            var slideDur = TimeSpan.FromMilliseconds(220);
            var ease = new CubicEase { EasingMode = EasingMode.EaseOut };
            DetailContentPanel.BeginAnimation(OpacityProperty, new DoubleAnimation(0.25, 1.0, slideDur));
            DetailTranslate.BeginAnimation(TranslateTransform.XProperty, new DoubleAnimation(22.0, 0.0, slideDur) { EasingFunction = ease });

            if (DefaultPreviewHeader.Visibility == Visibility.Visible)
            {
                var popDur = TimeSpan.FromMilliseconds(280);
                var popEase = new BackEase { EasingMode = EasingMode.EaseOut, Amplitude = 0.4 };
                PreviewIconScale.BeginAnimation(ScaleTransform.ScaleXProperty, new DoubleAnimation(0.80, 1.0, popDur) { EasingFunction = popEase });
                PreviewIconScale.BeginAnimation(ScaleTransform.ScaleYProperty, new DoubleAnimation(0.80, 1.0, popDur) { EasingFunction = popEase });
            }
        }
    }

    private void ApplyCalcHeroPreview(string args)
    {
        // 格式: CALC|<expr>|<formatted>|<hexVal>|<binVal>
        string[] parts = args.Split('|');
        if (parts.Length < 4) return;

        DefaultPreviewHeader.Visibility = Visibility.Collapsed;
        CalcHeroCard.Visibility = Visibility.Visible;
        CalcHeroExpr.Text = parts[1];
        CalcHeroValue.Text = "= " + parts[2];
        CalcHexBadge.Text = "HEX: " + parts[3];

        string binVal = parts.Length > 4 ? parts[4] : "不适用";
        if (binVal != "不适用")
        {
            CalcBinBadge.Text = "BIN: " + binVal;
            CalcBinChip.Visibility = Visibility.Visible;
        }
        else
        {
            CalcBinChip.Visibility = Visibility.Collapsed;
        }
    }

    private void ApplyColorHeroPreview(string args)
    {
        // 格式: COLOR|<hex>|<rgb>|<hsl>|<isLight>|<a,r,g,b>
        string[] parts = args.Split('|');
        if (parts.Length < 6) return;

        DefaultPreviewHeader.Visibility = Visibility.Collapsed;
        ColorHeroCard.Visibility = Visibility.Visible;

        string hex = parts[1];
        string rgb = parts[2];
        string hsl = parts[3];
        bool isLightColor = parts[4] == "1";

        Color swatchColor = SkinPreset.ParseColor(hex);
        ColorHeroSwatch.Background = new SolidColorBrush(swatchColor);
        var textColor = isLightColor
            ? SkinPreset.CreateFrozenBrush("#111827")
            : SkinPreset.CreateFrozenBrush("#FFFFFF");
        ColorHeroSwatchHex.Text = hex;
        ColorHeroSwatchHex.Foreground = textColor;
        ColorHeroSwatchHint.Foreground = textColor;
        ColorHeroRgb.Text = rgb;
        ColorHeroHsl.Text = hsl;
    }

    private void TriggerAsyncFileRichPreview(SearchResult item)
    {
        string path = item.TargetPath!;
        string itemId = item.Id;

        var cts = new CancellationTokenSource();
        _previewCts = cts;
        var ct = cts.Token;

        if (RichPreviewService.IsImageFile(path))
        {
            _ = Task.Run(async () =>
            {
                var data = await RichPreviewService.LoadImagePreviewAsync(path, ct);
                if (data == null || ct.IsCancellationRequested) return;

                _ = Dispatcher.BeginInvoke(() =>
                {
                    if (ct.IsCancellationRequested || !string.Equals(_lastPreviewItemId, itemId, StringComparison.Ordinal))
                        return;

                    PreviewMediaImage.Source = data.Image;
                    ImagePreviewMeta.Text = $"{data.PixelWidth} × {data.PixelHeight} 像素 · {FormatFileSize(data.FileSizeBytes)}";
                    ImagePreviewCard.Opacity = 0;
                    ImagePreviewCard.Visibility = Visibility.Visible;
                    ImagePreviewCard.BeginAnimation(OpacityProperty, new DoubleAnimation(0.0, 1.0, TimeSpan.FromMilliseconds(180)));
                });
            }, ct);
        }
        else if (RichPreviewService.IsTextPreviewFile(path))
        {
            _ = Task.Run(async () =>
            {
                var data = await RichPreviewService.LoadTextPreviewAsync(path, ct);
                if (data == null || ct.IsCancellationRequested) return;

                _ = Dispatcher.BeginInvoke(() =>
                {
                    if (ct.IsCancellationRequested || !string.Equals(_lastPreviewItemId, itemId, StringComparison.Ordinal))
                        return;

                    TextPreviewLang.Text = data.ExtensionTag;
                    TextPreviewMeta.Text = data.Truncated
                        ? $"前 {data.ShownLines} 行预览 · {FormatFileSize(data.FileSizeBytes)}"
                        : $"{data.ShownLines} 行 · {FormatFileSize(data.FileSizeBytes)}";
                    TextPreviewCode.Text = data.Snippet;
                    TextPreviewCard.Opacity = 0;
                    TextPreviewCard.Visibility = Visibility.Visible;
                    TextPreviewCard.BeginAnimation(OpacityProperty, new DoubleAnimation(0.0, 1.0, TimeSpan.FromMilliseconds(180)));
                });
            }, ct);
        }
    }

    private static string FormatFileSize(long bytes)
    {
        if (bytes < 1024) return $"{bytes} B";
        if (bytes < 1024 * 1024) return $"{bytes / 1024.0:0.#} KB";
        return $"{bytes / (1024.0 * 1024.0):0.##} MB";
    }

    private void LaunchpadItem_Click(object sender, RoutedEventArgs e)
    {
        if (sender is FrameworkElement fe && fe.Tag is SearchResult item)
        {
            if (item.PrimaryAction()) HideWindow();
        }
    }

    private void LaunchpadItem_RightClick(object sender, MouseButtonEventArgs e)
    {
        if (sender is FrameworkElement fe && fe.Tag is SearchResult item)
        {
            ShowResultContextMenu(item, fe);
            e.Handled = true;
        }
    }

    private void RecentChip_Click(object sender, RoutedEventArgs e)
    {
        if (sender is FrameworkElement fe && fe.Tag is string q && !string.IsNullOrWhiteSpace(q))
        {
            SearchBox.Text = q;
            SearchBox.CaretIndex = q.Length;
            SearchBox.Focus();
        }
    }

    private void ClearHistoryButton_Click(object sender, RoutedEventArgs e)
    {
        _history.ClearRecentQueries();
        RefreshHomeLaunchpad();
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

        Brush primaryFg = TryFindResource("WSX_PrimaryTextBrush") as Brush
            ?? new SolidColorBrush(Color.FromRgb(0xEE, 0xF1, 0xF6));
        Brush accentFg = TryFindResource("WSX_AccentBrush") as Brush
            ?? new SolidColorBrush(Color.FromRgb(0x4C, 0xC2, 0xFF));
        Brush secondaryIconFg = _isLightTheme
            ? SkinPreset.CreateFrozenBrush("#0067C0")
            : SkinPreset.CreateFrozenBrush("#9EC7E8");
        Brush dangerFg = SkinPreset.CreateFrozenBrush(_isLightTheme ? "#D92D20" : "#FF7B72");

        var primaryMi = new MenuItem
        {
            Header = "打开 / 执行",
            InputGestureText = "Enter",
            FontWeight = FontWeights.SemiBold,
            Foreground = primaryFg,
            Style = itemStyle,
            Icon = new TextBlock
            {
                Text = "\uE8A7",
                FontFamily = iconFont,
                FontSize = 13,
                Foreground = accentFg
            }
        };
        primaryMi.Click += (_, _) =>
        {
            if (item.PrimaryAction()) HideWindow();
        };
        menu.Items.Add(primaryMi);

        if (item.SecondaryActions.Count > 0)
        {
            menu.Items.Add(new Separator { Style = sepStyle });

            foreach (var act in item.SecondaryActions)
            {
                if (act.IsDanger && menu.Items.Count > 2)
                {
                    menu.Items.Add(new Separator { Style = sepStyle });
                }

                var mi = new MenuItem
                {
                    Header = act.Title,
                    InputGestureText = act.ShortcutHint,
                    Foreground = act.IsDanger ? dangerFg : primaryFg,
                    Style = itemStyle,
                    Icon = new TextBlock
                    {
                        Text = act.Glyph,
                        FontFamily = iconFont,
                        FontSize = 13,
                        Foreground = act.IsDanger ? dangerFg : secondaryIconFg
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
            if (IsVisible && !_isLivePreviewMode) SearchBox.Focus();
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
            if (IsLaunchpadMode)
            {
                _forceResultsView = true;
                _ = RunSearchAsync(string.Empty);
                e.Handled = true;
                return;
            }
            MoveSelection(1);
            e.Handled = true;
            return;
        }

        if (e.Key == Key.Up)
        {
            if (!IsLaunchpadMode)
            {
                MoveSelection(-1);
                e.Handled = true;
            }
            return;
        }

        if (e.Key == Key.Enter)
        {
            if (IsLaunchpadMode)
            {
                _forceResultsView = true;
                _ = RunSearchAsync(string.Empty);
                e.Handled = true;
                return;
            }
            bool ctrl = (Keyboard.Modifiers & ModifierKeys.Control) != 0;
            ExecuteSelected(ctrl);
            e.Handled = true;
            return;
        }

        if (e.Key == Key.Apps || (e.Key == Key.F10 && (Keyboard.Modifiers & ModifierKeys.Shift) != 0))
        {
            if (ResultsList.SelectedItem is SearchResult item && SearchResultsView.Visibility == Visibility.Visible)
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
        if (!_isLivePreviewMode) SearchBox.Focus();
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
        PreviewIconBorder.BorderBrush = TryFindResource("WSX_HoverItemBorderBrush") as Brush
            ?? SkinPreset.CreateFrozenBrush("#884CC2FF");
    }

    private void PreviewIconBorder_MouseLeave(object sender, MouseEventArgs e)
    {
        var dur = TimeSpan.FromMilliseconds(180);
        var ease = new CubicEase { EasingMode = EasingMode.EaseOut };
        PreviewIconScale.BeginAnimation(ScaleTransform.ScaleXProperty, new DoubleAnimation(1.0, dur) { EasingFunction = ease });
        PreviewIconScale.BeginAnimation(ScaleTransform.ScaleYProperty, new DoubleAnimation(1.0, dur) { EasingFunction = ease });
        PreviewIconTranslate.BeginAnimation(TranslateTransform.YProperty, new DoubleAnimation(0.0, dur) { EasingFunction = ease });
        PreviewIconBorder.BorderBrush = TryFindResource("WSX_SubtleBorderBrush") as Brush
            ?? SkinPreset.CreateFrozenBrush("#42FFFFFF");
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
