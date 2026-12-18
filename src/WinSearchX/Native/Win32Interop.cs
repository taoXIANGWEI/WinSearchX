using System.Diagnostics;
using System.IO;
using System.Runtime.InteropServices;
using System.Windows;
using System.Windows.Interop;
using System.Windows.Media;
using System.Windows.Media.Imaging;

namespace WinSearchX.Native;

/// <summary>
/// Win32 原生 API 封装：DWM Win11 外观、全局热键、Win+S 键盘钩子、图标提取与窗口焦点控制。
/// </summary>
public static class Win32Interop
{
    public const int WM_HOTKEY = 0x0312;
    public const int WM_COPYDATA = 0x004A;
    public const int WM_KEYDOWN = 0x0100;
    public const int WM_KEYUP = 0x0101;
    public const int WM_SYSKEYDOWN = 0x0104;
    public const int WM_SYSKEYUP = 0x0105;

    public const uint MOD_ALT = 0x0001;
    public const uint MOD_CONTROL = 0x0002;
    public const uint MOD_SHIFT = 0x0004;
    public const uint MOD_WIN = 0x0008;
    public const uint MOD_NOREPEAT = 0x4000;

    private const int WH_KEYBOARD_LL = 13;
    private const int WH_MOUSE_LL = 14;
    private const int WM_LBUTTONDOWN = 0x0201;
    private const int WM_LBUTTONUP = 0x0202;
    private const uint EVENT_SYSTEM_FOREGROUND = 0x0003;
    private const uint EVENT_OBJECT_UNCLOAKED = 0x8018;
    private const int OBJID_WINDOW = 0;
    private const uint WINEVENT_OUTOFCONTEXT = 0x0000;
    private const uint WINEVENT_SKIPOWNPROCESS = 0x0002;
    private const uint PROCESS_QUERY_LIMITED_INFORMATION = 0x1000;
    private const int VK_LWIN = 0x5B;
    private const int VK_RWIN = 0x5C;
    private const int VK_S = 0x53;
    private const int VK_ESCAPE = 0x1B;
    private const int VK_CONTROL = 0x11;
    private const int VK_MENU = 0x12;
    private const int VK_SHIFT = 0x10;

    private const int DWMWA_CLOAKED = 14;
    private const int DWMWA_USE_IMMERSIVE_DARK_MODE = 20;
    private const int DWMWA_WINDOW_CORNER_PREFERENCE = 33;
    private const int DWMWA_BORDER_COLOR = 34;
    private const int DWMWA_CAPTION_COLOR = 35;
    private const int DWMWA_SYSTEMBACKDROP_TYPE = 38;
    private const int DWMWCP_ROUND = 2;
    private const int DWMSBT_NONE = 1;
    private const int DWMSBT_MAINWINDOW = 2;
    private const int DWMSBT_TRANSIENTWINDOW = 3;
    private const int WCA_ACCENT_POLICY = 19;
    private const int ACCENT_DISABLED = 0;
    private const int ACCENT_ENABLE_BLURBEHIND = 3;
    private const int ACCENT_ENABLE_ACRYLICBLURBEHIND = 4;

    private const uint SHGFI_ICON = 0x000000100;
    private const uint SHGFI_DISPLAYNAME = 0x000000200;
    private const uint SHGFI_LARGEICON = 0x000000000;
    private const uint SHGFI_USEFILEATTRIBUTES = 0x000000010;
    private const uint FILE_ATTRIBUTE_DIRECTORY = 0x00000010;
    private const uint FILE_ATTRIBUTE_NORMAL = 0x00000080;

    private const uint MSGFLT_ALLOW = 1;

    private delegate IntPtr LowLevelKeyboardProc(int nCode, IntPtr wParam, IntPtr lParam);
    private delegate IntPtr LowLevelMouseProc(int nCode, IntPtr wParam, IntPtr lParam);
    private delegate void WinEventDelegate(IntPtr hWinEventHook, uint eventType, IntPtr hwnd, int idObject, int idChild, uint dwEventThread, uint dwmsEventTime);

    private static LowLevelKeyboardProc? _hookProc;
    private static IntPtr _hookHandle = IntPtr.Zero;
    private static Action? _winSAction;
    private static bool _suppressNextSUp;

    private static WinEventDelegate? _winEventProc;
    private static IntPtr _winEventFgHook = IntPtr.Zero;
    private static IntPtr _winEventUncloakHook = IntPtr.Zero;
    private static LowLevelMouseProc? _mouseHookProc;
    private static IntPtr _mouseHookHandle = IntPtr.Zero;
    private static Action? _startSearchClickedAction;
    private static Action? _taskbarSearchClickedAction;
    private static bool _takeoverStartMenuSearch;
    private static bool _takeoverTaskbarSearch;
    private static IntPtr _startMenuHwnd = IntPtr.Zero;
    private static RECT _startSearchRect;
    private static bool _hasSearchRect;
    private static RECT[] _taskbarSearchRects = Array.Empty<RECT>();
    private static bool _suppressNextLButtonUp;
    private static readonly object _startRectLock = new();
    private static long _lastTakeoverTick;
    private static int _isRefiningRect;
    private static int _isRefreshingTaskbar;
    private static long _lastTaskbarRefreshTick;

    [StructLayout(LayoutKind.Sequential)]
    private struct POINT { public int X, Y; }

    [StructLayout(LayoutKind.Sequential)]
    private struct RECT { public int Left, Top, Right, Bottom; }

    [StructLayout(LayoutKind.Sequential)]
    private struct MSLLHOOKSTRUCT
    {
        public POINT pt;
        public uint mouseData;
        public uint flags;
        public uint time;
        public IntPtr dwExtraInfo;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct KBDLLHOOKSTRUCT
    {
        public uint vkCode;
        public uint scanCode;
        public uint flags;
        public uint time;
        public IntPtr dwExtraInfo;
    }

    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    private struct SHFILEINFO
    {
        public IntPtr hIcon;
        public int iIcon;
        public uint dwAttributes;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 260)]
        public string szDisplayName;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 80)]
        public string szTypeName;
    }

    [StructLayout(LayoutKind.Sequential)]
    public struct COPYDATASTRUCT
    {
        public IntPtr dwData;
        public int cbData;
        public IntPtr lpData;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct MOUSEINPUT
    {
        public int dx;
        public int dy;
        public uint mouseData;
        public uint dwFlags;
        public uint time;
        public IntPtr dwExtraInfo;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct KEYBDINPUT
    {
        public ushort wVk;
        public ushort wScan;
        public uint dwFlags;
        public uint time;
        public IntPtr dwExtraInfo;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct HARDWAREINPUT
    {
        public uint uMsg;
        public ushort wParamL;
        public ushort wParamH;
    }

    [StructLayout(LayoutKind.Explicit)]
    private struct INPUTUNION
    {
        [FieldOffset(0)] public MOUSEINPUT mi;
        [FieldOffset(0)] public KEYBDINPUT ki;
        [FieldOffset(0)] public HARDWAREINPUT hi;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct INPUT
    {
        public uint type;
        public INPUTUNION u;
    }

    [DllImport("dwmapi.dll")]
    private static extern int DwmSetWindowAttribute(IntPtr hwnd, int attr, ref int attrValue, int attrSize);

    [DllImport("dwmapi.dll")]
    private static extern int DwmGetWindowAttribute(IntPtr hwnd, int attr, out int attrValue, int attrSize);

    [DllImport("user32.dll", SetLastError = true)]
    public static extern bool RegisterHotKey(IntPtr hWnd, int id, uint fsModifiers, uint vk);

    [DllImport("user32.dll", SetLastError = true)]
    public static extern bool UnregisterHotKey(IntPtr hWnd, int id);

    [DllImport("user32.dll", SetLastError = true)]
    private static extern IntPtr SetWindowsHookEx(int idHook, LowLevelKeyboardProc lpfn, IntPtr hMod, uint dwThreadId);

    [DllImport("user32.dll", SetLastError = true)]
    private static extern IntPtr SetWindowsHookEx(int idHook, LowLevelMouseProc lpfn, IntPtr hMod, uint dwThreadId);

    [DllImport("user32.dll", SetLastError = true)]
    private static extern bool UnhookWindowsHookEx(IntPtr hhk);

    [DllImport("user32.dll", SetLastError = true)]
    private static extern IntPtr SetWinEventHook(uint eventMin, uint eventMax, IntPtr hmodWinEventProc, WinEventDelegate lpfnWinEventProc, uint idProcess, uint idThread, uint dwFlags);

    [DllImport("user32.dll", SetLastError = true)]
    private static extern bool UnhookWinEvent(IntPtr hWinEventHook);

    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern IntPtr OpenProcess(uint dwDesiredAccess, bool bInheritHandle, uint dwProcessId);

    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    private static extern bool QueryFullProcessImageName(IntPtr hProcess, int dwFlags, System.Text.StringBuilder lpExeName, ref int lpdwSize);

    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool CloseHandle(IntPtr hObject);

    [DllImport("user32.dll")]
    private static extern IntPtr CallNextHookEx(IntPtr hhk, int nCode, IntPtr wParam, IntPtr lParam);

    [DllImport("user32.dll")]
    private static extern short GetAsyncKeyState(int vKey);

    [DllImport("user32.dll", SetLastError = true)]
    private static extern uint SendInput(uint nInputs, INPUT[] pInputs, int cbSize);

    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    private static extern IntPtr GetModuleHandle(string? lpModuleName);

    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    private static extern IntPtr FindWindowEx(IntPtr hwndParent, IntPtr hwndChildAfter, string? lpszClass, string? lpszWindow);

    [DllImport("user32.dll")]
    private static extern bool IsWindow(IntPtr hWnd);

    [DllImport("user32.dll")]
    private static extern IntPtr GetForegroundWindow();

    [DllImport("user32.dll")]
    private static extern bool GetWindowRect(IntPtr hWnd, out RECT lpRect);

    [DllImport("user32.dll")]
    private static extern uint GetDpiForWindow(IntPtr hwnd);

    [DllImport("user32.dll")]
    private static extern uint GetWindowThreadProcessId(IntPtr hWnd, out uint lpdwProcessId);

    [DllImport("kernel32.dll")]
    private static extern uint GetCurrentThreadId();

    [DllImport("user32.dll")]
    private static extern bool AttachThreadInput(uint idAttach, uint idAttachTo, bool fAttach);

    [DllImport("user32.dll")]
    private static extern bool SetForegroundWindow(IntPtr hWnd);

    [DllImport("user32.dll")]
    private static extern bool BringWindowToTop(IntPtr hWnd);

    [DllImport("user32.dll")]
    private static extern bool ShowWindow(IntPtr hWnd, int nCmdShow);

    private const uint GA_ROOT = 2;

    [DllImport("user32.dll")]
    private static extern IntPtr WindowFromPoint(POINT point);

    [DllImport("user32.dll")]
    private static extern IntPtr GetAncestor(IntPtr hwnd, uint gaFlags);

    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    private static extern int GetClassName(IntPtr hWnd, System.Text.StringBuilder lpClassName, int nMaxCount);

    [DllImport("shell32.dll", CharSet = CharSet.Unicode)]
    private static extern IntPtr SHGetFileInfo(string pszPath, uint dwFileAttributes, ref SHFILEINFO psfi, uint cbFileInfo, uint uFlags);

    [DllImport("shell32.dll")]
    private static extern int SHGetKnownFolderPath(ref Guid rfid, uint dwFlags, IntPtr hToken, out IntPtr ppszPath);

    [DllImport("shell32.dll", CharSet = CharSet.Unicode)]
    private static extern int SHCreateItemFromParsingName(string pszPath, IntPtr pbc, ref Guid riid, out IShellItemImageFactory? ppv);

    [DllImport("gdi32.dll")]
    private static extern bool DeleteObject(IntPtr hObject);

    [StructLayout(LayoutKind.Sequential)]
    private struct SIZE_STRUCT { public int cx; public int cy; }

    [ComImport]
    [InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    [Guid("bcc18b79-ba16-442f-80c4-8a59c30c463b")]
    private interface IShellItemImageFactory
    {
        [PreserveSig]
        int GetImage([In] SIZE_STRUCT size, [In] int flags, out IntPtr phbm);
    }

    [DllImport("user32.dll", SetLastError = true)]
    private static extern bool DestroyIcon(IntPtr hIcon);

    [DllImport("user32.dll", SetLastError = true)]
    public static extern bool ChangeWindowMessageFilterEx(IntPtr hwnd, uint message, uint action, IntPtr pChangeFilterStruct);

    [DllImport("user32.dll")]
    public static extern bool LockWorkStation();

    [DllImport("shell32.dll", CharSet = CharSet.Unicode)]
    public static extern int SHEmptyRecycleBin(IntPtr hwnd, string? pszRootPath, uint dwFlags);

    [StructLayout(LayoutKind.Sequential)]
    private struct ACCENT_POLICY
    {
        public int AccentState;
        public int AccentFlags;
        public uint GradientColor;
        public int AnimationId;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct WINDOWCOMPOSITIONATTRIBDATA
    {
        public int Attribute;
        public IntPtr Data;
        public int SizeOfData;
    }

    [DllImport("user32.dll")]
    private static extern int SetWindowCompositionAttribute(IntPtr hwnd, ref WINDOWCOMPOSITIONATTRIBDATA data);

    private static void SetAccentPolicy(IntPtr hwnd, int accentState, uint gradientColor)
    {
        var accent = new ACCENT_POLICY
        {
            AccentState = accentState,
            AccentFlags = accentState == ACCENT_DISABLED ? 0 : 2,
            GradientColor = gradientColor,
            AnimationId = 0
        };
        int size = Marshal.SizeOf(accent);
        IntPtr ptr = Marshal.AllocHGlobal(size);
        try
        {
            Marshal.StructureToPtr(accent, ptr, false);
            var data = new WINDOWCOMPOSITIONATTRIBDATA
            {
                Attribute = WCA_ACCENT_POLICY,
                SizeOfData = size,
                Data = ptr
            };
            SetWindowCompositionAttribute(hwnd, ref data);
        }
        finally
        {
            Marshal.FreeHGlobal(ptr);
        }
    }

    /// <summary>
    /// 为 WPF 窗口应用 Windows 11 深色主题、系统圆角与细腻边框。
    /// </summary>
    public static void ApplyWin11WindowStyle(Window window, int borderColorBgr = 0x3D3D3D)
    {
        IntPtr hwnd = new WindowInteropHelper(window).Handle;
        if (hwnd == IntPtr.Zero) return;

        int dark = 1;
        DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, ref dark, sizeof(int));

        int corner = DWMWCP_ROUND;
        DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, ref corner, sizeof(int));

        int captionColor = 0x221D1B; // #1B1D22 深色标题栏融合背景
        DwmSetWindowAttribute(hwnd, DWMWA_CAPTION_COLOR, ref captionColor, sizeof(int));

        DwmSetWindowAttribute(hwnd, DWMWA_BORDER_COLOR, ref borderColorBgr, sizeof(int));
    }

    /// <summary>
    /// 检查当前 Windows 系统个性化设置中是否开启了“透明效果”（EnableTransparency == 1）。
    /// </summary>
    public static bool IsSystemTransparencyEnabled()
    {
        try
        {
            using var key = Microsoft.Win32.Registry.CurrentUser.OpenSubKey(
                @"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
                false);
            object? val = key?.GetValue("EnableTransparency");
            return val != null && Convert.ToInt32(val) == 1;
        }
        catch
        {
            return false;
        }
    }

    /// <summary>
    /// 为真透明窗口按系统透明效果开关叠加实时背景模糊（系统关闭透明效果时保持每像素 Alpha 真透明）。
    /// </summary>
    public static void ApplyWin11Backdrop(Window window, string? skinId, double opacity = 0.65, int borderColorBgr = 0x4E463E)
    {
        _ = borderColorBgr;
        IntPtr hwnd = new WindowInteropHelper(window).Handle;
        if (hwnd == IntPtr.Zero) return;

        var hwndSource = HwndSource.FromHwnd(hwnd);
        if (hwndSource?.CompositionTarget != null)
        {
            hwndSource.CompositionTarget.BackgroundColor = Colors.Transparent;
        }

        // 先清除旧的 Accent 策略
        SetAccentPolicy(hwnd, ACCENT_DISABLED, 0);

        string id = skinId ?? "Acrylic";
        bool blurSkin =
            string.Equals(id, "Acrylic", StringComparison.OrdinalIgnoreCase) ||
            string.Equals(id, "Mica", StringComparison.OrdinalIgnoreCase) ||
            string.Equals(id, "LiquidGlass", StringComparison.OrdinalIgnoreCase) ||
            string.Equals(id, "AuroraGlass", StringComparison.OrdinalIgnoreCase);

        if (blurSkin && opacity < 0.94 && IsSystemTransparencyEnabled())
        {
            SetAccentPolicy(hwnd, ACCENT_ENABLE_BLURBEHIND, 0);
        }
    }

    /// <summary>
    /// 允许较低或较高权限进程向指定窗口发送 WM_COPYDATA（用于 Everything IPC）。
    /// </summary>
    public static void AllowCopyDataMessage(IntPtr hwnd)
    {
        if (hwnd != IntPtr.Zero)
        {
            ChangeWindowMessageFilterEx(hwnd, WM_COPYDATA, MSGFLT_ALLOW, IntPtr.Zero);
        }
    }

    /// <summary>
    /// 安装低级键盘钩子，接管系统 Win + S 组合键（不修改或注入 explorer.exe）。
    /// </summary>
    public static bool InstallWinSHook(Action onWinSTriggered)
    {
        UninstallWinSHook();
        _winSAction = onWinSTriggered;
        _hookProc = KeyboardHookCallback;

        using Process curProc = Process.GetCurrentProcess();
        using ProcessModule? curMod = curProc.MainModule;
        IntPtr hMod = GetModuleHandle(curMod?.ModuleName);
        _hookHandle = SetWindowsHookEx(WH_KEYBOARD_LL, _hookProc, hMod, 0);
        return _hookHandle != IntPtr.Zero;
    }

    /// <summary>
    /// 卸载低级键盘钩子。
    /// </summary>
    public static void UninstallWinSHook()
    {
        if (_hookHandle != IntPtr.Zero)
        {
            UnhookWindowsHookEx(_hookHandle);
            _hookHandle = IntPtr.Zero;
        }
        _winSAction = null;
        _suppressNextSUp = false;
    }

    /// <summary>
    /// 兼容旧签名：仅安装开始菜单顶部搜索栏点击拦截。
    /// </summary>
    public static bool InstallStartMenuSearchInterceptor(Action onStartSearchClicked) =>
        InstallSearchClickInterceptor(true, onStartSearchClicked, false, null);

    /// <summary>
    /// 统一安装开始菜单搜索栏与任务栏原生搜索图标/搜索框点击拦截器（零注入、仅在精确命中所开启区域时拦截）。
    /// </summary>
    public static bool InstallSearchClickInterceptor(
        bool takeoverStartMenuSearch,
        Action? onStartSearchClicked,
        bool takeoverTaskbarSearch,
        Action? onTaskbarSearchClicked)
    {
        UninstallStartMenuSearchInterceptor();

        if (!takeoverStartMenuSearch && !takeoverTaskbarSearch)
        {
            return true;
        }

        _takeoverStartMenuSearch = takeoverStartMenuSearch;
        _takeoverTaskbarSearch = takeoverTaskbarSearch;
        _startSearchClickedAction = onStartSearchClicked;
        _taskbarSearchClickedAction = onTaskbarSearchClicked;

        if (_takeoverStartMenuSearch)
        {
            IntPtr initialSm = FindStartMenuCoreWindow();
            lock (_startRectLock)
            {
                _startMenuHwnd = initialSm;
            }
            if (initialSm != IntPtr.Zero && IsWindowUncloaked(initialSm))
            {
                TriggerRefineStartSearchRect(initialSm);
            }
        }

        if (_takeoverTaskbarSearch)
        {
            TriggerRefreshTaskbarSearchRects(force: true);
        }

        _winEventProc = StartMenuEventCallback;
        _winEventFgHook = SetWinEventHook(
            EVENT_SYSTEM_FOREGROUND,
            EVENT_SYSTEM_FOREGROUND,
            IntPtr.Zero,
            _winEventProc,
            0,
            0,
            WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS);

        if (_takeoverStartMenuSearch)
        {
            _winEventUncloakHook = SetWinEventHook(
                EVENT_OBJECT_UNCLOAKED,
                EVENT_OBJECT_UNCLOAKED,
                IntPtr.Zero,
                _winEventProc,
                0,
                0,
                WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS);
        }

        _mouseHookProc = MouseHookCallback;
        using Process curProc = Process.GetCurrentProcess();
        using ProcessModule? curMod = curProc.MainModule;
        IntPtr hMod = GetModuleHandle(curMod?.ModuleName);
        _mouseHookHandle = SetWindowsHookEx(WH_MOUSE_LL, _mouseHookProc, hMod, 0);

        return (_winEventFgHook != IntPtr.Zero || _winEventUncloakHook != IntPtr.Zero) && _mouseHookHandle != IntPtr.Zero;
    }

    /// <summary>
    /// 卸载开始菜单与任务栏搜索栏点击拦截器。
    /// </summary>
    public static void UninstallStartMenuSearchInterceptor()
    {
        if (_mouseHookHandle != IntPtr.Zero)
        {
            UnhookWindowsHookEx(_mouseHookHandle);
            _mouseHookHandle = IntPtr.Zero;
        }
        if (_winEventFgHook != IntPtr.Zero)
        {
            UnhookWinEvent(_winEventFgHook);
            _winEventFgHook = IntPtr.Zero;
        }
        if (_winEventUncloakHook != IntPtr.Zero)
        {
            UnhookWinEvent(_winEventUncloakHook);
            _winEventUncloakHook = IntPtr.Zero;
        }
        lock (_startRectLock)
        {
            _startMenuHwnd = IntPtr.Zero;
            _hasSearchRect = false;
            _taskbarSearchRects = Array.Empty<RECT>();
        }
        Volatile.Write(ref _isRefiningRect, 0);
        Volatile.Write(ref _isRefreshingTaskbar, 0);
        Volatile.Write(ref _lastTaskbarRefreshTick, 0);
        _takeoverStartMenuSearch = false;
        _takeoverTaskbarSearch = false;
        _mouseHookProc = null;
        _winEventProc = null;
        _startSearchClickedAction = null;
        _taskbarSearchClickedAction = null;
        _suppressNextLButtonUp = false;
    }

    /// <summary>
    /// 判断开始菜单主窗口当前是否处于可见（未 Cloak）状态。
    /// </summary>
    public static bool IsStartMenuOpen()
    {
        IntPtr smHwnd;
        lock (_startRectLock)
        {
            smHwnd = _startMenuHwnd;
        }
        if (smHwnd == IntPtr.Zero || !IsWindow(smHwnd))
        {
            smHwnd = FindStartMenuCoreWindow();
            if (smHwnd != IntPtr.Zero)
            {
                lock (_startRectLock)
                {
                    _startMenuHwnd = smHwnd;
                }
            }
        }
        return IsWindowUncloaked(smHwnd);
    }

    /// <summary>
    /// 判断系统旧搜索窗口（SearchHost.exe）当前是否处于可见（未 Cloak）状态。
    /// </summary>
    public static bool IsSearchHostOpen()
    {
        IntPtr cur = IntPtr.Zero;
        while (true)
        {
            cur = FindWindowEx(IntPtr.Zero, cur, "Windows.UI.Core.CoreWindow", null);
            if (cur == IntPtr.Zero) break;
            if (string.Equals(GetWindowProcessFileName(cur), "SearchHost.exe", StringComparison.OrdinalIgnoreCase))
            {
                return IsWindowUncloaked(cur);
            }
        }
        return false;
    }

    /// <summary>
    /// 获取窗口当前所在显示器的 DPI 缩放比例（96 DPI 对应 1.0）。
    /// </summary>
    public static double GetWindowDpiScale(IntPtr hwnd)
    {
        if (hwnd == IntPtr.Zero) return 1.0;
        uint dpi = GetDpiForWindow(hwnd);
        return dpi > 0 ? dpi / 96.0 : 1.0;
    }

    private static IntPtr FindStartMenuCoreWindow()
    {
        IntPtr cur = IntPtr.Zero;
        while (true)
        {
            cur = FindWindowEx(IntPtr.Zero, cur, "Windows.UI.Core.CoreWindow", null);
            if (cur == IntPtr.Zero) break;
            if (IsWindowOwnedByStartMenu(cur)) return cur;
        }
        return IntPtr.Zero;
    }

    private static bool IsWindowUncloaked(IntPtr hwnd) =>
        hwnd != IntPtr.Zero && DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, out int cloaked, sizeof(int)) == 0 && cloaked == 0;

    private static void StartMenuEventCallback(IntPtr hWinEventHook, uint eventType, IntPtr hwnd, int idObject, int idChild, uint dwEventThread, uint dwmsEventTime)
    {
        try
        {
            if (eventType == EVENT_OBJECT_UNCLOAKED)
            {
                if (!_takeoverStartMenuSearch || idObject != OBJID_WINDOW || hwnd == IntPtr.Zero) return;

                IntPtr cachedSm;
                lock (_startRectLock)
                {
                    cachedSm = _startMenuHwnd;
                }

                if (hwnd == cachedSm || IsStartMenuCoreWindow(hwnd))
                {
                    lock (_startRectLock)
                    {
                        _startMenuHwnd = hwnd;
                    }
                    TriggerRefineStartSearchRect(hwnd);
                }
                return;
            }

            if (eventType == EVENT_SYSTEM_FOREGROUND)
            {
                if (_takeoverTaskbarSearch)
                {
                    TriggerRefreshTaskbarSearchRects(force: false);
                }

                if (!_takeoverStartMenuSearch) return;

                string? procName = GetWindowProcessFileName(hwnd);
                if (!string.Equals(procName, "StartMenuExperienceHost.exe", StringComparison.OrdinalIgnoreCase) &&
                    !string.Equals(procName, "SearchHost.exe", StringComparison.OrdinalIgnoreCase) &&
                    !string.Equals(procName, "explorer.exe", StringComparison.OrdinalIgnoreCase))
                {
                    return;
                }

                IntPtr smHwnd;
                lock (_startRectLock)
                {
                    smHwnd = _startMenuHwnd;
                }

                if (smHwnd == IntPtr.Zero || !IsWindow(smHwnd))
                {
                    smHwnd = FindStartMenuCoreWindow();
                    if (smHwnd != IntPtr.Zero)
                    {
                        lock (_startRectLock)
                        {
                            _startMenuHwnd = smHwnd;
                        }
                    }
                }

                // 不强求此刻已经 Uncloaked，由后台序列重试覆盖开始菜单展开动画窗口期
                if (smHwnd != IntPtr.Zero)
                {
                    TriggerRefineStartSearchRect(smHwnd);
                }
            }
        }
        catch
        {
            // 回调内禁止抛异常
        }
    }

    private static void TriggerRefineStartSearchRect(IntPtr smHwnd)
    {
        if (smHwnd == IntPtr.Zero) return;
        if (Interlocked.CompareExchange(ref _isRefiningRect, 1, 0) != 0) return;

        _ = Task.Run(() =>
        {
            try
            {
                RefineStartSearchRectViaUia(smHwnd);
            }
            finally
            {
                Volatile.Write(ref _isRefiningRect, 0);
            }
        });
    }

    private static void RefineStartSearchRectViaUia(IntPtr hwnd)
    {
        bool hasPrev = false;
        RECT prevRect = default;

        for (int i = 0; i < 13; i++)
        {
            Thread.Sleep(60);
            if (!IsWindowUncloaked(hwnd))
            {
                if (hasPrev) return;
                continue;
            }

            if (TryReadStartSearchRect(hwnd, out RECT cur))
            {
                CommitStartSearchRect(hwnd, cur);

                // 连续两帧坐标差值 <= 2px 时，确认滑出动画已完全静止再结束轮询
                if (hasPrev &&
                    Math.Abs(cur.Top - prevRect.Top) <= 2 &&
                    Math.Abs(cur.Left - prevRect.Left) <= 2 &&
                    Math.Abs(cur.Right - prevRect.Right) <= 2)
                {
                    return;
                }

                prevRect = cur;
                hasPrev = true;
            }
        }
    }

    private static bool TryReadStartSearchRect(IntPtr hwnd, out RECT rect)
    {
        rect = default;
        try
        {
            var root = System.Windows.Automation.AutomationElement.FromHandle(hwnd);
            if (root == null) return false;

            var condId = new System.Windows.Automation.PropertyCondition(
                System.Windows.Automation.AutomationElement.AutomationIdProperty,
                "SearchBoxToggleButton");
            var target = root.FindFirst(System.Windows.Automation.TreeScope.Descendants, condId);

            if (target == null)
            {
                var walker = System.Windows.Automation.TreeWalker.ControlViewWalker;
                var queue = new Queue<System.Windows.Automation.AutomationElement>();
                queue.Enqueue(root);
                int visited = 0;
                while (queue.Count > 0 && visited < 60)
                {
                    var el = queue.Dequeue();
                    visited++;
                    string name = el.Current.Name ?? string.Empty;
                    if (name.Contains("搜索", StringComparison.OrdinalIgnoreCase) ||
                        name.Contains("Search", StringComparison.OrdinalIgnoreCase))
                    {
                        target = el;
                        break;
                    }
                    var child = walker.GetFirstChild(el);
                    while (child != null && visited + queue.Count < 80)
                    {
                        queue.Enqueue(child);
                        child = walker.GetNextSibling(child);
                    }
                }
            }

            if (target == null) return false;

            var br = target.Current.BoundingRectangle;
            if (!br.IsEmpty &&
                !double.IsInfinity(br.Left) && !double.IsInfinity(br.Top) &&
                !double.IsInfinity(br.Width) && !double.IsInfinity(br.Height) &&
                br.Width is >= 120 and <= 2400 &&
                br.Height is >= 20 and <= 140)
            {
                rect = new RECT
                {
                    Left = (int)Math.Round(br.Left),
                    Top = (int)Math.Round(br.Top) - 2,
                    Right = (int)Math.Round(br.Right),
                    Bottom = (int)Math.Round(br.Bottom) + 2
                };
                return true;
            }
        }
        catch
        {
            // 动画未完成时交由外层重试
        }
        return false;
    }

    private static void CommitStartSearchRect(IntPtr hwnd, RECT exact)
    {
        lock (_startRectLock)
        {
            if (_startMenuHwnd == hwnd)
            {
                _startSearchRect = exact;
                _hasSearchRect = true;
            }
        }
    }

    private static void TriggerRefreshTaskbarSearchRects(bool force)
    {
        if (!_takeoverTaskbarSearch) return;
        long now = Environment.TickCount64;
        if (!force && now - Volatile.Read(ref _lastTaskbarRefreshTick) < 3000) return;
        if (Interlocked.CompareExchange(ref _isRefreshingTaskbar, 1, 0) != 0) return;

        Volatile.Write(ref _lastTaskbarRefreshTick, now);
        _ = Task.Run(() =>
        {
            try
            {
                var rects = new List<RECT>();
                foreach (string cls in new[] { "Shell_TrayWnd", "Shell_SecondaryTrayWnd" })
                {
                    IntPtr tray = IntPtr.Zero;
                    while ((tray = FindWindowEx(IntPtr.Zero, tray, cls, null)) != IntPtr.Zero)
                    {
                        if (TryReadTaskbarSearchRect(tray, out RECT r))
                        {
                            rects.Add(r);
                        }
                    }
                }

                lock (_startRectLock)
                {
                    _taskbarSearchRects = rects.ToArray();
                }
            }
            catch
            {
            }
            finally
            {
                Volatile.Write(ref _isRefreshingTaskbar, 0);
            }
        });
    }

    private static bool TryReadTaskbarSearchRect(IntPtr trayHwnd, out RECT rect)
    {
        rect = default;
        try
        {
            var root = System.Windows.Automation.AutomationElement.FromHandle(trayHwnd);
            if (root == null) return false;

            System.Windows.Automation.AutomationElement? target = null;
            foreach (string autoId in new[] { "SearchButton", "SearchBox" })
            {
                target = root.FindFirst(
                    System.Windows.Automation.TreeScope.Descendants,
                    new System.Windows.Automation.PropertyCondition(
                        System.Windows.Automation.AutomationElement.AutomationIdProperty,
                        autoId));
                if (target != null) break;
            }

            if (target == null)
            {
                var condBtnOrEdit = new System.Windows.Automation.OrCondition(
                    new System.Windows.Automation.PropertyCondition(
                        System.Windows.Automation.AutomationElement.ControlTypeProperty,
                        System.Windows.Automation.ControlType.Button),
                    new System.Windows.Automation.PropertyCondition(
                        System.Windows.Automation.AutomationElement.ControlTypeProperty,
                        System.Windows.Automation.ControlType.Edit));

                var candidates = root.FindAll(System.Windows.Automation.TreeScope.Descendants, condBtnOrEdit);
                foreach (System.Windows.Automation.AutomationElement el in candidates)
                {
                    string aid = el.Current.AutomationId ?? string.Empty;
                    if (string.Equals(aid, "StartButton", StringComparison.OrdinalIgnoreCase) ||
                        aid.StartsWith("Appid:", StringComparison.OrdinalIgnoreCase))
                    {
                        continue;
                    }

                    string name = el.Current.Name ?? string.Empty;
                    if (string.Equals(name, "搜索", StringComparison.OrdinalIgnoreCase) ||
                        string.Equals(name, "Search", StringComparison.OrdinalIgnoreCase) ||
                        name.Contains("键入要搜索", StringComparison.OrdinalIgnoreCase) ||
                        name.Contains("Type here to search", StringComparison.OrdinalIgnoreCase))
                    {
                        target = el;
                        break;
                    }
                }
            }

            if (target == null) return false;

            var br = target.Current.BoundingRectangle;
            if (!br.IsEmpty &&
                !double.IsInfinity(br.Left) && !double.IsInfinity(br.Top) &&
                !double.IsInfinity(br.Width) && !double.IsInfinity(br.Height) &&
                br.Width is >= 24 and <= 520 &&
                br.Height is >= 20 and <= 90)
            {
                rect = new RECT
                {
                    Left = (int)Math.Round(br.Left),
                    Top = (int)Math.Round(br.Top),
                    Right = (int)Math.Round(br.Right),
                    Bottom = (int)Math.Round(br.Bottom)
                };
                return true;
            }
        }
        catch
        {
        }
        return false;
    }

    private static bool IsPointOnTaskbarWindow(POINT pt)
    {
        IntPtr under = WindowFromPoint(pt);
        if (under == IntPtr.Zero) return false;
        IntPtr top = GetAncestor(under, GA_ROOT);
        if (top == IntPtr.Zero) top = under;

        var sb = new System.Text.StringBuilder(64);
        if (GetClassName(top, sb, sb.Capacity) <= 0) return false;
        string cls = sb.ToString();
        return string.Equals(cls, "Shell_TrayWnd", StringComparison.Ordinal) ||
               string.Equals(cls, "Shell_SecondaryTrayWnd", StringComparison.Ordinal);
    }

    private static IntPtr MouseHookCallback(int nCode, IntPtr wParam, IntPtr lParam)
    {
        if (nCode >= 0)
        {
            int msg = wParam.ToInt32();
            if (msg == WM_LBUTTONDOWN)
            {
                var ms = Marshal.PtrToStructure<MSLLHOOKSTRUCT>(lParam);

                IntPtr smHwnd;
                RECT rect;
                bool active;
                RECT[] tbRects;
                lock (_startRectLock)
                {
                    smHwnd = _startMenuHwnd;
                    rect = _startSearchRect;
                    active = _hasSearchRect;
                    tbRects = _taskbarSearchRects;
                }

                // 1. 优先判断开始菜单顶部搜索栏点击
                if (_takeoverStartMenuSearch && active && smHwnd != IntPtr.Zero && IsWindowUncloaked(smHwnd))
                {
                    if (ms.pt.X >= rect.Left && ms.pt.X <= rect.Right &&
                        ms.pt.Y >= rect.Top && ms.pt.Y <= rect.Bottom)
                    {
                        long now = Environment.TickCount64;
                        if (now - _lastTakeoverTick >= 400)
                        {
                            _lastTakeoverTick = now;
                            _suppressNextLButtonUp = true;
                            var action = _startSearchClickedAction;
                            if (action != null)
                            {
                                System.Windows.Application.Current?.Dispatcher.BeginInvoke(action);
                            }
                            return (IntPtr)1;
                        }
                    }
                }

                // 2. 判断任务栏原生搜索图标 / 搜索框点击（防全屏游戏/视频遮挡误触）
                if (_takeoverTaskbarSearch && tbRects.Length > 0)
                {
                    bool hitTb = false;
                    for (int i = 0; i < tbRects.Length; i++)
                    {
                        var r = tbRects[i];
                        if (ms.pt.X >= r.Left && ms.pt.X <= r.Right &&
                            ms.pt.Y >= r.Top && ms.pt.Y <= r.Bottom)
                        {
                            hitTb = true;
                            break;
                        }
                    }

                    if (hitTb && IsPointOnTaskbarWindow(ms.pt))
                    {
                        long now = Environment.TickCount64;
                        if (now - _lastTakeoverTick >= 400)
                        {
                            _lastTakeoverTick = now;
                            _suppressNextLButtonUp = true;
                            var action = _taskbarSearchClickedAction;
                            if (action != null)
                            {
                                System.Windows.Application.Current?.Dispatcher.BeginInvoke(action);
                            }
                            return (IntPtr)1;
                        }
                    }
                }
            }
            else if (msg == WM_LBUTTONUP && _suppressNextLButtonUp)
            {
                _suppressNextLButtonUp = false;
                return (IntPtr)1;
            }
        }
        return CallNextHookEx(_mouseHookHandle, nCode, wParam, lParam);
    }

    /// <summary>
    /// 发送一次 Esc 按键，用于干净收起开始菜单。
    /// </summary>
    public static void SendEscapeKey()
    {
        var inputs = new INPUT[2];
        inputs[0].type = 1;
        inputs[0].u.ki.wVk = VK_ESCAPE;
        inputs[1].type = 1;
        inputs[1].u.ki.wVk = VK_ESCAPE;
        inputs[1].u.ki.dwFlags = 2;
        SendInput(2, inputs, Marshal.SizeOf<INPUT>());
    }

    /// <summary>
    /// 发送一次左 Windows 键按键，用于从搜索面板一键返回系统开始菜单。
    /// </summary>
    public static void SendWinKey()
    {
        var inputs = new INPUT[2];
        inputs[0].type = 1;
        inputs[0].u.ki.wVk = VK_LWIN;
        inputs[1].type = 1;
        inputs[1].u.ki.wVk = VK_LWIN;
        inputs[1].u.ki.dwFlags = 2;
        SendInput(2, inputs, Marshal.SizeOf<INPUT>());
    }

    /// <summary>
    /// 读取 Windows 11 任务栏对齐方式：TaskbarAl == 0 表示左对齐，否则为居中。
    /// </summary>
    public static bool IsTaskbarLeftAligned()
    {
        try
        {
            using var key = Microsoft.Win32.Registry.CurrentUser.OpenSubKey(
                @"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced",
                false);
            object? val = key?.GetValue("TaskbarAl");
            return val != null && Convert.ToInt32(val) == 0;
        }
        catch
        {
            return false;
        }
    }

    /// <summary>
    /// 读取最近一次识别到的开始菜单顶部搜索栏物理屏幕矩形坐标。
    /// </summary>
    public static bool TryGetLastStartSearchRect(out int left, out int top, out int right, out int bottom)
    {
        lock (_startRectLock)
        {
            if (_hasSearchRect)
            {
                left = _startSearchRect.Left;
                top = _startSearchRect.Top;
                right = _startSearchRect.Right;
                bottom = _startSearchRect.Bottom;
                return true;
            }
        }
        left = top = right = bottom = 0;
        return false;
    }

    private static string? GetWindowProcessFileName(IntPtr hwnd)
    {
        if (hwnd == IntPtr.Zero) return null;
        try
        {
            GetWindowThreadProcessId(hwnd, out uint pid);
            if (pid == 0) return null;

            IntPtr hProc = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid);
            if (hProc == IntPtr.Zero) return null;

            try
            {
                var sb = new System.Text.StringBuilder(260);
                int len = sb.Capacity;
                if (!QueryFullProcessImageName(hProc, 0, sb, ref len)) return null;

                return Path.GetFileName(sb.ToString());
            }
            finally
            {
                CloseHandle(hProc);
            }
        }
        catch
        {
            return null;
        }
    }

    private static bool IsWindowOwnedByStartMenu(IntPtr hwnd) =>
        string.Equals(GetWindowProcessFileName(hwnd), "StartMenuExperienceHost.exe", StringComparison.OrdinalIgnoreCase);

    private static bool IsStartMenuCoreWindow(IntPtr hwnd)
    {
        if (hwnd == IntPtr.Zero) return false;
        var sb = new System.Text.StringBuilder(64);
        if (GetClassName(hwnd, sb, sb.Capacity) <= 0) return false;
        return string.Equals(sb.ToString(), "Windows.UI.Core.CoreWindow", StringComparison.Ordinal)
               && IsWindowOwnedByStartMenu(hwnd);
    }

    private static bool IsKeyDown(int vk) => (GetAsyncKeyState(vk) & 0x8000) != 0;

    private static IntPtr KeyboardHookCallback(int nCode, IntPtr wParam, IntPtr lParam)
    {
        if (nCode >= 0)
        {
            var info = Marshal.PtrToStructure<KBDLLHOOKSTRUCT>(lParam);
            int msg = wParam.ToInt32();

            if (info.vkCode == VK_S)
            {
                if (msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN)
                {
                    bool winDown = IsKeyDown(VK_LWIN) || IsKeyDown(VK_RWIN);
                    bool otherMod = IsKeyDown(VK_CONTROL) || IsKeyDown(VK_MENU) || IsKeyDown(VK_SHIFT);

                    // 仅拦截纯 Win + S，不影响 Win + Shift + S 截图等组合键
                    if (winDown && !otherMod)
                    {
                        _suppressNextSUp = true;
                        SendMaskKeyToSuppressStartMenu();
                        var action = _winSAction;
                        if (action != null)
                        {
                            System.Windows.Application.Current?.Dispatcher.BeginInvoke(action);
                        }
                        return (IntPtr)1;
                    }
                }
                else if ((msg == WM_KEYUP || msg == WM_SYSKEYUP) && _suppressNextSUp)
                {
                    _suppressNextSUp = false;
                    return (IntPtr)1;
                }
            }
        }
        return CallNextHookEx(_hookHandle, nCode, wParam, lParam);
    }

    /// <summary>
    /// 注入一次未使用的虚拟按键，防止松开 Win 键时误弹出系统开始菜单。
    /// </summary>
    private static void SendMaskKeyToSuppressStartMenu()
    {
        var inputs = new INPUT[2];
        inputs[0].type = 1;
        inputs[0].u.ki.wVk = 0xFF;
        inputs[1].type = 1;
        inputs[1].u.ki.wVk = 0xFF;
        inputs[1].u.ki.dwFlags = 2;
        SendInput(2, inputs, Marshal.SizeOf<INPUT>());
    }

    /// <summary>
    /// 强制把搜索窗置顶并获取输入焦点（兼容跨 UWP AppContainer 前台焦点锁定）。
    /// </summary>
    public static void ForceForegroundWindow(Window window)
    {
        IntPtr hwnd = new WindowInteropHelper(window).Handle;
        if (hwnd == IntPtr.Zero) return;

        ShowWindow(hwnd, 5); // SW_SHOW
        SetForegroundWindow(hwnd);
        BringWindowToTop(hwnd);

        if (GetForegroundWindow() != hwnd)
        {
            // 发送一次成对的扩展 Alt 虚拟按键，合法解除 Windows 前台窗口切换锁
            var altDown = new INPUT[1];
            altDown[0].type = 1;
            altDown[0].u.ki.wVk = VK_MENU;
            altDown[0].u.ki.dwFlags = 1; // KEYEVENTF_EXTENDEDKEY

            var altUp = new INPUT[1];
            altUp[0].type = 1;
            altUp[0].u.ki.wVk = VK_MENU;
            altUp[0].u.ki.dwFlags = 3; // KEYEVENTF_EXTENDEDKEY | KEYEVENTF_KEYUP

            SendInput(1, altDown, Marshal.SizeOf<INPUT>());
            try
            {
                SetForegroundWindow(hwnd);
                BringWindowToTop(hwnd);
            }
            finally
            {
                SendInput(1, altUp, Marshal.SizeOf<INPUT>());
            }
        }

        if (GetForegroundWindow() != hwnd)
        {
            IntPtr fgHwnd = GetForegroundWindow();
            uint curTid = GetCurrentThreadId();
            uint fgTid = fgHwnd != IntPtr.Zero ? GetWindowThreadProcessId(fgHwnd, out _) : 0;
            if (fgTid != 0 && fgTid != curTid)
            {
                AttachThreadInput(curTid, fgTid, true);
                SetForegroundWindow(hwnd);
                BringWindowToTop(hwnd);
                AttachThreadInput(curTid, fgTid, false);
            }
        }
    }

    /// <summary>
    /// 解析诸如 "Alt + S" / "Ctrl + Shift + Space" 的热键字符串为 Win32 修饰符与虚拟键码。
    /// </summary>
    public static bool TryParseHotkey(string? hotkeyText, out uint modifiers, out uint vk)
    {
        modifiers = MOD_NOREPEAT;
        vk = 0;
        if (string.IsNullOrWhiteSpace(hotkeyText)) return false;

        string[] parts = hotkeyText.Split('+', StringSplitOptions.RemoveEmptyEntries | StringSplitOptions.TrimEntries);
        if (parts.Length == 0) return false;

        foreach (string raw in parts)
        {
            string token = raw.ToUpperInvariant();
            switch (token)
            {
                case "ALT":
                    modifiers |= MOD_ALT;
                    break;
                case "CTRL":
                case "CONTROL":
                    modifiers |= MOD_CONTROL;
                    break;
                case "SHIFT":
                    modifiers |= MOD_SHIFT;
                    break;
                case "WIN":
                case "WINDOWS":
                    modifiers |= MOD_WIN;
                    break;
                case "SPACE":
                    vk = 0x20;
                    break;
                default:
                    if (token.Length == 1 && token[0] >= 'A' && token[0] <= 'Z')
                    {
                        vk = token[0];
                    }
                    else if (token.Length == 1 && token[0] >= '0' && token[0] <= '9')
                    {
                        vk = token[0];
                    }
                    else if (token.StartsWith("F") && int.TryParse(token[1..], out int fNum) && fNum is >= 1 and <= 24)
                    {
                        vk = (uint)(0x70 + fNum - 1);
                    }
                    break;
            }
        }
        return vk != 0 && modifiers != MOD_NOREPEAT;
    }

    /// <summary>
    /// 提取文件、目录或扩展名关联的真实系统图标，返回已 Freeze 的 WPF ImageSource。
    /// </summary>
    public static ImageSource? ExtractFileIcon(string path, bool isDirectory = false)
    {
        if (string.IsNullOrWhiteSpace(path)) return null;

        var shinfo = new SHFILEINFO();
        uint flags = SHGFI_ICON | SHGFI_LARGEICON;
        uint attrs = isDirectory ? FILE_ATTRIBUTE_DIRECTORY : FILE_ATTRIBUTE_NORMAL;

        bool exists = isDirectory ? Directory.Exists(path) : File.Exists(path);
        if (!exists)
        {
            flags |= SHGFI_USEFILEATTRIBUTES;
        }

        IntPtr res = SHGetFileInfo(path, attrs, ref shinfo, (uint)Marshal.SizeOf<SHFILEINFO>(), flags);
        if (res == IntPtr.Zero || shinfo.hIcon == IntPtr.Zero) return null;

        try
        {
            var source = Imaging.CreateBitmapSourceFromHIcon(
                shinfo.hIcon,
                Int32Rect.Empty,
                BitmapSizeOptions.FromEmptyOptions());
            source.Freeze();
            return source;
        }
        catch
        {
            return null;
        }
        finally
        {
            DestroyIcon(shinfo.hIcon);
        }
    }

    /// <summary>
    /// 读取系统本地化显示名称（例如将 Local Security Policy.lnk 识别为“本地安全策略”）。
    /// </summary>
    public static string? GetShellDisplayName(string path)
    {
        if (string.IsNullOrWhiteSpace(path)) return null;
        try
        {
            var shinfo = new SHFILEINFO();
            IntPtr res = SHGetFileInfo(path, 0, ref shinfo, (uint)Marshal.SizeOf<SHFILEINFO>(), SHGFI_DISPLAYNAME);
            if (res == IntPtr.Zero || string.IsNullOrWhiteSpace(shinfo.szDisplayName)) return null;

            string display = shinfo.szDisplayName.Trim();
            if (display.EndsWith(".lnk", StringComparison.OrdinalIgnoreCase))
            {
                display = display[..^4];
            }
            return string.IsNullOrWhiteSpace(display) ? null : display;
        }
        catch
        {
            return null;
        }
    }

    /// <summary>
    /// 解析 KnownFolder GUID 对应的本地物理目录路径。
    /// </summary>
    public static string? TryGetKnownFolderPath(Guid folderId)
    {
        IntPtr ptr = IntPtr.Zero;
        try
        {
            int hr = SHGetKnownFolderPath(ref folderId, 0, IntPtr.Zero, out ptr);
            if (hr == 0 && ptr != IntPtr.Zero)
            {
                return Marshal.PtrToStringUni(ptr);
            }
            return null;
        }
        catch
        {
            return null;
        }
        finally
        {
            if (ptr != IntPtr.Zero)
            {
                Marshal.FreeCoTaskMem(ptr);
            }
        }
    }

    /// <summary>
    /// 通过 IShellItemImageFactory 提取 shell:AppsFolder 等虚拟项的高清系统图标。
    /// </summary>
    public static ImageSource? ExtractShellItemIcon(string parsingName, int size = 48)
    {
        if (string.IsNullOrWhiteSpace(parsingName)) return null;
        IShellItemImageFactory? factory = null;
        IntPtr hbm = IntPtr.Zero;
        try
        {
            Guid iid = typeof(IShellItemImageFactory).GUID;
            int hr = SHCreateItemFromParsingName(parsingName, IntPtr.Zero, ref iid, out factory);
            if (hr != 0 || factory == null) return null;

            // SIIGBF_ICONONLY (0x04) | SIIGBF_BIGGERSIZEOK (0x01)
            hr = factory.GetImage(new SIZE_STRUCT { cx = size, cy = size }, 0x05, out hbm);
            if (hr != 0 || hbm == IntPtr.Zero) return null;

            var source = Imaging.CreateBitmapSourceFromHBitmap(
                hbm,
                IntPtr.Zero,
                Int32Rect.Empty,
                BitmapSizeOptions.FromEmptyOptions());
            source.Freeze();
            return source;
        }
        catch
        {
            return null;
        }
        finally
        {
            if (hbm != IntPtr.Zero) DeleteObject(hbm);
            if (factory != null) Marshal.ReleaseComObject(factory);
        }
    }

    /// <summary>
    /// 通过 WScript.Shell COM 动态创建带应用图标的桌面/开始菜单快捷方式，避免手写二进制 .lnk 解析错误。
    /// </summary>
    public static bool CreateShortcut(string shortcutPath, string targetPath, string description, string iconPath)
    {
        try
        {
            string? dir = Path.GetDirectoryName(shortcutPath);
            if (!string.IsNullOrEmpty(dir)) Directory.CreateDirectory(dir);

            Type? shellType = Type.GetTypeFromProgID("WScript.Shell");
            if (shellType == null) return false;

            dynamic shell = Activator.CreateInstance(shellType)!;
            dynamic shortcut = shell.CreateShortcut(shortcutPath);
            shortcut.TargetPath = targetPath;
            shortcut.WorkingDirectory = Path.GetDirectoryName(targetPath) ?? string.Empty;
            shortcut.Description = description;
            if (File.Exists(iconPath))
            {
                shortcut.IconLocation = $"{iconPath},0";
            }
            shortcut.Save();
            return true;
        }
        catch
        {
            return false;
        }
    }

    private const uint SEE_MASK_INVOKEIDLIST = 0x0000000C;
    private const uint FO_DELETE = 0x0003;
    private const ushort FOF_ALLOWUNDO = 0x0040;

    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    private struct SHELLEXECUTEINFO
    {
        public int cbSize;
        public uint fMask;
        public IntPtr hwnd;
        public string lpVerb;
        public string lpFile;
        public string? lpParameters;
        public string? lpDirectory;
        public int nShow;
        public IntPtr hInstApp;
        public IntPtr lpIDList;
        public string? lpClass;
        public IntPtr hkeyClass;
        public uint dwHotKey;
        public IntPtr hIcon;
        public IntPtr hProcess;
    }

    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    private struct SHFILEOPSTRUCT
    {
        public IntPtr hwnd;
        public uint wFunc;
        public string pFrom;
        public string? pTo;
        public ushort fFlags;
        [MarshalAs(UnmanagedType.Bool)]
        public bool fAnyOperationsAborted;
        public IntPtr hNameMappings;
        public string? lpszProgressTitle;
    }

    [DllImport("shell32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    private static extern bool ShellExecuteEx(ref SHELLEXECUTEINFO lpExecInfo);

    [DllImport("shell32.dll", CharSet = CharSet.Unicode)]
    private static extern int SHFileOperation(ref SHFILEOPSTRUCT lpFileOp);

    /// <summary>
    /// 弹出 Windows 原生文件/文件夹/快捷方式属性窗口。
    /// </summary>
    public static bool ShowFileProperties(string? path)
    {
        if (string.IsNullOrWhiteSpace(path)) return false;
        try
        {
            var info = new SHELLEXECUTEINFO
            {
                cbSize = Marshal.SizeOf<SHELLEXECUTEINFO>(),
                fMask = SEE_MASK_INVOKEIDLIST,
                lpVerb = "properties",
                lpFile = path,
                nShow = 5
            };
            return ShellExecuteEx(ref info);
        }
        catch
        {
            return false;
        }
    }

    /// <summary>
    /// 使用系统确认对话框将文件或文件夹移入回收站。
    /// </summary>
    public static bool MoveToRecycleBin(string? path)
    {
        if (string.IsNullOrWhiteSpace(path)) return false;
        try
        {
            var op = new SHFILEOPSTRUCT
            {
                wFunc = FO_DELETE,
                pFrom = path + "\0\0",
                fFlags = FOF_ALLOWUNDO
            };
            return SHFileOperation(ref op) == 0 && !op.fAnyOperationsAborted;
        }
        catch
        {
            return false;
        }
    }

    /// <summary>
    /// 解析 .lnk 快捷方式指向的真实目标路径（无法解析时返回 null）。
    /// </summary>
    public static string? ResolveShortcutTarget(string? lnkPath)
    {
        if (string.IsNullOrWhiteSpace(lnkPath) || !lnkPath.EndsWith(".lnk", StringComparison.OrdinalIgnoreCase))
            return null;

        try
        {
            Type? shellType = Type.GetTypeFromProgID("WScript.Shell");
            if (shellType == null) return null;
            dynamic shell = Activator.CreateInstance(shellType)!;
            dynamic sc = shell.CreateShortcut(lnkPath);
            string target = sc.TargetPath as string ?? string.Empty;
            return string.IsNullOrWhiteSpace(target) ? null : target;
        }
        catch
        {
            return null;
        }
    }

    /// <summary>
    /// 复制文本到系统剪贴板。
    /// </summary>
    public static void CopyTextToClipboard(string? text)
    {
        if (text == null) return;
        try
        {
            System.Windows.Application.Current?.Dispatcher.Invoke(() =>
                System.Windows.Clipboard.SetText(text));
        }
        catch
        {
        }
    }

    /// <summary>
    /// 将文件或文件夹作为文件对象复制到剪贴板，支持直接粘贴到桌面或聊天软件。
    /// </summary>
    public static void CopyFileDropToClipboard(string? path)
    {
        if (string.IsNullOrWhiteSpace(path)) return;
        try
        {
            System.Windows.Application.Current?.Dispatcher.Invoke(() =>
            {
                var list = new System.Collections.Specialized.StringCollection { path };
                System.Windows.Clipboard.SetFileDropList(list);
            });
        }
        catch
        {
        }
    }

    /// <summary>
    /// 在指定文件所在目录或文件夹内打开终端（优先 Windows Terminal，不可用时回退 CMD）。
    /// </summary>
    public static bool OpenTerminalAt(string? path, bool isDirectory = false)
    {
        try
        {
            string? dir = isDirectory ? path : Path.GetDirectoryName(path);
            if (string.IsNullOrWhiteSpace(dir) || !Directory.Exists(dir))
            {
                dir = Environment.GetFolderPath(Environment.SpecialFolder.UserProfile);
            }

            try
            {
                Process.Start(new ProcessStartInfo
                {
                    FileName = "wt.exe",
                    Arguments = $"-d \"{dir}\"",
                    UseShellExecute = true
                });
            }
            catch
            {
                Process.Start(new ProcessStartInfo
                {
                    FileName = "cmd.exe",
                    WorkingDirectory = dir,
                    UseShellExecute = true
                });
            }
        }
        catch
        {
        }
        return true;
    }
}
