using System.Diagnostics;
using System.IO;
using System.Runtime.InteropServices;
using System.Text;
using System.Windows.Forms;

namespace WinSearchX.Native;

/// <summary>
/// Everything 命中项数据结构。
/// </summary>
public sealed class EverythingHit
{
    public string Name { get; init; } = string.Empty;
    public string FolderPath { get; init; } = string.Empty;
    public string FullPath => string.IsNullOrEmpty(FolderPath) ? Name : Path.Combine(FolderPath, Name);
    public bool IsFolder { get; init; }
}

/// <summary>
/// Everything 单次检索的完整结果与状态元数据。
/// </summary>
public sealed class EverythingQueryResult
{
    public bool IpcSucceeded { get; init; }
    public uint TotalCount { get; init; }
    public List<EverythingHit> Hits { get; init; } = new();
}

/// <summary>
/// 纯 C# Win32 WM_COPYDATA 实现的 Everything IPC 客户端，无需外部 DLL。
/// </summary>
public static class EverythingIpc
{
    private const uint EVERYTHING_IPC_COPYDATAQUERYW = 2;
    private const uint EVERYTHING_IPC_WM_QUERY_COMPLETE = 0x8001; // 自定义回包标识
    private const uint EVERYTHING_IPC_FOLDER = 0x00000001;
    private const uint WM_USER = 0x0400;
    private const int EVERYTHING_IPC_IS_DB_LOADED = 401;
    private const uint PM_REMOVE = 0x0001;
    private const uint QS_ALLINPUT = 0x04FF;

    private static readonly string[] WindowClasses =
    {
        "EVERYTHING_TASKBAR_NOTIFICATION",
        "EVERYTHING_TASKBAR_NOTIFICATION_(1.5a)"
    };

    [StructLayout(LayoutKind.Sequential)]
    private struct NativePoint { public int X, Y; }

    [StructLayout(LayoutKind.Sequential)]
    private struct NativeMsg
    {
        public IntPtr hwnd;
        public uint message;
        public IntPtr wParam;
        public IntPtr lParam;
        public uint time;
        public NativePoint pt;
    }

    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    private static extern IntPtr FindWindow(string lpClassName, string? lpWindowName);

    [DllImport("user32.dll", CharSet = CharSet.Auto)]
    private static extern IntPtr SendMessage(IntPtr hWnd, uint msg, IntPtr wParam, ref Win32Interop.COPYDATASTRUCT lParam);

    [DllImport("user32.dll")]
    private static extern IntPtr SendMessage(IntPtr hWnd, uint msg, IntPtr wParam, IntPtr lParam);

    [DllImport("user32.dll")]
    private static extern bool PeekMessage(out NativeMsg lpMsg, IntPtr hWnd, uint wMsgFilterMin, uint wMsgFilterMax, uint wRemoveMsg);

    [DllImport("user32.dll")]
    private static extern bool TranslateMessage(ref NativeMsg lpMsg);

    [DllImport("user32.dll")]
    private static extern IntPtr DispatchMessage(ref NativeMsg lpMsg);

    [DllImport("user32.dll")]
    private static extern uint MsgWaitForMultipleObjects(uint nCount, IntPtr pHandles, bool fWaitAll, uint dwMilliseconds, uint dwWakeMask);

    private static readonly object SyncLock = new();

    /// <summary>
    /// 检测当前用户会话中是否存在可用的 Everything IPC 窗口。
    /// </summary>
    public static bool IsAvailable(out bool dbLoaded)
    {
        dbLoaded = false;
        IntPtr hwnd = FindEverythingWindow();
        if (hwnd == IntPtr.Zero) return false;
        dbLoaded = SendMessage(hwnd, WM_USER, (IntPtr)EVERYTHING_IPC_IS_DB_LOADED, IntPtr.Zero) != IntPtr.Zero;
        return true;
    }

    /// <summary>
    /// 检测本机是否安装了 Everything.exe（用于引导后台静默启动桌面实例）。
    /// </summary>
    public static string? FindInstalledEverythingExe()
    {
        string[] candidates =
        {
            @"C:\Program Files\Everything\Everything.exe",
            @"C:\Program Files (x86)\Everything\Everything.exe",
            Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "Everything", "Everything.exe")
        };
        return candidates.FirstOrDefault(File.Exists);
    }

    /// <summary>
    /// 静默在当前用户桌面会话中以后台托盘模式拉起 Everything（供用户一键启用全盘秒搜）。
    /// </summary>
    public static bool TryStartEverythingBackground()
    {
        string? exe = FindInstalledEverythingExe();
        if (string.IsNullOrEmpty(exe)) return false;

        try
        {
            Process.Start(new ProcessStartInfo
            {
                FileName = exe,
                Arguments = "-startup",
                UseShellExecute = true
            });
            return true;
        }
        catch
        {
            return false;
        }
    }

    /// <summary>
    /// 直接唤醒桌面版 Everything 主窗口并代入当前搜索关键词，查看全量匹配结果。
    /// </summary>
    public static bool OpenInEverything(string query)
    {
        string? exe = FindInstalledEverythingExe();
        if (string.IsNullOrEmpty(exe)) return false;

        try
        {
            string safe = (query ?? string.Empty).Replace("\"", "\\\"");
            Process.Start(new ProcessStartInfo
            {
                FileName = exe,
                Arguments = $"-s \"{safe}\"",
                UseShellExecute = true
            });
            return true;
        }
        catch
        {
            return false;
        }
    }

    private static IntPtr FindEverythingWindow()
    {
        foreach (string cls in WindowClasses)
        {
            IntPtr h = FindWindow(cls, null);
            if (h != IntPtr.Zero) return h;
        }
        return IntPtr.Zero;
    }

    /// <summary>
    /// 便捷查询接口（返回命中列表）。
    /// </summary>
    public static List<EverythingHit> Query(string searchText, int maxResults = 50) =>
        QueryWithMeta(searchText, maxResults).Hits;

    /// <summary>
    /// 通过 WM_COPYDATA 向 Everything 发送异步检索请求，并通过当前线程消息泵接收全盘匹配回包。
    /// </summary>
    public static EverythingQueryResult QueryWithMeta(string searchText, int maxResults = 120, int timeoutMs = 1200)
    {
        if (string.IsNullOrWhiteSpace(searchText))
        {
            return new EverythingQueryResult();
        }

        IntPtr evHwnd = FindEverythingWindow();
        if (evHwnd == IntPtr.Zero)
        {
            return new EverythingQueryResult();
        }

        // 仅允许同一时刻单次查询使用临时消息窗口，避免跨线程消息混乱
        lock (SyncLock)
        {
            using var receiver = new ReplyReceiverWindow();
            Win32Interop.AllowCopyDataMessage(receiver.Handle);

            byte[] queryBytes = Encoding.Unicode.GetBytes(searchText + "\0");
            // EVERYTHING_IPC_QUERYW 头部：5 个 DWORD (20 字节) + 搜索字符串
            int totalSize = 20 + queryBytes.Length;
            IntPtr buffer = Marshal.AllocHGlobal(totalSize);
            try
            {
                Marshal.WriteInt32(buffer, 0, receiver.Handle.ToInt32()); // reply_hwnd
                Marshal.WriteInt32(buffer, 4, unchecked((int)EVERYTHING_IPC_WM_QUERY_COMPLETE)); // reply_copydata_message
                Marshal.WriteInt32(buffer, 8, 0); // search_flags
                Marshal.WriteInt32(buffer, 12, 0); // offset
                Marshal.WriteInt32(buffer, 16, Math.Clamp(maxResults, 1, 200)); // max_results
                Marshal.Copy(queryBytes, 0, IntPtr.Add(buffer, 20), queryBytes.Length);

                var cds = new Win32Interop.COPYDATASTRUCT
                {
                    dwData = (IntPtr)EVERYTHING_IPC_COPYDATAQUERYW,
                    cbData = totalSize,
                    lpData = buffer
                };

                IntPtr sendRet = SendMessage(evHwnd, Win32Interop.WM_COPYDATA, receiver.Handle, ref cds);

                // Everything 通过 Post/Send 异步向 receiver 投递 WM_COPYDATA，必须在接收窗口所属线程泵取消息
                if (sendRet != IntPtr.Zero && !receiver.GotReply)
                {
                    var sw = Stopwatch.StartNew();
                    while (!receiver.GotReply && sw.ElapsedMilliseconds < timeoutMs)
                    {
                        while (PeekMessage(out NativeMsg msg, IntPtr.Zero, 0, 0, PM_REMOVE))
                        {
                            TranslateMessage(ref msg);
                            DispatchMessage(ref msg);
                        }

                        if (!receiver.GotReply)
                        {
                            int remain = (int)Math.Max(1, timeoutMs - sw.ElapsedMilliseconds);
                            MsgWaitForMultipleObjects(0, IntPtr.Zero, false, (uint)Math.Min(15, remain), QS_ALLINPUT);
                        }
                    }
                }

                return new EverythingQueryResult
                {
                    IpcSucceeded = receiver.GotReply,
                    TotalCount = receiver.TotalCount,
                    Hits = new List<EverythingHit>(receiver.ParsedHits)
                };
            }
            catch
            {
                return new EverythingQueryResult();
            }
            finally
            {
                Marshal.FreeHGlobal(buffer);
            }
        }
    }

    private sealed class ReplyReceiverWindow : NativeWindow, IDisposable
    {
        public bool GotReply { get; private set; }
        public uint TotalCount { get; private set; }
        public List<EverythingHit> ParsedHits { get; } = new();

        public ReplyReceiverWindow()
        {
            CreateHandle(new CreateParams
            {
                Caption = "WinSearchX_EverythingIpcReceiver",
                Style = 0
            });
        }

        protected override void WndProc(ref Message m)
        {
            if (m.Msg == Win32Interop.WM_COPYDATA)
            {
                try
                {
                    var cds = Marshal.PtrToStructure<Win32Interop.COPYDATASTRUCT>(m.LParam);
                    if (cds.dwData == (IntPtr)EVERYTHING_IPC_WM_QUERY_COMPLETE && cds.lpData != IntPtr.Zero && cds.cbData >= 28)
                    {
                        ParseReplyList(cds.lpData, cds.cbData);
                        GotReply = true;
                        m.Result = (IntPtr)1;
                        return;
                    }
                }
                catch
                {
                    // 忽略异常回包结构
                }
            }
            base.WndProc(ref m);
        }

        private void ParseReplyList(IntPtr basePtr, int totalBytes)
        {
            // EVERYTHING_IPC_LISTW 头部共 28 字节：totfolders(0), totfiles(4), totitems(8), numfolders(12), numfiles(16), numitems(20), offset(24)
            TotalCount = unchecked((uint)Marshal.ReadInt32(basePtr, 8));
            uint numItems = unchecked((uint)Marshal.ReadInt32(basePtr, 20));
            int maxPossible = Math.Max(0, (totalBytes - 28) / 12);
            uint count = (uint)Math.Min(numItems, (uint)maxPossible);

            for (uint i = 0; i < count; i++)
            {
                int itemOffset = 28 + (int)(i * 12);
                uint flags = unchecked((uint)Marshal.ReadInt32(basePtr, itemOffset));
                int filenameOffset = Marshal.ReadInt32(basePtr, itemOffset + 4);
                int pathOffset = Marshal.ReadInt32(basePtr, itemOffset + 8);

                string name = ReadUnicodeString(basePtr, filenameOffset, totalBytes);
                string path = ReadUnicodeString(basePtr, pathOffset, totalBytes);

                if (!string.IsNullOrEmpty(name))
                {
                    ParsedHits.Add(new EverythingHit
                    {
                        Name = name,
                        FolderPath = path,
                        IsFolder = (flags & EVERYTHING_IPC_FOLDER) != 0
                    });
                }
            }
        }

        private static string ReadUnicodeString(IntPtr basePtr, int offset, int maxBytes)
        {
            if (offset < 28 || offset >= maxBytes - 1) return string.Empty;
            return Marshal.PtrToStringUni(IntPtr.Add(basePtr, offset)) ?? string.Empty;
        }

        public void Dispose()
        {
            if (Handle != IntPtr.Zero)
            {
                DestroyHandle();
            }
        }
    }
}
