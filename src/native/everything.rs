use crate::native::win32;
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, FindWindowW, PeekMessageW,
    RegisterClassW, SendMessageW, TranslateMessage, CREATESTRUCTW, GWLP_USERDATA,
    GetWindowLongPtrW, MSG, MsgWaitForMultipleObjects, PM_REMOVE, QS_ALLINPUT, SetWindowLongPtrW,
    WINDOW_EX_STYLE, WINDOW_STYLE, WM_COPYDATA, WM_NCCREATE, WM_USER, WNDCLASSW,
};

const EVERYTHING_IPC_COPYDATAQUERYW: usize = 2;
const EVERYTHING_IPC_WM_QUERY_COMPLETE: usize = 0x8001;
const EVERYTHING_IPC_FOLDER: u32 = 0x0000_0001;
const EVERYTHING_IPC_IS_DB_LOADED: usize = 401;

const WINDOW_CLASSES: &[&str] = &[
    "EVERYTHING_TASKBAR_NOTIFICATION",
    "EVERYTHING_TASKBAR_NOTIFICATION_(1.5a)",
];

#[derive(Debug, Clone)]
pub struct EverythingHit {
    pub name: String,
    pub folder_path: String,
    pub is_folder: bool,
}

impl EverythingHit {
    pub fn full_path(&self) -> String {
        if self.folder_path.is_empty() {
            self.name.clone()
        } else {
            Path::new(&self.folder_path)
                .join(&self.name)
                .to_string_lossy()
                .to_string()
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct EverythingQueryResult {
    pub ipc_succeeded: bool,
    pub total_count: u32,
    pub hits: Vec<EverythingHit>,
}

static IPC_LOCK: OnceLock<Mutex<()>> = OnceLock::new();
static RECEIVER_CLASS_INIT: OnceLock<()> = OnceLock::new();

pub fn find_everything_window() -> HWND {
    for cls in WINDOW_CLASSES {
        let wide = HSTRING::from(*cls);
        if let Ok(hwnd) = unsafe { FindWindowW(PCWSTR(wide.as_ptr()), PCWSTR::null()) } {
            if !hwnd.0.is_null() {
                return hwnd;
            }
        }
    }
    HWND::default()
}

pub fn is_available() -> (bool, bool) {
    let hwnd = find_everything_window();
    if hwnd.0.is_null() {
        return (false, false);
    }
    let loaded =
        unsafe { SendMessageW(hwnd, WM_USER, WPARAM(EVERYTHING_IPC_IS_DB_LOADED), LPARAM(0)).0 != 0 };
    (true, loaded)
}

pub fn find_installed_everything_exe() -> Option<PathBuf> {
    let local = crate::config::local_app_data_dir();
    let candidates = [
        PathBuf::from(r"C:\Program Files\Everything\Everything.exe"),
        PathBuf::from(r"C:\Program Files (x86)\Everything\Everything.exe"),
        local.join("Everything").join("Everything.exe"),
    ];
    candidates.into_iter().find(|p| p.exists())
}

pub fn try_start_background() -> bool {
    let Some(exe) = find_installed_everything_exe() else {
        return false;
    };
    win32::shell_open(&exe.to_string_lossy(), Some("-startup"), false)
}

pub fn open_in_everything(query: &str) -> bool {
    let Some(exe) = find_installed_everything_exe() else {
        return false;
    };
    let safe = query.replace('"', "\\\"");
    let args = format!("-s \"{safe}\"");
    win32::shell_open(&exe.to_string_lossy(), Some(&args), false)
}

struct ReplyState {
    got_reply: bool,
    total_count: u32,
    hits: Vec<EverythingHit>,
}

unsafe extern "system" fn receiver_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_NCCREATE {
        let cs = &*(lparam.0 as *const CREATESTRUCTW);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    if msg == WM_COPYDATA {
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut ReplyState;
        if !ptr.is_null() {
            let cds = &*(lparam.0 as *const COPYDATASTRUCT);
            if cds.dwData == EVERYTHING_IPC_WM_QUERY_COMPLETE
                && !cds.lpData.is_null()
                && cds.cbData >= 28
            {
                parse_reply_list(cds.lpData as *const u8, cds.cbData as usize, &mut *ptr);
                (*ptr).got_reply = true;
                return LRESULT(1);
            }
        }
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

unsafe fn parse_reply_list(base: *const u8, total_bytes: usize, out: &mut ReplyState) {
    let read_u32 = |off: usize| -> u32 {
        let mut b = [0u8; 4];
        std::ptr::copy_nonoverlapping(base.add(off), b.as_mut_ptr(), 4);
        u32::from_le_bytes(b)
    };
    out.total_count = read_u32(8);
    let num_items = read_u32(20);
    let max_possible = total_bytes.saturating_sub(28) / 12;
    let count = (num_items as usize).min(max_possible);
    for i in 0..count {
        let item_off = 28 + i * 12;
        let flags = read_u32(item_off);
        let name_off = read_u32(item_off + 4) as usize;
        let path_off = read_u32(item_off + 8) as usize;
        let name = read_utf16_z(base, name_off, total_bytes);
        let path = read_utf16_z(base, path_off, total_bytes);
        if !name.is_empty() {
            out.hits.push(EverythingHit {
                name,
                folder_path: path,
                is_folder: (flags & EVERYTHING_IPC_FOLDER) != 0,
            });
        }
    }
}

unsafe fn read_utf16_z(base: *const u8, off: usize, total_bytes: usize) -> String {
    if off < 28 || off + 2 > total_bytes {
        return String::new();
    }
    let max_u16 = (total_bytes - off) / 2;
    let mut u16s = Vec::with_capacity(max_u16.min(260));
    for i in 0..max_u16 {
        let lo = *base.add(off + i * 2);
        let hi = *base.add(off + i * 2 + 1);
        let ch = u16::from_le_bytes([lo, hi]);
        if ch == 0 {
            break;
        }
        u16s.push(ch);
    }
    String::from_utf16_lossy(&u16s)
}

/// 通过 Win32 WM_COPYDATA 向 Everything IPC 发送检索请求。
pub fn query_with_meta(search_text: &str, max_results: usize, timeout_ms: u64) -> EverythingQueryResult {
    if search_text.trim().is_empty() {
        return EverythingQueryResult::default();
    }
    let ev_hwnd = find_everything_window();
    if ev_hwnd.0.is_null() {
        return EverythingQueryResult::default();
    }

    let _guard = IPC_LOCK.get_or_init(|| Mutex::new(())).lock().unwrap();

    unsafe {
        let hinst = GetModuleHandleW(None).unwrap_or_default();
        let class_name = HSTRING::from("WinSearchX_EverythingIpcReceiver");
        RECEIVER_CLASS_INIT.get_or_init(|| {
            let wc = WNDCLASSW {
                lpfnWndProc: Some(receiver_wndproc),
                hInstance: hinst.into(),
                lpszClassName: PCWSTR(class_name.as_ptr()),
                ..Default::default()
            };
            let _ = RegisterClassW(&wc);
        });

        let mut state = Box::new(ReplyState {
            got_reply: false,
            total_count: 0,
            hits: Vec::new(),
        });

        let Ok(receiver) = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            PCWSTR(class_name.as_ptr()),
            PCWSTR(class_name.as_ptr()),
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            HWND::default(),
            None,
            hinst,
            Some(&mut *state as *mut ReplyState as *const c_void),
        ) else {
            return EverythingQueryResult::default();
        };

        win32::allow_copy_data_message(receiver);

        let query_u16: Vec<u16> = search_text.encode_utf16().chain(std::iter::once(0)).collect();
        let total_size = 20 + query_u16.len() * 2;
        let mut buf = vec![0u8; total_size];
        buf[0..4].copy_from_slice(&(receiver.0 as usize as u32).to_le_bytes());
        buf[4..8].copy_from_slice(&(EVERYTHING_IPC_WM_QUERY_COMPLETE as u32).to_le_bytes());
        buf[8..12].copy_from_slice(&0u32.to_le_bytes());
        buf[12..16].copy_from_slice(&0u32.to_le_bytes());
        buf[16..20].copy_from_slice(&(max_results.clamp(1, 200) as u32).to_le_bytes());
        let str_bytes = std::slice::from_raw_parts(query_u16.as_ptr() as *const u8, query_u16.len() * 2);
        buf[20..].copy_from_slice(str_bytes);

        let cds = COPYDATASTRUCT {
            dwData: EVERYTHING_IPC_COPYDATAQUERYW,
            cbData: total_size as u32,
            lpData: buf.as_mut_ptr() as *mut c_void,
        };

        let ret = SendMessageW(
            ev_hwnd,
            WM_COPYDATA,
            WPARAM(receiver.0 as usize),
            LPARAM(&cds as *const COPYDATASTRUCT as isize),
        );

        if ret.0 != 0 && !state.got_reply {
            let start = Instant::now();
            let timeout = Duration::from_millis(timeout_ms);
            while !state.got_reply && start.elapsed() < timeout {
                let mut msg = MSG::default();
                while PeekMessageW(&mut msg, HWND::default(), 0, 0, PM_REMOVE).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                if !state.got_reply {
                    let remain = timeout
                        .saturating_sub(start.elapsed())
                        .as_millis()
                        .clamp(1, 15) as u32;
                    let _ = MsgWaitForMultipleObjects(None, false, remain, QS_ALLINPUT);
                }
            }
        }

        let _ = DestroyWindow(receiver);

        EverythingQueryResult {
            ipc_succeeded: state.got_reply,
            total_count: state.total_count,
            hits: state.hits,
        }
    }
}
