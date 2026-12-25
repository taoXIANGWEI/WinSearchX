#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::sync::Arc;
use std::thread;
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HWND, LPARAM, WAIT_OBJECT_0, WPARAM};
use windows::Win32::System::Threading::{
    CreateEventW, CreateMutexW, OpenEventW, SetEvent, WaitForSingleObject, EVENT_MODIFY_STATE,
    INFINITE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, PostMessageW, TranslateMessage, MSG,
};
use winsearchx::config::{write_crash_log, ConfigService};
use winsearchx::engine::SearchEngine;
use winsearchx::history::HistoryService;
use winsearchx::native::hooks::{WM_WSX_EXIT_APP, WM_WSX_OPEN_SETTINGS, WM_WSX_TOGGLE_COMPACT};
use winsearchx::native::icons::IconService;
use winsearchx::native::win32;
use winsearchx::providers::apps::AppSearchProvider;
use winsearchx::providers::commands::SystemCallbacks;
use winsearchx::providers::files::FileSearchProvider;
use winsearchx::ui::main_window::MainWindow;

const SINGLE_INSTANCE_MUTEX: &str = "WinSearchX_SingleInstance_Mutex";
const TOGGLE_EVENT_NAME: &str = "WinSearchX_ToggleEvent";

fn main() {
    std::panic::set_hook(Box::new(|info| {
        write_crash_log(&format!("PANIC: {info}"));
    }));

    // 必须最先设置 PerMonitorV2 DPI 感知
    win32::enable_per_monitor_dpi_v2();

    // 单实例控制（若带 --wait-restart 参数，等待旧进程释放互斥锁最多 3 秒）
    let wait_restart = std::env::args().any(|a| a == "--wait-restart");
    let mutex_name = HSTRING::from(SINGLE_INSTANCE_MUTEX);
    let event_name = HSTRING::from(TOGGLE_EVENT_NAME);
    let mut h_mutex = unsafe { CreateMutexW(None, true, PCWSTR(mutex_name.as_ptr())) };
    let mut already_exists = unsafe { GetLastError() == ERROR_ALREADY_EXISTS };
    if already_exists && wait_restart {
        for _ in 0..30 {
            if let Ok(m) = h_mutex {
                unsafe {
                    let _ = CloseHandle(m);
                }
            }
            thread::sleep(std::time::Duration::from_millis(100));
            h_mutex = unsafe { CreateMutexW(None, true, PCWSTR(mutex_name.as_ptr())) };
            already_exists = unsafe { GetLastError() == ERROR_ALREADY_EXISTS };
            if !already_exists {
                break;
            }
        }
    }
    if already_exists {
        unsafe {
            if let Ok(evt) = OpenEventW(EVENT_MODIFY_STATE, false, PCWSTR(event_name.as_ptr())) {
                let _ = SetEvent(evt);
                let _ = CloseHandle(evt);
            }
            if let Ok(m) = h_mutex {
                let _ = CloseHandle(m);
            }
        }
        return;
    }

    let h_toggle = unsafe { CreateEventW(None, false, false, PCWSTR(event_name.as_ptr())) }.ok();

    let config = ConfigService::load_default();
    let history = HistoryService::new(config.clone());
    let icons = IconService::new();
    let apps = AppSearchProvider::new(history.clone(), Vec::new());
    let files = FileSearchProvider::new(config.clone(), history.clone());

    // 先构造可延迟绑定 HWND 的系统命令回调
    let target_hwnd = Arc::new(std::sync::atomic::AtomicIsize::new(0));
    let th_settings = target_hwnd.clone();
    let th_exit = target_hwnd.clone();
    let apps_for_cb = apps.clone();

    let callbacks = SystemCallbacks {
        open_settings: Arc::new(move || {
            let raw = th_settings.load(std::sync::atomic::Ordering::SeqCst);
            if raw != 0 {
                unsafe {
                    let _ = PostMessageW(HWND(raw as *mut _), WM_WSX_OPEN_SETTINGS, WPARAM(0), LPARAM(0));
                }
            }
            true
        }),
        refresh_apps: Arc::new(move || {
            let a = apps_for_cb.clone();
            thread::spawn(move || a.refresh_index());
            true
        }),
        exit_app: Arc::new(move || {
            let raw = th_exit.load(std::sync::atomic::Ordering::SeqCst);
            if raw != 0 {
                unsafe {
                    let _ = PostMessageW(HWND(raw as *mut _), WM_WSX_EXIT_APP, WPARAM(0), LPARAM(0));
                }
            }
            true
        }),
    };

    let engine = SearchEngine::new(apps, files, config.clone(), history.clone(), callbacks);
    let Some(main_hwnd) = MainWindow::create(config, history, engine, icons) else {
        write_crash_log("Failed to create MainWindow");
        return;
    };
    target_hwnd.store(main_hwnd.0 as isize, std::sync::atomic::Ordering::SeqCst);

    // 单实例唤醒监听线程
    if let Some(evt) = h_toggle {
        let evt_raw = evt.0 as isize;
        let hwnd_raw = main_hwnd.0 as isize;
        thread::spawn(move || loop {
            let res = unsafe {
                WaitForSingleObject(windows::Win32::Foundation::HANDLE(evt_raw as *mut _), INFINITE)
            };
            if res == WAIT_OBJECT_0 {
                unsafe {
                    let _ = PostMessageW(HWND(hwnd_raw as *mut _), WM_WSX_TOGGLE_COMPACT, WPARAM(0), LPARAM(0));
                }
            } else {
                break;
            }
        });
    }

    // 标准 Win32 消息循环（隐藏态 0% CPU）
    unsafe {
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, HWND::default(), 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        if let Some(evt) = h_toggle {
            let _ = CloseHandle(evt);
        }
        if let Ok(m) = h_mutex {
            let _ = CloseHandle(m);
        }
    }
}
