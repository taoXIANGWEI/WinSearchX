use crate::config::ConfigService;
use crate::history::HistoryService;
use crate::models::{SearchAction, SearchCategory, SearchResult};
use crate::native::ntfs::{NtfsEngine, NtfsIndexStatus};
use crate::native::{everything, win32};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};
use std::thread;

#[derive(Clone)]
struct FallbackEntry {
    name: String,
    path: String,
    is_folder: bool,
}

/// 文件搜索提供器：支持内置 NTFS MFT/USN 全盘实时索引、Everything IPC 与原生常用目录索引自动路由。
#[derive(Clone)]
pub struct FileSearchProvider {
    config: ConfigService,
    history: HistoryService,
    ntfs: NtfsEngine,
    fallback_entries: Arc<RwLock<Vec<FallbackEntry>>>,
    fallback_ready: Arc<AtomicBool>,
    fallback_building: Arc<AtomicBool>,
}

impl FileSearchProvider {
    pub fn new(config: ConfigService, history: HistoryService) -> Self {
        Self {
            config,
            history,
            ntfs: NtfsEngine::new(),
            fallback_entries: Arc::new(RwLock::new(Vec::new())),
            fallback_ready: Arc::new(AtomicBool::new(false)),
            fallback_building: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn is_everything_ready(&self) -> bool {
        everything::is_available().0
    }

    pub fn ntfs_status(&self) -> NtfsIndexStatus {
        self.ntfs.status()
    }

    pub fn rebuild_ntfs(&self) {
        self.ntfs.rebuild();
    }

    pub fn start_ntfs(&self) {
        self.ntfs.start();
    }

    pub fn dispose(&self) {
        self.ntfs.dispose();
    }

    pub fn warm_fallback_index(&self) {
        if self
            .fallback_building
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return;
        }
        let entries = self.fallback_entries.clone();
        let ready = self.fallback_ready.clone();
        thread::spawn(move || {
            let mut list = Vec::new();
            let mut roots = Vec::new();
            if let Ok(profile) = std::env::var("USERPROFILE") {
                let p = PathBuf::from(profile);
                for sub in ["Desktop", "Documents", "Downloads", "Pictures", "Videos", "Music"] {
                    roots.push(p.join(sub));
                }
            }
            for root in roots {
                scan_dir_limited(&root, 0, 3, 2500, &mut list);
            }
            *entries.write().unwrap() = list;
            ready.store(true, Ordering::SeqCst);
        });
    }

    pub fn search(&self, query: &str, max_override: Option<usize>) -> Vec<SearchResult> {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return Vec::new();
        }
        let cfg = self.config.get();
        let max_results = max_override.unwrap_or(cfg.max_file_results).clamp(5, 120);

        // 0. 直接输入的本地绝对路径优先直达
        if is_local_abs_path(trimmed) {
            let p = Path::new(trimmed);
            if p.exists() {
                let name = p
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| trimmed.to_string());
                return vec![self.to_result(&name, trimmed, p.is_dir(), 1100, "本地直达路径")];
            }
        }

        let mode = cfg.file_search_engine.as_str();
        let try_ntfs = matches!(mode, "Auto" | "NtfsBuiltin");
        let try_ev = matches!(mode, "Auto" | "Everything");

        // 1. 优先内置 NTFS MFT / USN 全盘实时索引（管理员零依赖秒搜）
        if try_ntfs && self.ntfs.is_ready() {
            let hits = self.ntfs.search(trimmed, max_results);
            let mut results: Vec<SearchResult> = hits
                .into_iter()
                .map(|hit| {
                    let boost = self.history.get_launch_boost(&format!("file:{}", hit.full_path));
                    self.to_result(&hit.name, &hit.full_path, hit.is_dir, hit.score + boost, "内置 NTFS MFT")
                })
                .collect();
            results.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.title.len().cmp(&b.title.len())));
            results.truncate(max_results);
            return results;
        }

        // 2. 其次 Everything IPC 毫秒级全盘秒搜
        if try_ev {
            let ev = everything::query_with_meta(trimmed, max_results, 1200);
            if ev.ipc_succeeded {
                let q_low = trimmed.to_lowercase();
                let mut results: Vec<SearchResult> = ev
                    .hits
                    .into_iter()
                    .map(|hit| {
                        let full = hit.full_path();
                        let name_low = hit.name.to_lowercase();
                        let mut score = if name_low == q_low {
                            820
                        } else if name_low.starts_with(&q_low) {
                            710
                        } else if name_low.contains(&q_low) {
                            620
                        } else {
                            500
                        };
                        if hit.is_folder {
                            score += 10;
                        }
                        score += self.history.get_launch_boost(&format!("file:{full}"));
                        self.to_result(&hit.name, &full, hit.is_folder, score, "Everything IPC")
                    })
                    .collect();
                results.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.title.len().cmp(&b.title.len())));
                results.truncate(max_results);
                return results;
            }
        }

        // 3. 若用户显式选择“仅内置 NTFS MFT”且尚未提权就绪，返回空结果等待提权
        if mode == "NtfsBuiltin" {
            return Vec::new();
        }

        // 4. 回退内置常用目录索引
        if !self.fallback_ready.load(Ordering::SeqCst) {
            self.warm_fallback_index();
        }
        let q_low = trimmed.to_lowercase();
        let guard = self.fallback_entries.read().unwrap();
        let mut results: Vec<SearchResult> = guard
            .iter()
            .filter_map(|e| {
                let nl = e.name.to_lowercase();
                if !nl.contains(&q_low) {
                    return None;
                }
                let score = if nl == q_low {
                    760
                } else if nl.starts_with(&q_low) {
                    660
                } else {
                    540
                };
                Some(self.to_result(&e.name, &e.path, e.is_folder, score, "原生目录索引"))
            })
            .collect();
        results.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.title.len().cmp(&b.title.len())));
        results.truncate(max_results);
        results
    }

    fn to_result(&self, name: &str, full_path: &str, is_folder: bool, score: i32, source: &str) -> SearchResult {
        let id = format!("file:{full_path}");
        let open_path = full_path.to_string();
        let loc_path = full_path.to_string();
        let copy_path = full_path.to_string();
        let copy_name = name.to_string();
        let prop_path = full_path.to_string();
        let cmd_dir = if is_folder {
            full_path.to_string()
        } else {
            Path::new(full_path)
                .parent()
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_else(|| full_path.to_string())
        };
        let hist_pri = self.history.clone();
        let id_pri = id.clone();

        let parent_display = Path::new(full_path)
            .parent()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default();

        let mut actions = vec![
            SearchAction::new(
                "打开所在文件夹",
                "\u{ED25}",
                "Ctrl+Enter",
                true,
                move || {
                    win32::open_in_explorer_select(&loc_path);
                    true
                },
            ),
            SearchAction::new("复制完整路径", "\u{E8C8}", "", true, move || {
                win32::copy_text_to_clipboard(&copy_path);
                true
            }),
            SearchAction::new("复制文件名", "\u{E8C8}", "", false, move || {
                win32::copy_text_to_clipboard(&copy_name);
                true
            }),
            SearchAction::new(
                "在此处打开终端",
                "\u{E756}",
                "",
                false,
                move || {
                    let args = format!("-d \"{cmd_dir}\"");
                    if !win32::shell_open("wt.exe", Some(&args), false) {
                        let cmd_args = format!("/K cd /d \"{cmd_dir}\"");
                        win32::shell_open("cmd.exe", Some(&cmd_args), false);
                    }
                    true
                },
            ),
            SearchAction::new("属性", "\u{E946}", "", false, move || {
                win32::open_properties(&prop_path);
                true
            })
            .with_separator(),
        ];

        if everything::is_available().0 {
            let ev_q = name.to_string();
            actions.push(SearchAction::new(
                "在 Everything 中查看全部",
                "\u{E721}",
                "",
                false,
                move || {
                    everything::open_in_everything(&ev_q);
                    true
                },
            ));
        }

        let size_text = if is_folder {
            "文件夹".to_string()
        } else {
            fs::metadata(full_path)
                .map(|m| format_file_size(m.len()))
                .unwrap_or_else(|_| "未知".to_string())
        };

        SearchResult {
            id,
            title: name.to_string(),
            subtitle: parent_display.clone(),
            category: SearchCategory::File,
            score,
            glyph: if is_folder { "\u{E8B7}" } else { "\u{E8A5}" },
            icon_key: Some(format!("file:{full_path}")),
            icon_target: Some(full_path.to_string()),
            icon_is_uwp: false,
            target_path: Some(full_path.to_string()),
            arguments: None,
            detail_fields: vec![
                ("类型".to_string(), if is_folder { "文件夹".to_string() } else { "本地文件".to_string() }),
                ("索引来源".to_string(), source.to_string()),
                ("大小".to_string(), size_text),
                ("位置".to_string(), parent_display),
            ],
            primary_action: Arc::new(move || {
                hist_pri.record_launch(&id_pri);
                win32::shell_open(&open_path, None, false);
                true
            }),
            secondary_actions: actions,
            relative_time_text: String::new(),
            is_quick_action: false,
            highlight_query: None,
            group_header: None,
        }
    }
}

pub fn is_local_abs_path(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/')
}

pub fn format_file_size(bytes: u64) -> String {
    const UNITS: &[&str] = &["B", "KB", "MB", "GB", "TB"];
    let mut val = bytes as f64;
    let mut idx = 0usize;
    while val >= 1024.0 && idx < UNITS.len() - 1 {
        val /= 1024.0;
        idx += 1;
    }
    if idx == 0 {
        format!("{bytes} B")
    } else {
        format!("{val:.1} {}", UNITS[idx])
    }
}

fn scan_dir_limited(dir: &Path, depth: usize, max_depth: usize, max_total: usize, out: &mut Vec<FallbackEntry>) {
    if depth > max_depth || out.len() >= max_total {
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        if out.len() >= max_total {
            break;
        }
        let path = entry.path();
        let Some(name) = path.file_name().map(|n| n.to_string_lossy().to_string()) else {
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        let is_folder = path.is_dir();
        out.push(FallbackEntry {
            name,
            path: path.to_string_lossy().to_string(),
            is_folder,
        });
        if is_folder && depth < max_depth {
            scan_dir_limited(&path, depth + 1, max_depth, max_total, out);
        }
    }
}
