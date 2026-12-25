use std::ffi::c_void;
use std::path::{Path, PathBuf};
use windows::core::{Interface, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::{
    CloseHandle, GlobalFree, HANDLE, HGLOBAL, HWND, POINT, RECT,
};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, IPersistFile, CLSCTX_INPROC_SERVER,
    COINIT_APARTMENTTHREADED, STGM_READ,
};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::Ole::CF_UNICODETEXT;
use windows::Win32::System::Power::SetSuspendState;
use windows::Win32::System::Registry::{
    RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ, REG_DWORD,
};
use windows::Win32::System::Threading::{
    AttachThreadInput, GetCurrentThreadId, OpenProcess, QueryFullProcessImageNameW,
    PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::HiDpi::{
    GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS, KEYEVENTF_EXTENDEDKEY,
    KEYEVENTF_KEYUP, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN, VIRTUAL_KEY, VK_ESCAPE,
    VK_LWIN, VK_MENU, VK_VOLUME_MUTE,
};
use windows::Win32::UI::Shell::{
    IShellLinkW, SHBindToParent, SHEmptyRecycleBinW, SHGetFileInfoW, SHParseDisplayName,
    ShellExecuteExW, ShellExecuteW, ShellLink, IShellFolder, SEE_MASK_FLAG_NO_UI,
    SEE_MASK_INVOKEIDLIST, SHELLEXECUTEINFOW, SHFILEINFOW, SHGFI_DISPLAYNAME,
};
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, ChangeWindowMessageFilterEx, FindWindowExW, GetClassNameW, GetCursorPos,
    GetForegroundWindow, GetWindowThreadProcessId, IsWindow, MessageBoxW, SetForegroundWindow,
    ShowWindow, MB_ICONWARNING, MB_OK, MB_YESNO, MSGFLT_ALLOW, SW_SHOW, WM_COPYDATA, IDYES,
};

/// 启用 Per-Monitor V2 DPI 感知。
pub fn enable_per_monitor_dpi_v2() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}

/// 获取指定窗口当前所在显示器的 DPI 缩放比例（96 DPI = 1.0）。
pub fn get_window_dpi_scale(hwnd: HWND) -> f32 {
    if hwnd.0.is_null() {
        return 1.0;
    }
    let dpi = unsafe { GetDpiForWindow(hwnd) };
    if dpi == 0 { 1.0 } else { dpi as f32 / 96.0 }
}

/// 获取当前鼠标所在显示器的工作区（物理像素 RECT）。
pub fn cursor_monitor_work_area() -> RECT {
    unsafe {
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let mon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(mon, &mut info).as_bool() {
            info.rcWork
        } else {
            RECT {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1040,
            }
        }
    }
}

/// 读取 HKCU DWORD 注册表值。
pub fn read_hkcu_dword(subkey: &str, value_name: &str) -> Option<u32> {
    unsafe {
        let sk = HSTRING::from(subkey);
        let vn = HSTRING::from(value_name);
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(sk.as_ptr()), 0, KEY_READ, &mut hkey).is_err() {
            return None;
        }
        let mut data: u32 = 0;
        let mut data_len = std::mem::size_of::<u32>() as u32;
        let mut kind = REG_DWORD;
        let ok = RegQueryValueExW(
            hkey,
            PCWSTR(vn.as_ptr()),
            None,
            Some(&mut kind),
            Some(&mut data as *mut u32 as *mut u8),
            Some(&mut data_len),
        )
        .is_ok();
        let _ = RegCloseKey(hkey);
        if ok { Some(data) } else { None }
    }
}

/// Windows 11 任务栏是否左对齐（TaskbarAl == 0）。
pub fn is_taskbar_left_aligned() -> bool {
    read_hkcu_dword(
        r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced",
        "TaskbarAl",
    ) == Some(0)
}

/// 系统是否开启了“透明效果”（EnableTransparency != 0）。
pub fn is_system_transparency_enabled() -> bool {
    read_hkcu_dword(
        r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
        "EnableTransparency",
    ) != Some(0)
}

/// 允许接收跨权限 WM_COPYDATA（用于 Everything IPC）。
pub fn allow_copy_data_message(hwnd: HWND) {
    unsafe {
        let _ = ChangeWindowMessageFilterEx(hwnd, WM_COPYDATA, MSGFLT_ALLOW, None);
    }
}

/// 判断窗口是否未被 DWM Cloak（即真正可见）。
pub fn is_window_uncloaked(hwnd: HWND) -> bool {
    if hwnd.0.is_null() || unsafe { !IsWindow(hwnd).as_bool() } {
        return false;
    }
    let mut cloaked: i32 = 0;
    let hr = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            &mut cloaked as *mut i32 as *mut c_void,
            std::mem::size_of::<i32>() as u32,
        )
    };
    hr.is_ok() && cloaked == 0
}

/// 获取窗口类名。
pub fn get_window_class_name(hwnd: HWND) -> String {
    if hwnd.0.is_null() {
        return String::new();
    }
    let mut buf = [0u16; 128];
    let len = unsafe { GetClassNameW(hwnd, &mut buf) };
    if len <= 0 {
        String::new()
    } else {
        String::from_utf16_lossy(&buf[..len as usize])
    }
}

/// 获取窗口所属进程的文件名（如 SearchHost.exe）。
pub fn get_window_process_name(hwnd: HWND) -> Option<String> {
    if hwnd.0.is_null() {
        return None;
    }
    unsafe {
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 {
            return None;
        }
        let proc_h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 520];
        let mut size = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(proc_h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut size);
        let _ = CloseHandle(proc_h);
        if ok.is_err() || size == 0 {
            return None;
        }
        let full = String::from_utf16_lossy(&buf[..size as usize]);
        Path::new(&full)
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
    }
}

/// 判断旧版系统搜索窗口（SearchHost.exe）是否可见。
pub fn is_search_host_open() -> bool {
    let cls = HSTRING::from("Windows.UI.Core.CoreWindow");
    let mut cur = HWND::default();
    loop {
        cur = unsafe { FindWindowExW(HWND::default(), cur, PCWSTR(cls.as_ptr()), PCWSTR::null()) }
            .unwrap_or_default();
        if cur.0.is_null() {
            return false;
        }
        if get_window_process_name(cur)
            .is_some_and(|n| n.eq_ignore_ascii_case("SearchHost.exe"))
        {
            return is_window_uncloaked(cur);
        }
    }
}

/// 判断开始菜单 CoreWindow 是否可见。
pub fn is_start_menu_open(cached: HWND) -> bool {
    if is_window_uncloaked(cached) {
        return true;
    }
    let found = find_start_menu_core_window();
    is_window_uncloaked(found)
}

pub fn find_start_menu_core_window() -> HWND {
    let cls = HSTRING::from("Windows.UI.Core.CoreWindow");
    let mut cur = HWND::default();
    loop {
        cur = unsafe { FindWindowExW(HWND::default(), cur, PCWSTR(cls.as_ptr()), PCWSTR::null()) }
            .unwrap_or_default();
        if cur.0.is_null() {
            return HWND::default();
        }
        if get_window_process_name(cur)
            .is_some_and(|n| n.eq_ignore_ascii_case("StartMenuExperienceHost.exe"))
        {
            return cur;
        }
    }
}

/// 强制将指定窗口置顶并获取输入焦点（兼容跨 UWP AppContainer 前台焦点锁）。
pub fn force_foreground_window(hwnd: HWND) {
    if hwnd.0.is_null() {
        return;
    }
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        let _ = BringWindowToTop(hwnd);

        if GetForegroundWindow() != hwnd {
            let alt_down = [make_key_input(VK_MENU, KEYEVENTF_EXTENDEDKEY)];
            let alt_up = [make_key_input(
                VK_MENU,
                KEYEVENTF_EXTENDEDKEY | KEYEVENTF_KEYUP,
            )];
            SendInput(&alt_down, std::mem::size_of::<INPUT>() as i32);
            let _ = SetForegroundWindow(hwnd);
            let _ = BringWindowToTop(hwnd);
            SendInput(&alt_up, std::mem::size_of::<INPUT>() as i32);
        }

        if GetForegroundWindow() != hwnd {
            let fg = GetForegroundWindow();
            let cur_tid = GetCurrentThreadId();
            let fg_tid = if !fg.0.is_null() {
                GetWindowThreadProcessId(fg, None)
            } else {
                0
            };
            if fg_tid != 0 && fg_tid != cur_tid {
                let _ = AttachThreadInput(cur_tid, fg_tid, true);
                let _ = SetForegroundWindow(hwnd);
                let _ = BringWindowToTop(hwnd);
                let _ = AttachThreadInput(cur_tid, fg_tid, false);
            }
        }
    }
}

fn make_key_input(vk: VIRTUAL_KEY, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: 0,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

fn tap_vk(vk: VIRTUAL_KEY) {
    let inputs = [
        make_key_input(vk, KEYBD_EVENT_FLAGS(0)),
        make_key_input(vk, KEYEVENTF_KEYUP),
    ];
    unsafe {
        SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
    }
}

pub fn send_escape_key() {
    tap_vk(VK_ESCAPE);
}

pub fn send_win_key() {
    tap_vk(VK_LWIN);
}

pub fn send_volume_mute_key() {
    tap_vk(VK_VOLUME_MUTE);
}

pub fn send_mask_key() {
    tap_vk(VIRTUAL_KEY(0xFF));
}

/// 解析热键字符串（如 `"Alt + S"` / `"Ctrl + Shift + Space"`）为 Win32 修饰符与虚拟键码。
pub fn try_parse_hotkey(text: &str) -> Option<(u32, u32)> {
    let mut mods = MOD_NOREPEAT.0;
    let mut vk = 0u32;
    for raw in text.split('+') {
        let tok = raw.trim().to_ascii_uppercase();
        if tok.is_empty() {
            continue;
        }
        match tok.as_str() {
            "ALT" => mods |= MOD_ALT.0,
            "CTRL" | "CONTROL" => mods |= MOD_CONTROL.0,
            "SHIFT" => mods |= MOD_SHIFT.0,
            "WIN" | "WINDOWS" => mods |= MOD_WIN.0,
            "SPACE" => vk = 0x20,
            s if s.len() == 1 && s.as_bytes()[0].is_ascii_alphanumeric() => {
                vk = s.as_bytes()[0] as u32;
            }
            s if s.starts_with('F') => {
                if let Ok(n) = s[1..].parse::<u32>() {
                    if (1..=24).contains(&n) {
                        vk = 0x70 + n - 1;
                    }
                }
            }
            _ => {}
        }
    }
    if vk == 0 { None } else { Some((mods, vk)) }
}

/// 通过 ShellExecuteW 打开程序、文档、URI 或目录。
pub fn shell_open(target: &str, args: Option<&str>, as_admin: bool) -> bool {
    unsafe {
        let verb = HSTRING::from(if as_admin { "runas" } else { "open" });
        let file = HSTRING::from(target);
        let params = args.map(HSTRING::from);
        let r = ShellExecuteW(
            HWND::default(),
            PCWSTR(verb.as_ptr()),
            PCWSTR(file.as_ptr()),
            params.as_ref().map_or(PCWSTR::null(), |p| PCWSTR(p.as_ptr())),
            PCWSTR::null(),
            SW_SHOW,
        );
        (r.0 as isize) > 32
    }
}

/// 打开资源管理器并选中指定文件/文件夹。
pub fn open_in_explorer_select(path: &str) -> bool {
    let args = format!("/select,\"{path}\"");
    shell_open("explorer.exe", Some(&args), false)
}

/// 打开文件或文件夹的系统“属性”对话框。
pub fn open_properties(path: &str) -> bool {
    unsafe {
        let verb = HSTRING::from("properties");
        let file = HSTRING::from(path);
        let mut info = SHELLEXECUTEINFOW {
            cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_INVOKEIDLIST,
            lpVerb: PCWSTR(verb.as_ptr()),
            lpFile: PCWSTR(file.as_ptr()),
            nShow: SW_SHOW.0,
            ..Default::default()
        };
        ShellExecuteExW(&mut info).is_ok()
    }
}

/// 静默尝试触发标准 Shell 动词（如 `"pintostartscreen"` / `"taskbarpin"`）。
pub fn try_invoke_shell_verb(target: &str, verb: &str) -> bool {
    unsafe {
        let verb_w = HSTRING::from(verb);
        let file_w = HSTRING::from(target);
        let mut info = SHELLEXECUTEINFOW {
            cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_INVOKEIDLIST | SEE_MASK_FLAG_NO_UI,
            lpVerb: PCWSTR(verb_w.as_ptr()),
            lpFile: PCWSTR(file_w.as_ptr()),
            nShow: SW_SHOW.0,
            ..Default::default()
        };
        ShellExecuteExW(&mut info).is_ok()
    }
}

/// 固定到“开始”屏幕；若 Windows 11 限制静默固定，则自动定位文件或打开 `shell:AppsFolder`。
pub fn pin_to_start_or_locate(launch_target: &str, local_path: Option<&str>) -> bool {
    let probe = local_path.unwrap_or(launch_target);
    if try_invoke_shell_verb(probe, "pintostartscreen") {
        return true;
    }
    if let Some(p) = local_path {
        open_in_explorer_select(p)
    } else {
        shell_open("explorer.exe", Some("shell:AppsFolder"), false)
    }
}

/// 固定到任务栏；若 Windows 11 限制静默固定，则自动定位文件或打开 `shell:AppsFolder`。
pub fn pin_to_taskbar_or_locate(launch_target: &str, local_path: Option<&str>) -> bool {
    let probe = local_path.unwrap_or(launch_target);
    if try_invoke_shell_verb(probe, "taskbarpin") {
        return true;
    }
    if let Some(p) = local_path {
        open_in_explorer_select(p)
    } else {
        shell_open("explorer.exe", Some("shell:AppsFolder"), false)
    }
}

/// 打开 Windows“已安装的应用”设置页面（用于应用设置与安全卸载）。
pub fn open_installed_apps_settings() -> bool {
    shell_open("ms-settings:appsfeatures", None, false)
}

/// 复制 UTF-16 文本到系统剪贴板。
pub fn copy_text_to_clipboard(text: &str) -> bool {
    unsafe {
        if OpenClipboard(HWND::default()).is_err() {
            return false;
        }
        let _ = EmptyClipboard();
        let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
        let byte_len = wide.len() * 2;
        let Ok(hmem) = GlobalAlloc(GMEM_MOVEABLE, byte_len) else {
            let _ = CloseClipboard();
            return false;
        };
        let ptr = GlobalLock(hmem);
        if !ptr.is_null() {
            std::ptr::copy_nonoverlapping(wide.as_ptr() as *const u8, ptr as *mut u8, byte_len);
            let _ = GlobalUnlock(hmem);
            let handle = HANDLE(hmem.0);
            if SetClipboardData(CF_UNICODETEXT.0 as u32, handle).is_err() {
                let _ = GlobalFree(hmem);
                let _ = CloseClipboard();
                return false;
            }
        } else {
            let _ = GlobalFree(hmem);
        }
        let _ = CloseClipboard();
        true
    }
}

/// 从系统剪贴板读取文本。
pub fn read_text_from_clipboard() -> Option<String> {
    unsafe {
        if OpenClipboard(HWND::default()).is_err() {
            return None;
        }
        let result = (|| {
            let h = GetClipboardData(CF_UNICODETEXT.0 as u32).ok()?;
            let hmem = HGLOBAL(h.0);
            let ptr = GlobalLock(hmem) as *const u16;
            if ptr.is_null() {
                return None;
            }
            let mut len = 0usize;
            while *ptr.add(len) != 0 && len < 65536 {
                len += 1;
            }
            let s = String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len));
            let _ = GlobalUnlock(hmem);
            Some(s)
        })();
        let _ = CloseClipboard();
        result
    }
}

/// 读取文件/快捷方式的 Shell 本地化显示名（严格使用 Unicode `SHFILEINFOW`）。
pub fn get_shell_display_name(path: &Path) -> Option<String> {
    unsafe {
        let wide = HSTRING::from(path.as_os_str());
        let mut sfi = SHFILEINFOW::default();
        let ret = SHGetFileInfoW(
            PCWSTR(wide.as_ptr()),
            windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_NORMAL,
            Some(&mut sfi),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_DISPLAYNAME,
        );
        if ret == 0 {
            return None;
        }
        let end = sfi
            .szDisplayName
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(sfi.szDisplayName.len());
        let name = String::from_utf16_lossy(&sfi.szDisplayName[..end]);
        let trimmed = name.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        }
    }
}

/// 解析 `.lnk` 快捷方式目标路径。
pub fn resolve_shortcut_target(lnk_path: &Path) -> Option<PathBuf> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let res = (|| -> Option<PathBuf> {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
            let persist: IPersistFile = link.cast().ok()?;
            let lnk_w = HSTRING::from(lnk_path.as_os_str());
            persist.Load(PCWSTR(lnk_w.as_ptr()), STGM_READ).ok()?;
            let mut buf = [0u16; 520];
            link.GetPath(&mut buf, std::ptr::null_mut(), 0).ok()?;
            let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
            if end == 0 {
                return None;
            }
            let s = String::from_utf16_lossy(&buf[..end]);
            Some(PathBuf::from(s))
        })();
        CoUninitialize();
        res
    }
}

/// 解析 `shell:AppsFolder` 条目的 `SHGDN_NORMAL` 名称及可用于启动的 AUMID。
pub fn shell_bind_test(shell_path: &str) -> bool {
    unsafe {
        let wide = HSTRING::from(shell_path);
        let mut pidl = std::ptr::null_mut();
        if SHParseDisplayName(PCWSTR(wide.as_ptr()), None, &mut pidl, 0, None).is_ok()
            && !pidl.is_null()
        {
            let res = SHBindToParent::<IShellFolder>(pidl, None);
            windows::Win32::System::Com::CoTaskMemFree(Some(pidl as *const c_void));
            return res.is_ok();
        }
        false
    }
}

pub fn lock_workstation() {
    extern "system" {
        fn LockWorkStation() -> i32;
    }
    unsafe {
        let _ = LockWorkStation();
    }
}

pub fn sleep_system() {
    unsafe {
        let _ = SetSuspendState(false, false, false);
    }
}

pub fn empty_recycle_bin() {
    unsafe {
        let _ = SHEmptyRecycleBinW(HWND::default(), PCWSTR::null(), 0);
    }
}

pub fn confirm_warning(title: &str, message: &str) -> bool {
    unsafe {
        let t = HSTRING::from(title);
        let m = HSTRING::from(message);
        MessageBoxW(
            HWND::default(),
            PCWSTR(m.as_ptr()),
            PCWSTR(t.as_ptr()),
            MB_YESNO | MB_ICONWARNING,
        ) == IDYES
    }
}

pub fn info_box(title: &str, message: &str) {
    unsafe {
        let t = HSTRING::from(title);
        let m = HSTRING::from(message);
        let _ = MessageBoxW(HWND::default(), PCWSTR(m.as_ptr()), PCWSTR(t.as_ptr()), MB_OK);
    }
}
