use crate::models::AppConfig;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};
use windows::core::{Interface, HSTRING, PCWSTR};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, IPersistFile, CLSCTX_INPROC_SERVER,
    COINIT_APARTMENTTHREADED,
};
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegOpenKeyExW, RegSetValueExW, HKEY,
    HKEY_CURRENT_USER, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ,
};
use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const APP_REG_NAME: &str = "WinSearchX";

/// 线程安全的配置持久化与启动项管理服务。
#[derive(Clone)]
pub struct ConfigService {
    dir: PathBuf,
    file_path: PathBuf,
    inner: Arc<RwLock<AppConfig>>,
}

impl ConfigService {
    pub fn load_default() -> Self {
        let dir = app_data_dir().join("WinSearchX");
        let file_path = dir.join("config.json");
        let cfg = load_from_path(&file_path);
        Self {
            dir,
            file_path,
            inner: Arc::new(RwLock::new(cfg)),
        }
    }

    pub fn load_from_dir(dir: PathBuf) -> Self {
        let file_path = dir.join("config.json");
        let cfg = load_from_path(&file_path);
        Self {
            dir,
            file_path,
            inner: Arc::new(RwLock::new(cfg)),
        }
    }

    pub fn config_dir(&self) -> &Path {
        &self.dir
    }

    pub fn get(&self) -> AppConfig {
        self.inner.read().unwrap().clone()
    }

    pub fn update<F: FnOnce(&mut AppConfig)>(&self, f: F) {
        {
            let mut guard = self.inner.write().unwrap();
            f(&mut guard);
        }
        self.save();
    }

    pub fn replace(&self, cfg: AppConfig) {
        {
            let mut guard = self.inner.write().unwrap();
            *guard = cfg;
        }
        self.save();
    }

    pub fn save(&self) {
        let snapshot = self.get();
        let _ = fs::create_dir_all(&self.dir);
        if let Ok(json) = serde_json::to_string_pretty(&snapshot) {
            let _ = fs::write(&self.file_path, json);
        }
    }

    /// 写入或删除 HKCU Run 开机自启项，并同步保存到配置。
    pub fn apply_startup_registry(&self, enable: bool) {
        let exe = std::env::current_exe().ok();
        unsafe {
            let subkey = HSTRING::from(RUN_KEY);
            let name = HSTRING::from(APP_REG_NAME);
            let mut hkey = HKEY::default();
            if enable {
                if let Some(exe_path) = exe {
                    if RegCreateKeyExW(
                        HKEY_CURRENT_USER,
                        PCWSTR(subkey.as_ptr()),
                        0,
                        None,
                        REG_OPTION_NON_VOLATILE,
                        KEY_SET_VALUE,
                        None,
                        &mut hkey,
                        None,
                    )
                    .is_ok()
                    {
                        let val = format!("\"{}\"", exe_path.display());
                        let wide: Vec<u16> = val.encode_utf16().chain(std::iter::once(0)).collect();
                        let bytes =
                            std::slice::from_raw_parts(wide.as_ptr() as *const u8, wide.len() * 2);
                        let _ = RegSetValueExW(
                            hkey,
                            PCWSTR(name.as_ptr()),
                            0,
                            REG_SZ,
                            Some(bytes),
                        );
                        let _ = RegCloseKey(hkey);
                    }
                }
            } else if RegOpenKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(subkey.as_ptr()),
                0,
                KEY_SET_VALUE,
                &mut hkey,
            )
            .is_ok()
            {
                let _ = RegDeleteValueW(hkey, PCWSTR(name.as_ptr()));
                let _ = RegCloseKey(hkey);
            }
        }
        self.update(|c| c.start_with_windows = enable);
    }

    /// 在开始菜单与桌面生成 WinSearchX 快捷方式。
    pub fn create_shortcuts(&self, create_desktop: bool) -> Result<PathBuf, String> {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let start_menu = app_data_dir()
            .join("Microsoft")
            .join("Windows")
            .join("Start Menu")
            .join("Programs");
        let _ = fs::create_dir_all(&start_menu);
        let start_lnk = start_menu.join("WinSearchX.lnk");
        create_lnk_file(&exe, &start_lnk)?;

        if create_desktop {
            if let Ok(profile) = std::env::var("USERPROFILE") {
                let desk_lnk = PathBuf::from(profile).join("Desktop").join("WinSearchX.lnk");
                let _ = create_lnk_file(&exe, &desk_lnk);
            }
        }
        Ok(start_lnk)
    }
}

fn load_from_path(path: &Path) -> AppConfig {
    let Ok(text) = fs::read_to_string(path) else {
        return AppConfig::default();
    };
    let clean = text.strip_prefix('\u{feff}').unwrap_or(&text);
    serde_json::from_str::<AppConfig>(clean).unwrap_or_default()
}

pub fn app_data_dir() -> PathBuf {
    std::env::var("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("."))
}

pub fn local_app_data_dir() -> PathBuf {
    std::env::var("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("."))
}

/// 写入崩溃/异常日志到 `%APPDATA%\WinSearchX\logs\error_YYYYMMDD.log`。
pub fn write_crash_log(msg: &str) {
    let log_dir = app_data_dir().join("WinSearchX").join("logs");
    let _ = fs::create_dir_all(&log_dir);
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let (y, m, d, hh, mm, ss) = unix_to_ymdhms(secs as i64 + 8 * 3600);
    let file = log_dir.join(format!("error_{y:04}{m:02}{d:02}.log"));
    let line = format!("[{hh:02}:{mm:02}:{ss:02}] {msg}\r\n\r\n");
    use std::io::Write;
    if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(file) {
        let _ = f.write_all(line.as_bytes());
    }
}

fn unix_to_ymdhms(unix_secs: i64) -> (i32, u32, u32, u32, u32, u32) {
    let days = unix_secs.div_euclid(86_400);
    let sod = unix_secs.rem_euclid(86_400);
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = y + i64::from(m <= 2);
    let hh = (sod / 3600) as u32;
    let mm = ((sod % 3600) / 60) as u32;
    let ss = (sod % 60) as u32;
    (y as i32, m as u32, d as u32, hh, mm, ss)
}

fn create_lnk_file(target_exe: &Path, lnk_path: &Path) -> Result<(), String> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let res = (|| -> windows::core::Result<()> {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            let target_w = HSTRING::from(target_exe.as_os_str());
            link.SetPath(PCWSTR(target_w.as_ptr()))?;
            link.SetDescription(PCWSTR(HSTRING::from("WinSearchX 纯原生桌面搜索").as_ptr()))?;
            if let Some(parent) = target_exe.parent() {
                let dir_w = HSTRING::from(parent.as_os_str());
                link.SetWorkingDirectory(PCWSTR(dir_w.as_ptr()))?;
            }
            link.SetIconLocation(PCWSTR(target_w.as_ptr()), 0)?;
            let persist: IPersistFile = link.cast()?;
            let out_w = HSTRING::from(lnk_path.as_os_str());
            persist.Save(PCWSTR(out_w.as_ptr()), true)?;
            Ok(())
        })();
        CoUninitialize();
        res.map_err(|e| e.to_string())
    }
}
