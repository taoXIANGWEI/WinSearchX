use crate::config::{app_data_dir, local_app_data_dir};
use crate::history::{format_relative_time_ticks, current_utc_dotnet_ticks, HistoryService};
use crate::models::{SearchAction, SearchCategory, SearchResult};
use crate::native::win32;
use crate::pinyin;
use std::collections::HashSet;
use std::fs;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::thread;
use std::time::{Duration, Instant};
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, ReadDirectoryChangesW, FILE_FLAG_BACKUP_SEMANTICS, FILE_LIST_DIRECTORY,
    FILE_NOTIFY_CHANGE_CREATION, FILE_NOTIFY_CHANGE_DIR_NAME, FILE_NOTIFY_CHANGE_FILE_NAME,
    FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
    OPEN_EXISTING,
};
use windows::Win32::System::Com::{
    CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT_APARTMENTTHREADED,
};
use windows::Win32::UI::Shell::{
    Common::STRRET, IEnumIDList, IShellFolder, SHBindToObject, SHGetDesktopFolder,
    SHParseDisplayName, StrRetToBufW, SHCONTF_NONFOLDERS, SHGDN_FORPARSING, SHGDN_NORMAL,
};

const EXCLUDED_KEYWORDS: &[&str] = &[
    "uninstall",
    "卸载",
    "unins0",
    "readme",
    "帮助",
    "help",
    "documentation",
    "manual",
];

const EXEC_EXTS: &[&str] = &["exe", "msc", "appref-ms"];

#[derive(Clone)]
struct AppEntry {
    id: String,
    name: String,
    initials: String,
    launch_target: String,
    display_path: Option<String>,
    is_uwp: bool,
    has_local_file: bool,
}

/// 已安装应用搜索提供器：支持开始菜单/桌面快捷方式、shell:AppsFolder UWP 应用与实时目录监听。
#[derive(Clone)]
pub struct AppSearchProvider {
    history: HistoryService,
    extra_watch_roots: Arc<Vec<PathBuf>>,
    entries: Arc<RwLock<Vec<AppEntry>>>,
    indexed: Arc<AtomicBool>,
    watchers_started: Arc<AtomicBool>,
    disposed: Arc<AtomicBool>,
    refreshing: Arc<AtomicBool>,
    pending_refresh: Arc<AtomicBool>,
    last_indexed_ticks: Arc<AtomicI64>,
    last_change_ms: Arc<AtomicI64>,
    on_refreshed: Arc<Mutex<Option<Arc<dyn Fn() + Send + Sync>>>>,
}

impl AppSearchProvider {
    pub fn new(history: HistoryService, extra_watch_roots: Vec<PathBuf>) -> Self {
        Self {
            history,
            extra_watch_roots: Arc::new(extra_watch_roots),
            entries: Arc::new(RwLock::new(Vec::new())),
            indexed: Arc::new(AtomicBool::new(false)),
            watchers_started: Arc::new(AtomicBool::new(false)),
            disposed: Arc::new(AtomicBool::new(false)),
            refreshing: Arc::new(AtomicBool::new(false)),
            pending_refresh: Arc::new(AtomicBool::new(false)),
            last_indexed_ticks: Arc::new(AtomicI64::new(0)),
            last_change_ms: Arc::new(AtomicI64::new(0)),
            on_refreshed: Arc::new(Mutex::new(None)),
        }
    }

    pub fn set_on_refreshed(&self, cb: Arc<dyn Fn() + Send + Sync>) {
        *self.on_refreshed.lock().unwrap() = Some(cb);
    }

    pub fn dispose(&self) {
        self.disposed.store(true, Ordering::SeqCst);
    }

    pub fn indexed_count(&self) -> usize {
        self.entries.read().unwrap().len()
    }

    /// 同步重建应用索引。
    pub fn refresh_index(&self) {
        if self.disposed.load(Ordering::SeqCst) {
            return;
        }
        let mut list = Vec::new();
        let mut seen_names = HashSet::new();
        let mut seen_paths = HashSet::new();
        let mut seen_targets = HashSet::new();

        // 1. 开始菜单目录（递归）+ 额外监听目录
        let mut start_roots = vec![
            app_data_dir().join("Microsoft").join("Windows").join("Start Menu"),
            PathBuf::from(
                std::env::var("ProgramData").unwrap_or_else(|_| r"C:\ProgramData".to_string()),
            )
            .join("Microsoft")
            .join("Windows")
            .join("Start Menu"),
        ];
        start_roots.extend(self.extra_watch_roots.iter().cloned());
        for root in &start_roots {
            scan_shortcuts_dir(
                root,
                true,
                false,
                &mut list,
                &mut seen_names,
                &mut seen_paths,
                &mut seen_targets,
            );
        }

        // 2. 桌面快捷方式（仅收录指向真实可执行程序的 .lnk）
        let mut desktop_roots = Vec::new();
        if let Ok(profile) = std::env::var("USERPROFILE") {
            desktop_roots.push(PathBuf::from(profile).join("Desktop"));
        }
        if let Ok(pub_dir) = std::env::var("PUBLIC") {
            desktop_roots.push(PathBuf::from(pub_dir).join("Desktop"));
        }
        for desk in &desktop_roots {
            scan_shortcuts_dir(
                desk,
                false,
                true,
                &mut list,
                &mut seen_names,
                &mut seen_paths,
                &mut seen_targets,
            );
        }

        // 3. shell:AppsFolder 枚举 UWP / 商店应用
        for uwp in enumerate_apps_folder() {
            if is_noise_entry(&uwp.name) {
                continue;
            }
            if !seen_names.insert(uwp.name.to_lowercase()) {
                continue;
            }
            list.push(uwp);
        }

        *self.entries.write().unwrap() = list;
        self.indexed.store(true, Ordering::SeqCst);
        self.last_indexed_ticks
            .store(current_utc_dotnet_ticks(), Ordering::SeqCst);

        if let Some(cb) = self.on_refreshed.lock().unwrap().clone() {
            cb();
        }
    }

    pub fn refresh_if_stale(&self, min_interval: Duration) {
        if self.disposed.load(Ordering::SeqCst) || !self.indexed.load(Ordering::SeqCst) {
            return;
        }
        let last = self.last_indexed_ticks.load(Ordering::SeqCst);
        let now = current_utc_dotnet_ticks();
        if last > 0 && (now - last) < (min_interval.as_nanos() as i64 / 100) {
            return;
        }
        let this = self.clone();
        thread::spawn(move || this.trigger_background_refresh());
    }

    /// 启动后台实时目录监听（ReadDirectoryChangesW + 1200ms 防抖）。
    pub fn start_auto_watch(&self) {
        if self
            .watchers_started
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return;
        }

        let mut watch_dirs: Vec<(PathBuf, bool)> = vec![
            (
                app_data_dir().join("Microsoft").join("Windows").join("Start Menu"),
                true,
            ),
            (
                PathBuf::from(
                    std::env::var("ProgramData").unwrap_or_else(|_| r"C:\ProgramData".to_string()),
                )
                .join("Microsoft")
                .join("Windows")
                .join("Start Menu"),
                true,
            ),
            (local_app_data_dir().join("Packages"), false),
        ];
        if let Ok(profile) = std::env::var("USERPROFILE") {
            watch_dirs.push((PathBuf::from(profile).join("Desktop"), false));
        }
        if let Ok(pub_dir) = std::env::var("PUBLIC") {
            watch_dirs.push((PathBuf::from(pub_dir).join("Desktop"), false));
        }
        for extra in self.extra_watch_roots.iter() {
            watch_dirs.push((extra.clone(), true));
        }

        let epoch = Instant::now();

        // 防抖刷新工作线程
        {
            let this = self.clone();
            thread::spawn(move || {
                while !this.disposed.load(Ordering::SeqCst) {
                    let pending_at = this.last_change_ms.load(Ordering::SeqCst);
                    if pending_at > 0 {
                        let now_ms = epoch.elapsed().as_millis() as i64 + 1;
                        if now_ms - pending_at >= 1200 {
                            this.last_change_ms.store(0, Ordering::SeqCst);
                            this.trigger_background_refresh();
                        }
                    }
                    thread::sleep(Duration::from_millis(250));
                }
            });
        }

        // 每个目录启动一个轻量的 ReadDirectoryChangesW 阻塞等待线程
        for (dir, recursive) in watch_dirs {
            if !dir.is_dir() {
                continue;
            }
            let disposed = self.disposed.clone();
            let last_change = self.last_change_ms.clone();
            thread::spawn(move || {
                watch_directory_loop(&dir, recursive, disposed, last_change, epoch);
            });
        }
    }

    fn trigger_background_refresh(&self) {
        self.pending_refresh.store(true, Ordering::SeqCst);
        if self
            .refreshing
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return;
        }
        while !self.disposed.load(Ordering::SeqCst) && self.pending_refresh.swap(false, Ordering::SeqCst)
        {
            self.refresh_index();
            if self.pending_refresh.load(Ordering::SeqCst) {
                thread::sleep(Duration::from_millis(250));
            }
        }
        self.refreshing.store(false, Ordering::SeqCst);
    }

    pub fn search(&self, query: &str) -> Vec<SearchResult> {
        if !self.indexed.load(Ordering::SeqCst) {
            self.refresh_index();
        }
        if query.trim().is_empty() {
            return Vec::new();
        }
        let guard = self.entries.read().unwrap();
        let mut out = Vec::new();
        for e in guard.iter() {
            let mut score = pinyin::match_score(query, &e.name, Some(&e.initials), None);
            if score <= 0 {
                continue;
            }
            score += self.history.get_launch_boost(&e.id);
            if !e.is_uwp {
                score += 18;
            }
            out.push(self.to_result(e, score, String::new()));
        }
        out
    }

    pub fn get_popular_apps(&self, max_count: usize) -> Vec<SearchResult> {
        if !self.indexed.load(Ordering::SeqCst) {
            self.refresh_index();
        }
        let hidden = self.history.hidden_recent_set();
        let guard = self.entries.read().unwrap();
        let mut ranked: Vec<(&AppEntry, i32)> = guard
            .iter()
            .filter(|e| !hidden.contains(&e.id))
            .map(|e| (e, self.history.get_launch_boost(&e.id)))
            .collect();
        ranked.sort_by(|a, b| {
            b.1.cmp(&a.1)
                .then_with(|| a.0.is_uwp.cmp(&b.0.is_uwp))
                .then_with(|| a.0.name.len().cmp(&b.0.name.len()))
        });
        ranked
            .into_iter()
            .take(max_count)
            .map(|(e, boost)| self.to_result(e, 450 + boost, String::new()))
            .collect()
    }

    /// 返回按最近启动时间降序 -> 启动次数降序 -> 桌面应用优先排序的极简列表，并填充相对时间文案。
    pub fn get_recent_or_popular_apps(&self, count: usize) -> Vec<SearchResult> {
        if !self.indexed.load(Ordering::SeqCst) {
            self.refresh_index();
        }
        let hidden = self.history.hidden_recent_set();
        let now_ticks = current_utc_dotnet_ticks();
        let guard = self.entries.read().unwrap();
        let mut ranked: Vec<(&AppEntry, i64, i32)> = guard
            .iter()
            .filter(|e| !hidden.contains(&e.id))
            .map(|e| {
                let last = self.history.get_last_launch_ticks(&e.id).unwrap_or(0);
                let boost = self.history.get_launch_boost(&e.id);
                (e, last, boost)
            })
            .collect();
        ranked.sort_by(|a, b| {
            b.1.cmp(&a.1)
                .then_with(|| b.2.cmp(&a.2))
                .then_with(|| a.0.is_uwp.cmp(&b.0.is_uwp))
                .then_with(|| a.0.name.len().cmp(&b.0.name.len()))
        });
        ranked
            .into_iter()
            .take(count)
            .map(|(e, last, boost)| {
                let rel = if last > 0 {
                    format_relative_time_ticks(last, now_ticks)
                } else {
                    "常用".to_string()
                };
                self.to_result(e, 460 + boost, rel)
            })
            .collect()
    }

    fn to_result(&self, e: &AppEntry, score: i32, relative_time: String) -> SearchResult {
        let mut actions = Vec::new();
        let id_admin = e.id.clone();
        let target_admin = e.launch_target.clone();
        let is_uwp = e.is_uwp;
        let hist_admin = self.history.clone();

        // 1. 以管理员身份运行（桌面与 UWP/Desktop Bridge 均提供）
        actions.push(SearchAction::new(
            "以管理员身份运行",
            "\u{E7EF}",
            "Ctrl+Enter",
            true,
            move || {
                hist_admin.record_launch(&id_admin);
                win32::shell_open(&target_admin, None, true);
                true
            },
        ));

        // 2. 固定到“开始”屏幕
        let pin_start_target = e.launch_target.clone();
        let pin_start_local = e.has_local_file.then(|| e.display_path.clone()).flatten();
        actions.push(SearchAction::new(
            "固定到“开始”屏幕",
            "\u{E718}",
            "",
            false,
            move || {
                win32::pin_to_start_or_locate(&pin_start_target, pin_start_local.as_deref());
                true
            },
        ));

        // 3. 固定到任务栏
        let pin_tb_target = e.launch_target.clone();
        let pin_tb_local = e.has_local_file.then(|| e.display_path.clone()).flatten();
        actions.push(SearchAction::new(
            "固定到任务栏",
            "\u{E718}",
            "",
            false,
            move || {
                win32::pin_to_taskbar_or_locate(&pin_tb_target, pin_tb_local.as_deref());
                true
            },
        ));

        // 4. 打开文件所在位置（桌面应用）
        if e.has_local_file {
            if let Some(ref p) = e.display_path {
                let p_open = p.clone();
                actions.push(SearchAction::new(
                    "打开文件所在位置",
                    "\u{ED25}",
                    "",
                    true,
                    move || {
                        let target = win32::resolve_shortcut_target(Path::new(&p_open))
                            .filter(|t| t.exists())
                            .map(|t| t.to_string_lossy().to_string())
                            .unwrap_or_else(|| p_open.clone());
                        win32::open_in_explorer_select(&target);
                        true
                    },
                ));
            }
        }

        // 5. 应用设置
        actions.push(SearchAction::new(
            "应用设置",
            "\u{E713}",
            "",
            false,
            || {
                win32::open_installed_apps_settings();
                true
            },
        ));

        // 6. 卸载
        actions.push(
            SearchAction::new("卸载", "\u{E74D}", "", false, || {
                win32::open_installed_apps_settings();
                true
            })
            .with_danger(true),
        );

        // 7. 从列表中移除（不关闭窗口，立即刷新）
        let id_remove = e.id.clone();
        let hist_remove = self.history.clone();
        actions.push(
            SearchAction::new("从列表中移除", "\u{E711}", "", false, move || {
                hist_remove.remove_from_recent(&id_remove);
                false
            })
            .with_refresh_list()
            .with_toast("已从列表中移除"),
        );

        // 8. 分隔组：复制路径 / 复制应用名称 / 属性
        if e.has_local_file {
            if let Some(ref p) = e.display_path {
                let p_copy = p.clone();
                actions.push(
                    SearchAction::new("复制路径", "\u{E8C8}", "", false, move || {
                        win32::copy_text_to_clipboard(&p_copy);
                        true
                    })
                    .with_separator(),
                );
            }
        }

        let name_copy = e.name.clone();
        let name_action = SearchAction::new(
            "复制应用名称",
            "\u{E8C8}",
            "",
            false,
            move || {
                win32::copy_text_to_clipboard(&name_copy);
                true
            },
        );
        actions.push(if e.has_local_file && e.display_path.is_some() {
            name_action
        } else {
            name_action.with_separator()
        });

        if e.has_local_file {
            if let Some(ref p) = e.display_path {
                let p_prop = p.clone();
                actions.push(SearchAction::new("属性", "\u{E946}", "", false, move || {
                    win32::open_properties(&p_prop);
                    true
                }));
            }
        }

        let id_pri = e.id.clone();
        let target_pri = e.launch_target.clone();
        let hist_pri = self.history.clone();

        let mut details = vec![("类型".to_string(), if is_uwp { "Windows 应用".to_string() } else { "桌面应用程序".to_string() })];
        if let Some(ref p) = e.display_path {
            details.push(("位置".to_string(), p.clone()));
        }

        SearchResult {
            id: e.id.clone(),
            title: e.name.clone(),
            subtitle: String::new(),
            category: SearchCategory::App,
            score,
            glyph: "\u{E71D}",
            icon_key: Some(e.id.clone()),
            icon_target: Some(e.launch_target.clone()),
            icon_is_uwp: e.is_uwp,
            target_path: e.display_path.clone().or_else(|| Some(e.launch_target.clone())),
            arguments: None,
            detail_fields: details,
            primary_action: Arc::new(move || {
                hist_pri.record_launch(&id_pri);
                win32::shell_open(&target_pri, None, false);
                true
            }),
            secondary_actions: actions,
            relative_time_text: relative_time,
            is_quick_action: false,
            highlight_query: None,
            group_header: None,
        }
    }
}

fn scan_shortcuts_dir(
    root: &Path,
    recursive: bool,
    require_exec: bool,
    list: &mut Vec<AppEntry>,
    seen_names: &mut HashSet<String>,
    seen_paths: &mut HashSet<String>,
    seen_targets: &mut HashSet<String>,
) {
    if !root.is_dir() {
        return;
    }
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(rd) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in rd.flatten() {
            let path = entry.path();
            if path.is_dir() {
                if recursive {
                    stack.push(path);
                }
                continue;
            }
            if !path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("lnk"))
            {
                continue;
            }
            let path_str = path.to_string_lossy().to_string();
            if !seen_paths.insert(path_str.to_lowercase()) {
                continue;
            }
            let Some(raw_name) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            if raw_name.trim().is_empty() || is_noise_entry(raw_name) {
                continue;
            }

            let name = win32::get_shell_display_name(&path).unwrap_or_else(|| raw_name.to_string());
            if name.trim().is_empty() || is_noise_entry(&name) {
                continue;
            }

            // 过滤已卸载的死快捷方式
            let resolved = win32::resolve_shortcut_target(&path);
            if let Some(ref target) = resolved {
                if target.is_absolute() && !target.exists() {
                    continue;
                }
            }
            if require_exec {
                let is_exec = resolved.as_ref().is_some_and(|t| {
                    t.exists()
                        && t.extension()
                            .and_then(|e| e.to_str())
                            .is_some_and(|e| EXEC_EXTS.contains(&e.to_ascii_lowercase().as_str()))
                });
                if !is_exec {
                    continue;
                }
            }
            if let Some(ref target) = resolved {
                if !seen_targets.insert(target.to_string_lossy().to_lowercase()) && require_exec {
                    continue;
                }
            }
            if !seen_names.insert(name.to_lowercase()) {
                continue;
            }

            list.push(AppEntry {
                id: format!("app:lnk:{name}"),
                initials: pinyin::get_initials(&name),
                name,
                launch_target: path_str.clone(),
                display_path: Some(path_str),
                is_uwp: false,
                has_local_file: true,
            });
        }
    }
}

fn is_noise_entry(name: &str) -> bool {
    let low = name.to_lowercase();
    EXCLUDED_KEYWORDS.iter().any(|k| low.contains(k))
}

/// 通过 COM `shell:AppsFolder` 枚举 UWP / 商店应用（零 PowerShell 调用，极致快速）。
fn enumerate_apps_folder() -> Vec<AppEntry> {
    let mut out = Vec::new();
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let _ = (|| -> windows::core::Result<()> {
            let desktop: IShellFolder = SHGetDesktopFolder()?;
            let folder_name = HSTRING::from("shell:AppsFolder");
            let mut pidl = std::ptr::null_mut();
            SHParseDisplayName(PCWSTR(folder_name.as_ptr()), None, &mut pidl, 0, None)?;
            if pidl.is_null() {
                return Ok(());
            }
            let apps_folder: IShellFolder = SHBindToObject(&desktop, pidl, None)?;
            CoTaskMemFree(Some(pidl as *const _));

            let mut enum_list: Option<IEnumIDList> = None;
            let _ = apps_folder
                .EnumObjects(None, SHCONTF_NONFOLDERS.0 as u32, &mut enum_list)
                .ok()?;
            let Some(en) = enum_list else {
                return Ok(());
            };

            let mut item_pidl = [std::ptr::null_mut(); 1];
            let mut fetched = 0u32;
            while en.Next(&mut item_pidl, Some(&mut fetched)).is_ok() && fetched > 0 {
                let child = item_pidl[0];
                if child.is_null() {
                    continue;
                }
                let mut strret = STRRET::default();
                let name = if apps_folder
                    .GetDisplayNameOf(child, SHGDN_NORMAL, &mut strret)
                    .is_ok()
                {
                    let mut buf = [0u16; 520];
                    if StrRetToBufW(&mut strret, Some(child), &mut buf).is_ok() {
                        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
                        String::from_utf16_lossy(&buf[..end])
                    } else {
                        String::new()
                    }
                } else {
                    String::new()
                };
                let mut strret_id = STRRET::default();
                let parse_id = if apps_folder
                    .GetDisplayNameOf(child, SHGDN_FORPARSING, &mut strret_id)
                    .is_ok()
                {
                    let mut buf = [0u16; 520];
                    if StrRetToBufW(&mut strret_id, Some(child), &mut buf).is_ok() {
                        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
                        String::from_utf16_lossy(&buf[..end])
                    } else {
                        String::new()
                    }
                } else {
                    String::new()
                };
                CoTaskMemFree(Some(child as *const _));

                if name.trim().is_empty() || parse_id.trim().is_empty() {
                    continue;
                }
                // 跳过看起来像裸 GUID 且无法绑定真实目标的噪音项
                if parse_id.contains("Microsoft.AutoGenerated.{") && !parse_id.contains('!') {
                    continue;
                }
                let is_local = Path::new(&parse_id).exists();
                let launch = if is_local {
                    parse_id.clone()
                } else {
                    format!("shell:AppsFolder\\{parse_id}")
                };
                out.push(AppEntry {
                    id: format!("app:uwp:{name}"),
                    initials: pinyin::get_initials(&name),
                    name,
                    launch_target: launch,
                    display_path: is_local.then_some(parse_id),
                    is_uwp: !is_local,
                    has_local_file: is_local,
                });
            }
            Ok(())
        })();
        CoUninitialize();
    }
    out
}

fn watch_directory_loop(
    dir: &Path,
    recursive: bool,
    disposed: Arc<AtomicBool>,
    last_change_ms: Arc<AtomicI64>,
    epoch: Instant,
) {
    let wide: Vec<u16> = dir.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    let handle: HANDLE = unsafe {
        match CreateFileW(
            PCWSTR(wide.as_ptr()),
            FILE_LIST_DIRECTORY.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            None,
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS,
            None,
        ) {
            Ok(h) => h,
            Err(_) => return,
        }
    };
    if handle == INVALID_HANDLE_VALUE {
        return;
    }

    let mut buf = vec![0u8; 16 * 1024];
    let filter = FILE_NOTIFY_CHANGE_FILE_NAME
        | FILE_NOTIFY_CHANGE_DIR_NAME
        | FILE_NOTIFY_CHANGE_LAST_WRITE
        | FILE_NOTIFY_CHANGE_CREATION;

    while !disposed.load(Ordering::SeqCst) {
        let mut bytes_returned = 0u32;
        let ok = unsafe {
            ReadDirectoryChangesW(
                handle,
                buf.as_mut_ptr() as *mut _,
                buf.len() as u32,
                recursive,
                filter,
                Some(&mut bytes_returned),
                None,
                None,
            )
            .is_ok()
        };
        if !ok {
            break;
        }
        if bytes_returned > 0 && !disposed.load(Ordering::SeqCst) {
            let now_ms = epoch.elapsed().as_millis() as i64 + 1;
            last_change_ms.store(now_ms, Ordering::SeqCst);
        }
    }

    unsafe {
        let _ = CloseHandle(handle);
    }
}
