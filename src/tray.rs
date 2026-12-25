use crate::config::ConfigService;
use crate::native::icons::load_embedded_hicon;
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyIcon, DestroyMenu, GetCursorPos, SetForegroundWindow,
    TrackPopupMenuEx, HICON, MF_CHECKED, MF_SEPARATOR, MF_STRING, MF_UNCHECKED, TPM_LEFTALIGN,
    TPM_RETURNCMD, TPM_RIGHTBUTTON, WM_APP,
};

pub const WM_TRAY_CALLBACK: u32 = WM_APP + 200;

pub const CMD_TRAY_OPEN: usize = 1001;
pub const CMD_TRAY_TOGGLE_START: usize = 1002;
pub const CMD_TRAY_TOGGLE_TASKBAR: usize = 1003;
pub const CMD_TRAY_REFRESH: usize = 1004;
pub const CMD_TRAY_CONFIG_DIR: usize = 1005;
pub const CMD_TRAY_SETTINGS: usize = 1006;
pub const CMD_TRAY_EXIT: usize = 1007;

const APP_ICO_BYTES: &[u8] = include_bytes!("../assets/app.ico");

pub struct TrayIcon {
    hwnd: HWND,
    hicon: HICON,
    added: bool,
}

impl TrayIcon {
    pub fn add(hwnd: HWND) -> Self {
        let hicon = load_embedded_hicon(APP_ICO_BYTES, 32).unwrap_or_default();
        let mut data = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: 1,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            uCallbackMessage: WM_TRAY_CALLBACK,
            hIcon: hicon,
            ..Default::default()
        };
        let tip: Vec<u16> = "WinSearchX 桌面搜索 (Rust)".encode_utf16().collect();
        let len = tip.len().min(data.szTip.len() - 1);
        data.szTip[..len].copy_from_slice(&tip[..len]);

        let ok = unsafe { Shell_NotifyIconW(NIM_ADD, &data).as_bool() };
        Self {
            hwnd,
            hicon,
            added: ok,
        }
    }

    pub fn show_context_menu(&self, config: &ConfigService) -> usize {
        let cfg = config.get();
        unsafe {
            let Ok(hmenu) = CreatePopupMenu() else {
                return 0;
            };
            let _ = AppendMenuW(hmenu, MF_STRING, CMD_TRAY_OPEN, PCWSTR(HSTRING::from("打开搜索 (Win+S / Alt+S)").as_ptr()));
            let _ = AppendMenuW(
                hmenu,
                MF_STRING | if cfg.auto_takeover_system_search { MF_CHECKED } else { MF_UNCHECKED },
                CMD_TRAY_TOGGLE_START,
                PCWSTR(HSTRING::from("接管开始菜单搜索栏点击").as_ptr()),
            );
            let _ = AppendMenuW(
                hmenu,
                MF_STRING | if cfg.takeover_taskbar_search { MF_CHECKED } else { MF_UNCHECKED },
                CMD_TRAY_TOGGLE_TASKBAR,
                PCWSTR(HSTRING::from("接管任务栏搜索框点击").as_ptr()),
            );
            let _ = AppendMenuW(hmenu, MF_STRING, CMD_TRAY_REFRESH, PCWSTR(HSTRING::from("刷新应用索引").as_ptr()));
            let _ = AppendMenuW(hmenu, MF_STRING, CMD_TRAY_CONFIG_DIR, PCWSTR(HSTRING::from("打开配置目录").as_ptr()));
            let _ = AppendMenuW(hmenu, MF_STRING, CMD_TRAY_SETTINGS, PCWSTR(HSTRING::from("设置...").as_ptr()));
            let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, PCWSTR::null());
            let _ = AppendMenuW(hmenu, MF_STRING, CMD_TRAY_EXIT, PCWSTR(HSTRING::from("退出 WinSearchX").as_ptr()));

            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let _ = SetForegroundWindow(self.hwnd);
            let cmd = TrackPopupMenuEx(
                hmenu,
                (TPM_LEFTALIGN | TPM_RIGHTBUTTON | TPM_RETURNCMD).0,
                pt.x,
                pt.y,
                self.hwnd,
                None,
            );
            let _ = DestroyMenu(hmenu);
            cmd.0 as usize
        }
    }
}

impl Drop for TrayIcon {
    fn drop(&mut self) {
        if self.added {
            let data = NOTIFYICONDATAW {
                cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: self.hwnd,
                uID: 1,
                ..Default::default()
            };
            unsafe {
                let _ = Shell_NotifyIconW(NIM_DELETE, &data);
            }
        }
        if !self.hicon.0.is_null() {
            unsafe {
                let _ = DestroyIcon(self.hicon);
            }
        }
    }
}
