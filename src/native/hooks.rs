use crate::native::win32;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicIsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::Duration;
use windows::core::BSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
    COINIT_MULTITHREADED,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::UI::Accessibility::{
    CUIAutomation, IUIAutomation, IUIAutomationElement, SetWinEventHook, TreeScope_Descendants,
    UnhookWinEvent, HWINEVENTHOOK, UIA_AutomationIdPropertyId, UIA_ButtonControlTypeId,
    UIA_ControlTypePropertyId, UIA_EditControlTypeId,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_S, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, FindWindowExW, GetAncestor, PostMessageW, SetWindowsHookExW,
    UnhookWindowsHookEx, WindowFromPoint, EVENT_OBJECT_UNCLOAKED, EVENT_SYSTEM_FOREGROUND,
    GA_ROOT, HHOOK, KBDLLHOOKSTRUCT, MSLLHOOKSTRUCT, OBJID_WINDOW, WH_KEYBOARD_LL, WH_MOUSE_LL,
    WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS, WM_APP, WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_SYSKEYDOWN, WM_SYSKEYUP,
};
use windows::core::{HSTRING, PCWSTR};

/// 通知主窗口触发 Win+S / 任务栏搜索切换（CompactMinimal）。
pub const WM_WSX_TOGGLE_COMPACT: u32 = WM_APP + 101;
/// 通知主窗口由开始菜单搜索栏触发（关闭旧菜单后显示 StartMinimal）。
pub const WM_WSX_START_MENU_SEARCH: u32 = WM_APP + 102;
/// 通知主窗口应用索引已在后台刷新完成。
pub const WM_WSX_APPS_REFRESHED: u32 = WM_APP + 103;
/// 通知主窗口来自托盘/单实例切换。
pub const WM_WSX_OPEN_SETTINGS: u32 = WM_APP + 104;
/// 通知主窗口退出。
pub const WM_WSX_EXIT_APP: u32 = WM_APP + 105;

struct SharedRects {
    start_menu_hwnd: isize,
    start_search_rect: RECT,
    has_start_rect: bool,
    taskbar_rects: Vec<RECT>,
}

static TARGET_HWND: AtomicIsize = AtomicIsize::new(0);
static TAKEOVER_START_SEARCH: AtomicBool = AtomicBool::new(false);
static TAKEOVER_TASKBAR_SEARCH: AtomicBool = AtomicBool::new(false);
static SUPPRESS_NEXT_S_UP: AtomicBool = AtomicBool::new(false);
static SUPPRESS_NEXT_LBTN_UP: AtomicBool = AtomicBool::new(false);
static IS_REFINING_START: AtomicBool = AtomicBool::new(false);
static IS_REFRESHING_TB: AtomicBool = AtomicBool::new(false);
static LAST_TAKEOVER_TICK: AtomicI64 = AtomicI64::new(0);
static LAST_TB_REFRESH_TICK: AtomicI64 = AtomicI64::new(0);

static KB_HOOK: AtomicIsize = AtomicIsize::new(0);
static MOUSE_HOOK: AtomicIsize = AtomicIsize::new(0);
static EV_UNCLOAK: AtomicIsize = AtomicIsize::new(0);
static EV_FOREGROUND: AtomicIsize = AtomicIsize::new(0);

static RECTS: OnceLock<Mutex<SharedRects>> = OnceLock::new();

fn rects_lock() -> &'static Mutex<SharedRects> {
    RECTS.get_or_init(|| {
        Mutex::new(SharedRects {
            start_menu_hwnd: 0,
            start_search_rect: RECT::default(),
            has_start_rect: false,
            taskbar_rects: Vec::new(),
        })
    })
}

pub fn set_target_hwnd(hwnd: HWND) {
    TARGET_HWND.store(hwnd.0 as isize, Ordering::SeqCst);
}

/// 读取最近一次识别到的开始菜单搜索栏物理屏幕矩形。
pub fn get_last_start_search_rect() -> Option<RECT> {
    let g = rects_lock().lock().unwrap();
    if g.has_start_rect {
        Some(g.start_search_rect)
    } else {
        None
    }
}

pub fn get_cached_start_menu_hwnd() -> HWND {
    HWND(rects_lock().lock().unwrap().start_menu_hwnd as *mut _)
}

/// 安装或卸载 Win + S 低级键盘钩子（不影响 Win+Shift+S 截图）。
pub fn install_win_s_hook(enable: bool) {
    uninstall_win_s_hook();
    if !enable {
        return;
    }
    unsafe {
        let hmod = GetModuleHandleW(None).unwrap_or_default();
        if let Ok(hhook) = SetWindowsHookExW(WH_KEYBOARD_LL, Some(kb_hook_proc), hmod, 0) {
            KB_HOOK.store(hhook.0 as isize, Ordering::SeqCst);
        }
    }
}

pub fn uninstall_win_s_hook() {
    let raw = KB_HOOK.swap(0, Ordering::SeqCst);
    if raw != 0 {
        unsafe {
            let _ = UnhookWindowsHookEx(HHOOK(raw as *mut _));
        }
    }
}

/// 安装或卸载开始菜单搜索栏与任务栏原生搜索点击拦截器。
pub fn install_search_interceptors(takeover_start: bool, takeover_taskbar: bool) {
    TAKEOVER_START_SEARCH.store(takeover_start, Ordering::SeqCst);
    TAKEOVER_TASKBAR_SEARCH.store(takeover_taskbar, Ordering::SeqCst);

    if !takeover_start && !takeover_taskbar {
        uninstall_search_interceptors();
        return;
    }

    unsafe {
        if EV_UNCLOAK.load(Ordering::SeqCst) == 0 {
            let h = SetWinEventHook(
                EVENT_OBJECT_UNCLOAKED,
                EVENT_OBJECT_UNCLOAKED,
                None,
                Some(win_event_proc),
                0,
                0,
                WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
            );
            EV_UNCLOAK.store(h.0 as isize, Ordering::SeqCst);
        }
        if EV_FOREGROUND.load(Ordering::SeqCst) == 0 {
            let h = SetWinEventHook(
                EVENT_SYSTEM_FOREGROUND,
                EVENT_SYSTEM_FOREGROUND,
                None,
                Some(win_event_proc),
                0,
                0,
                WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
            );
            EV_FOREGROUND.store(h.0 as isize, Ordering::SeqCst);
        }
        if MOUSE_HOOK.load(Ordering::SeqCst) == 0 {
            let hmod = GetModuleHandleW(None).unwrap_or_default();
            if let Ok(hhook) = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_hook_proc), hmod, 0) {
                MOUSE_HOOK.store(hhook.0 as isize, Ordering::SeqCst);
            }
        }
    }

    if takeover_taskbar {
        trigger_refresh_taskbar_rects(true);
    }
    if takeover_start {
        let sm = win32::find_start_menu_core_window();
        if !sm.0.is_null() {
            rects_lock().lock().unwrap().start_menu_hwnd = sm.0 as isize;
            trigger_refine_start_rect(sm);
        }
    }
}

pub fn uninstall_search_interceptors() {
    let mh = MOUSE_HOOK.swap(0, Ordering::SeqCst);
    if mh != 0 {
        unsafe {
            let _ = UnhookWindowsHookEx(HHOOK(mh as *mut _));
        }
    }
    let e1 = EV_UNCLOAK.swap(0, Ordering::SeqCst);
    if e1 != 0 {
        unsafe {
            let _ = UnhookWinEvent(HWINEVENTHOOK(e1 as *mut _));
        }
    }
    let e2 = EV_FOREGROUND.swap(0, Ordering::SeqCst);
    if e2 != 0 {
        unsafe {
            let _ = UnhookWinEvent(HWINEVENTHOOK(e2 as *mut _));
        }
    }
}

pub fn uninstall_all() {
    uninstall_search_interceptors();
    uninstall_win_s_hook();
}

#[inline]
fn is_key_down(vk: u16) -> bool {
    (unsafe { GetAsyncKeyState(vk as i32) } as u16 & 0x8000) != 0
}

unsafe extern "system" fn kb_hook_proc(ncode: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if ncode >= 0 {
        let info = &*(lparam.0 as *const KBDLLHOOKSTRUCT);
        let msg = wparam.0 as u32;
        if info.vkCode == VK_S.0 as u32 {
            if msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN {
                let win_down = is_key_down(VK_LWIN.0) || is_key_down(VK_RWIN.0);
                let other_mod = is_key_down(VK_CONTROL.0)
                    || is_key_down(VK_MENU.0)
                    || is_key_down(VK_SHIFT.0);
                if win_down && !other_mod {
                    SUPPRESS_NEXT_S_UP.store(true, Ordering::SeqCst);
                    win32::send_mask_key();
                    let hwnd = HWND(TARGET_HWND.load(Ordering::SeqCst) as *mut _);
                    if !hwnd.0.is_null() {
                        let _ = PostMessageW(hwnd, WM_WSX_TOGGLE_COMPACT, WPARAM(0), LPARAM(0));
                    }
                    return LRESULT(1);
                }
            } else if (msg == WM_KEYUP || msg == WM_SYSKEYUP)
                && SUPPRESS_NEXT_S_UP.swap(false, Ordering::SeqCst)
            {
                return LRESULT(1);
            }
        }
    }
    CallNextHookEx(HHOOK(KB_HOOK.load(Ordering::SeqCst) as *mut _), ncode, wparam, lparam)
}

unsafe extern "system" fn win_event_proc(
    _hook: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    id_object: i32,
    _id_child: i32,
    _thread: u32,
    _time: u32,
) {
    if event == EVENT_OBJECT_UNCLOAKED {
        if !TAKEOVER_START_SEARCH.load(Ordering::SeqCst)
            || id_object != OBJID_WINDOW.0
            || hwnd.0.is_null()
        {
            return;
        }
        let cached = rects_lock().lock().unwrap().start_menu_hwnd;
        let is_sm = hwnd.0 as isize == cached
            || (win32::get_window_class_name(hwnd) == "Windows.UI.Core.CoreWindow"
                && win32::get_window_process_name(hwnd)
                    .is_some_and(|n| n.eq_ignore_ascii_case("StartMenuExperienceHost.exe")));
        if is_sm {
            rects_lock().lock().unwrap().start_menu_hwnd = hwnd.0 as isize;
            trigger_refine_start_rect(hwnd);
        }
        return;
    }

    if event == EVENT_SYSTEM_FOREGROUND {
        if TAKEOVER_TASKBAR_SEARCH.load(Ordering::SeqCst) {
            trigger_refresh_taskbar_rects(false);
        }
        if !TAKEOVER_START_SEARCH.load(Ordering::SeqCst) {
            return;
        }
        if let Some(proc_name) = win32::get_window_process_name(hwnd) {
            if !proc_name.eq_ignore_ascii_case("StartMenuExperienceHost.exe")
                && !proc_name.eq_ignore_ascii_case("SearchHost.exe")
                && !proc_name.eq_ignore_ascii_case("explorer.exe")
            {
                return;
            }
        } else {
            return;
        }
        let mut sm = HWND(rects_lock().lock().unwrap().start_menu_hwnd as *mut _);
        if sm.0.is_null() {
            sm = win32::find_start_menu_core_window();
            if !sm.0.is_null() {
                rects_lock().lock().unwrap().start_menu_hwnd = sm.0 as isize;
            }
        }
        if !sm.0.is_null() {
            trigger_refine_start_rect(sm);
        }
    }
}

unsafe extern "system" fn mouse_hook_proc(ncode: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if ncode >= 0 {
        let msg = wparam.0 as u32;
        if msg == WM_LBUTTONDOWN {
            let ms = &*(lparam.0 as *const MSLLHOOKSTRUCT);
            let (sm_hwnd, start_rect, has_start, tb_rects) = {
                let g = rects_lock().lock().unwrap();
                (
                    HWND(g.start_menu_hwnd as *mut _),
                    g.start_search_rect,
                    g.has_start_rect,
                    g.taskbar_rects.clone(),
                )
            };

            if TAKEOVER_START_SEARCH.load(Ordering::SeqCst)
                && has_start
                && !sm_hwnd.0.is_null()
                && win32::is_window_uncloaked(sm_hwnd)
                && pt_in_rect(ms.pt, start_rect)
            {
                let now = GetTickCount64() as i64;
                if now - LAST_TAKEOVER_TICK.load(Ordering::SeqCst) >= 400 {
                    LAST_TAKEOVER_TICK.store(now, Ordering::SeqCst);
                    SUPPRESS_NEXT_LBTN_UP.store(true, Ordering::SeqCst);
                    let target = HWND(TARGET_HWND.load(Ordering::SeqCst) as *mut _);
                    if !target.0.is_null() {
                        let _ = PostMessageW(target, WM_WSX_START_MENU_SEARCH, WPARAM(0), LPARAM(0));
                    }
                    return LRESULT(1);
                }
            }

            if TAKEOVER_TASKBAR_SEARCH.load(Ordering::SeqCst) && !tb_rects.is_empty() {
                let hit = tb_rects.iter().any(|&r| pt_in_rect(ms.pt, r));
                if hit && is_point_on_taskbar(ms.pt) {
                    let now = GetTickCount64() as i64;
                    if now - LAST_TAKEOVER_TICK.load(Ordering::SeqCst) >= 400 {
                        LAST_TAKEOVER_TICK.store(now, Ordering::SeqCst);
                        SUPPRESS_NEXT_LBTN_UP.store(true, Ordering::SeqCst);
                        let target = HWND(TARGET_HWND.load(Ordering::SeqCst) as *mut _);
                        if !target.0.is_null() {
                            let _ = PostMessageW(target, WM_WSX_TOGGLE_COMPACT, WPARAM(0), LPARAM(0));
                        }
                        return LRESULT(1);
                    }
                }
            }
        } else if msg == WM_LBUTTONUP && SUPPRESS_NEXT_LBTN_UP.swap(false, Ordering::SeqCst) {
            return LRESULT(1);
        }
    }
    CallNextHookEx(HHOOK(MOUSE_HOOK.load(Ordering::SeqCst) as *mut _), ncode, wparam, lparam)
}

#[inline]
fn pt_in_rect(pt: POINT, r: RECT) -> bool {
    pt.x >= r.left && pt.x <= r.right && pt.y >= r.top && pt.y <= r.bottom
}

fn is_point_on_taskbar(pt: POINT) -> bool {
    unsafe {
        let under = WindowFromPoint(pt);
        if under.0.is_null() {
            return false;
        }
        let top = GetAncestor(under, GA_ROOT);
        let check = if top.0.is_null() { under } else { top };
        let cls = win32::get_window_class_name(check);
        cls == "Shell_TrayWnd" || cls == "Shell_SecondaryTrayWnd"
    }
}

fn trigger_refine_start_rect(sm_hwnd: HWND) {
    if sm_hwnd.0.is_null() {
        return;
    }
    if IS_REFINING_START
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return;
    }
    let raw = sm_hwnd.0 as isize;
    thread::spawn(move || {
        let hwnd = HWND(raw as *mut _);
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let mut has_prev = false;
            let mut prev = RECT::default();
            for _ in 0..13 {
                thread::sleep(Duration::from_millis(60));
                if !win32::is_window_uncloaked(hwnd) {
                    if has_prev {
                        break;
                    }
                    continue;
                }
                if let Some(cur) = read_start_search_rect_uia(hwnd) {
                    {
                        let mut g = rects_lock().lock().unwrap();
                        if g.start_menu_hwnd == raw {
                            g.start_search_rect = cur;
                            g.has_start_rect = true;
                        }
                    }
                    if has_prev
                        && (cur.top - prev.top).abs() <= 2
                        && (cur.left - prev.left).abs() <= 2
                        && (cur.right - prev.right).abs() <= 2
                    {
                        break;
                    }
                    prev = cur;
                    has_prev = true;
                }
            }
            CoUninitialize();
        }
        IS_REFINING_START.store(false, Ordering::SeqCst);
    });
}

fn trigger_refresh_taskbar_rects(force: bool) {
    let now = unsafe { GetTickCount64() } as i64;
    if !force && now - LAST_TB_REFRESH_TICK.load(Ordering::SeqCst) < 3000 {
        return;
    }
    if IS_REFRESHING_TB
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return;
    }
    LAST_TB_REFRESH_TICK.store(now, Ordering::SeqCst);

    thread::spawn(move || {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let mut list = Vec::new();
            for cls_name in ["Shell_TrayWnd", "Shell_SecondaryTrayWnd"] {
                let cls = HSTRING::from(cls_name);
                let mut tray = HWND::default();
                loop {
                    tray = FindWindowExW(HWND::default(), tray, PCWSTR(cls.as_ptr()), PCWSTR::null())
                        .unwrap_or_default();
                    if tray.0.is_null() {
                        break;
                    }
                    if let Some(r) = read_taskbar_search_rect_uia(tray) {
                        list.push(r);
                    }
                }
            }
            rects_lock().lock().unwrap().taskbar_rects = list;
            CoUninitialize();
        }
        IS_REFRESHING_TB.store(false, Ordering::SeqCst);
    });
}

unsafe fn create_uia() -> Option<IUIAutomation> {
    CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).ok()
}

unsafe fn read_start_search_rect_uia(hwnd: HWND) -> Option<RECT> {
    let uia = create_uia()?;
    let root = uia.ElementFromHandle(hwnd).ok()?;
    let cond = uia
        .CreatePropertyCondition(
            UIA_AutomationIdPropertyId,
            &windows::core::VARIANT::from("SearchBoxToggleButton"),
        )
        .ok()?;
    let target = root.FindFirst(TreeScope_Descendants, &cond).ok();
    let el = if let Some(found) = target {
        found
    } else {
        find_descendant_by_name(&uia, &root, &["搜索", "Search"], 60)?
    };
    let r = el.CurrentBoundingRectangle().ok()?;
    let w = r.right - r.left;
    let h = r.bottom - r.top;
    if (120..=2400).contains(&w) && (20..=140).contains(&h) {
        Some(RECT {
            left: r.left,
            top: r.top - 2,
            right: r.right,
            bottom: r.bottom + 2,
        })
    } else {
        None
    }
}

unsafe fn read_taskbar_search_rect_uia(tray: HWND) -> Option<RECT> {
    let uia = create_uia()?;
    let root = uia.ElementFromHandle(tray).ok()?;
    for aid in ["SearchButton", "SearchBox"] {
        if let Ok(cond) = uia.CreatePropertyCondition(
            UIA_AutomationIdPropertyId,
            &windows::core::VARIANT::from(aid),
        ) {
            if let Ok(el) = root.FindFirst(TreeScope_Descendants, &cond) {
                if let Ok(r) = el.CurrentBoundingRectangle() {
                    let w = r.right - r.left;
                    let h = r.bottom - r.top;
                    if (24..=520).contains(&w) && (20..=90).contains(&h) {
                        return Some(r);
                    }
                }
            }
        }
    }

    let c1 = uia
        .CreatePropertyCondition(
            UIA_ControlTypePropertyId,
            &windows::core::VARIANT::from(UIA_ButtonControlTypeId.0),
        )
        .ok()?;
    let c2 = uia
        .CreatePropertyCondition(
            UIA_ControlTypePropertyId,
            &windows::core::VARIANT::from(UIA_EditControlTypeId.0),
        )
        .ok()?;
    let or_cond = uia.CreateOrCondition(&c1, &c2).ok()?;
    let arr = root.FindAll(TreeScope_Descendants, &or_cond).ok()?;
    let count = arr.Length().ok()?;
    for i in 0..count {
        let Ok(el) = arr.GetElement(i) else { continue };
        let aid = el
            .CurrentAutomationId()
            .unwrap_or_else(|_| BSTR::default())
            .to_string();
        if aid.eq_ignore_ascii_case("StartButton") || aid.starts_with("Appid:") {
            continue;
        }
        let name = el
            .CurrentName()
            .unwrap_or_else(|_| BSTR::default())
            .to_string();
        let low = name.to_lowercase();
        if low == "搜索"
            || low == "search"
            || low.contains("键入要搜索")
            || low.contains("type here to search")
        {
            if let Ok(r) = el.CurrentBoundingRectangle() {
                let w = r.right - r.left;
                let h = r.bottom - r.top;
                if (24..=520).contains(&w) && (20..=90).contains(&h) {
                    return Some(r);
                }
            }
        }
    }
    None
}

unsafe fn find_descendant_by_name(
    uia: &IUIAutomation,
    root: &IUIAutomationElement,
    needles: &[&str],
    limit: usize,
) -> Option<IUIAutomationElement> {
    let walker = uia.ControlViewWalker().ok()?;
    let mut queue = std::collections::VecDeque::new();
    queue.push_back(root.clone());
    let mut visited = 0usize;
    while let Some(el) = queue.pop_front() {
        visited += 1;
        if visited > limit {
            break;
        }
        let name = el
            .CurrentName()
            .unwrap_or_else(|_| BSTR::default())
            .to_string();
        let low = name.to_lowercase();
        if needles.iter().any(|n| low.contains(&n.to_lowercase())) {
            return Some(el);
        }
        if let Ok(mut child) = walker.GetFirstChildElement(&el) {
            while visited + queue.len() < limit + 20 {
                queue.push_back(child.clone());
                match walker.GetNextSiblingElement(&child) {
                    Ok(next) => child = next,
                    Err(_) => break,
                }
            }
        }
    }
    None
}
