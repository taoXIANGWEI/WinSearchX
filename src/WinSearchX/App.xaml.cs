using System.Drawing;
using System.IO;
using System.Windows;
using System.Windows.Interop;
using WinSearchX.Native;
using WinSearchX.Providers;
using WinSearchX.Services;
using WinSearchX.UI;
using Application = System.Windows.Application;
using NotifyIcon = System.Windows.Forms.NotifyIcon;
using ContextMenuStrip = System.Windows.Forms.ContextMenuStrip;
using MouseButtons = System.Windows.Forms.MouseButtons;

namespace WinSearchX;

/// <summary>
/// WinSearchX 应用生命周期管理：单实例控制、托盘驻留、Win+S 与全局热键注册。
/// </summary>
public partial class App : Application
{
    private const string SingleInstanceMutexName = "WinSearchX_SingleInstance_Mutex";
    private const string ToggleEventName = "WinSearchX_ToggleEvent";
    private const int HotkeyId = 0x5758; // 'WX'

    private Mutex? _instanceMutex;
    private EventWaitHandle? _toggleEvent;
    private CancellationTokenSource? _ipcWaitCts;

    private ConfigService? _config;
    private HistoryService? _history;
    private IconService? _icons;
    private AppSearchProvider? _appProvider;
    private SearchEngine? _engine;
    private MainWindow? _mainWindow;
    private SettingsWindow? _settingsWindow;
    private NotifyIcon? _trayIcon;
    private HwndSource? _hwndSource;
    private bool _hotkeyRegistered;

    protected override void OnStartup(StartupEventArgs e)
    {
        base.OnStartup(e);

        // 全局未捕获异常兜底，写入本地日志避免静默崩溃
        DispatcherUnhandledException += (_, args) =>
        {
            WriteCrashLog(args.Exception);
            args.Handled = true;
        };

        _instanceMutex = new Mutex(true, SingleInstanceMutexName, out bool createdNew);
        if (!createdNew)
        {
            // 已存在后台实例（例如用户再次点击任务栏固定图标）时，通知主实例切换弹出搜索面板
            try
            {
                using var evt = EventWaitHandle.OpenExisting(ToggleEventName);
                evt.Set();
            }
            catch
            {
            }
            Shutdown();
            return;
        }

        _toggleEvent = new EventWaitHandle(false, EventResetMode.AutoReset, ToggleEventName);
        StartSingleInstanceListener();

        _config = new ConfigService();
        _history = new HistoryService(_config);
        _icons = new IconService();

        _appProvider = new AppSearchProvider(_icons, _history);
        var fileProvider = new FileSearchProvider(_config, _icons, _history);
        var settingsProvider = new WindowsSettingsProvider(_history);
        var calcProvider = new CalculatorProvider();
        var cmdProvider = new SystemCommandProvider(OpenSettings, () => _appProvider.RefreshIndex(), ExitApplication);
        var webProvider = new WebSearchProvider(_config);

        _engine = new SearchEngine(
            _appProvider,
            fileProvider,
            settingsProvider,
            calcProvider,
            cmdProvider,
            webProvider,
            _history);

        _mainWindow = new MainWindow(_engine, _config, _history, OpenSettings);

        // 挂载 WM_HOTKEY 窗口消息钩子
        _hwndSource = HwndSource.FromHwnd(_mainWindow.Handle);
        _hwndSource?.AddHook(WndProc);

        InitializeTrayIcon();
        ApplyHotkeyAndHooks();

        // 后台预热已安装应用索引并启动新安装软件自动监听
        _engine.WarmUp();
        _engine.StartAutoWatch();
    }

    private void StartSingleInstanceListener()
    {
        _ipcWaitCts = new CancellationTokenSource();
        var ct = _ipcWaitCts.Token;
        Task.Run(() =>
        {
            WaitHandle[] handles = { _toggleEvent!, ct.WaitHandle };
            while (!ct.IsCancellationRequested)
            {
                int idx = WaitHandle.WaitAny(handles);
                if (idx == 0)
                {
                    Dispatcher.BeginInvoke(() => _mainWindow?.ToggleVisibility());
                }
                else
                {
                    break;
                }
            }
        }, ct);
    }

    private void InitializeTrayIcon()
    {
        Icon? appIcon = null;
        string icoPath = Path.Combine(AppContext.BaseDirectory, "Assets", "app.ico");
        if (File.Exists(icoPath))
        {
            appIcon = new Icon(icoPath);
        }
        else
        {
            string? exe = Environment.ProcessPath;
            if (!string.IsNullOrEmpty(exe) && File.Exists(exe))
            {
                appIcon = Icon.ExtractAssociatedIcon(exe);
            }
        }

        var menu = new ContextMenuStrip();
        menu.Items.Add("打开搜索 (Win+S / Alt+S)", null, (_, _) => _mainWindow?.ShowAndFocus());

        var takeoverItem = new System.Windows.Forms.ToolStripMenuItem("接管开始菜单搜索栏点击")
        {
            Checked = _config?.Current.AutoTakeoverSystemSearch ?? true,
            CheckOnClick = true
        };
        takeoverItem.CheckedChanged += (_, _) =>
        {
            if (_config == null) return;
            _config.Current.AutoTakeoverSystemSearch = takeoverItem.Checked;
            _config.Save();
            ApplyHotkeyAndHooks();
        };
        menu.Items.Add(takeoverItem);

        var taskbarTakeoverItem = new System.Windows.Forms.ToolStripMenuItem("接管任务栏搜索框点击")
        {
            Checked = _config?.Current.TakeoverTaskbarSearch ?? true,
            CheckOnClick = true
        };
        taskbarTakeoverItem.CheckedChanged += (_, _) =>
        {
            if (_config == null) return;
            _config.Current.TakeoverTaskbarSearch = taskbarTakeoverItem.Checked;
            _config.Save();
            ApplyHotkeyAndHooks();
        };
        menu.Items.Add(taskbarTakeoverItem);

        menu.Items.Add("刷新应用索引", null, (_, _) => Task.Run(() => _appProvider?.RefreshIndex()));
        menu.Items.Add("打开配置目录", null, (_, _) =>
        {
            if (_config == null) return;
            try
            {
                System.Diagnostics.Process.Start(new System.Diagnostics.ProcessStartInfo
                {
                    FileName = "explorer.exe",
                    Arguments = _config.ConfigDirectory,
                    UseShellExecute = true
                });
            }
            catch { }
        });
        menu.Items.Add("设置...", null, (_, _) => OpenSettings());
        menu.Items.Add("-");
        menu.Items.Add("退出 WinSearchX", null, (_, _) => ExitApplication());

        _trayIcon = new NotifyIcon
        {
            Icon = appIcon ?? SystemIcons.Application,
            Text = "WinSearchX 桌面搜索",
            Visible = true,
            ContextMenuStrip = menu
        };
        _trayIcon.MouseClick += (_, args) =>
        {
            if (args.Button == MouseButtons.Left)
            {
                _mainWindow?.ToggleVisibility();
            }
        };
    }

    private void ApplyHotkeyAndHooks()
    {
        if (_mainWindow == null || _config == null) return;

        // 重新注册备用全局热键
        if (_hotkeyRegistered)
        {
            Win32Interop.UnregisterHotKey(_mainWindow.Handle, HotkeyId);
            _hotkeyRegistered = false;
        }

        if (Win32Interop.TryParseHotkey(_config.Current.Hotkey, out uint mods, out uint vk))
        {
            _hotkeyRegistered = Win32Interop.RegisterHotKey(_mainWindow.Handle, HotkeyId, mods, vk);
        }

        // 重新安装或卸载 Win + S 低级钩子
        if (_config.Current.InterceptWinS)
        {
            Win32Interop.InstallWinSHook(() => _mainWindow?.ToggleVisibility());
        }
        else
        {
            Win32Interop.UninstallWinSHook();
        }

        // 重新安装或卸载开始菜单与任务栏原生搜索点击拦截
        Win32Interop.InstallSearchClickInterceptor(
            _config.Current.AutoTakeoverSystemSearch,
            () => _ = _mainWindow?.ShowAfterClosingStartMenuAsync(),
            _config.Current.TakeoverTaskbarSearch,
            () => _mainWindow?.ToggleVisibility());
        // 同步刷新主窗口皮肤材质与透明度
        _mainWindow?.ApplySkin(_config.Current.Skin, _config.Current.BackgroundOpacity, animate: false);
    }

    private IntPtr WndProc(IntPtr hwnd, int msg, IntPtr wParam, IntPtr lParam, ref bool handled)
    {
        if (msg == Win32Interop.WM_HOTKEY && wParam.ToInt32() == HotkeyId)
        {
            _mainWindow?.ToggleVisibility();
            handled = true;
        }
        return IntPtr.Zero;
    }

    private void OpenSettings()
    {
        if (_config == null) return;
        if (_settingsWindow != null && _settingsWindow.IsVisible)
        {
            _settingsWindow.Activate();
            return;
        }

        _settingsWindow = new SettingsWindow(
            _config,
            ApplyHotkeyAndHooks,
            () => _appProvider?.RefreshIndex(),
            (skinId, op) => _mainWindow?.ApplyLivePreviewSkin(skinId, op),
            (visible, owner) => _mainWindow?.SetLivePreviewVisible(visible, owner));
        _settingsWindow.Closed += (_, _) => _settingsWindow = null;
        _settingsWindow.Show();
    }

    private void ExitApplication()
    {
        Cleanup();
        Shutdown();
    }

    protected override void OnExit(ExitEventArgs e)
    {
        Cleanup();
        base.OnExit(e);
    }

    private void Cleanup()
    {
        Win32Interop.UninstallStartMenuSearchInterceptor();
        Win32Interop.UninstallWinSHook();
        if (_hotkeyRegistered && _mainWindow != null)
        {
            Win32Interop.UnregisterHotKey(_mainWindow.Handle, HotkeyId);
            _hotkeyRegistered = false;
        }
        _ipcWaitCts?.Cancel();
        _toggleEvent?.Dispose();
        _appProvider?.Dispose();
        _appProvider = null;
        if (_trayIcon != null)
        {
            _trayIcon.Visible = false;
            _trayIcon.Dispose();
            _trayIcon = null;
        }
        _instanceMutex?.Dispose();
        _instanceMutex = null;
    }

    private static void WriteCrashLog(Exception ex)
    {
        try
        {
            string dir = Path.Combine(
                Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData),
                "WinSearchX",
                "logs");
            Directory.CreateDirectory(dir);
            string file = Path.Combine(dir, $"error_{DateTime.Now:yyyyMMdd}.log");
            File.AppendAllText(file, $"[{DateTime.Now:HH:mm:ss}] {ex}\r\n\r\n");
        }
        catch
        {
        }
    }
}
