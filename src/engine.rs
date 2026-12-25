use crate::config::ConfigService;
use crate::history::HistoryService;
use crate::models::{SearchCategory, SearchResult};
use crate::providers::apps::AppSearchProvider;
use crate::providers::calculator;
use crate::providers::commands::{self, SystemCallbacks};
use crate::providers::files::{self, FileSearchProvider};
use crate::providers::settings;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

/// 统一搜索调度引擎：支持多源并发、分类过滤、应用优先分层排序与实时索引监听。
#[derive(Clone)]
pub struct SearchEngine {
    pub apps: AppSearchProvider,
    pub files: FileSearchProvider,
    pub config: ConfigService,
    pub history: HistoryService,
    callbacks: SystemCallbacks,
}

impl SearchEngine {
    pub fn new(
        apps: AppSearchProvider,
        files: FileSearchProvider,
        config: ConfigService,
        history: HistoryService,
        callbacks: SystemCallbacks,
    ) -> Self {
        Self {
            apps,
            files,
            config,
            history,
            callbacks,
        }
    }

    pub fn is_everything_ready(&self) -> bool {
        self.files.is_everything_ready()
    }

    pub fn ntfs_status(&self) -> crate::native::ntfs::NtfsIndexStatus {
        self.files.ntfs_status()
    }

    pub fn rebuild_ntfs(&self) {
        self.files.rebuild_ntfs();
    }

    pub fn indexed_app_count(&self) -> usize {
        self.apps.indexed_count()
    }

    pub fn set_on_apps_refreshed(&self, cb: Arc<dyn Fn() + Send + Sync>) {
        self.apps.set_on_refreshed(cb);
    }

    pub fn warm_up(&self) {
        let apps = self.apps.clone();
        let files = self.files.clone();
        files.start_ntfs();
        thread::spawn(move || {
            apps.refresh_index();
            files.warm_fallback_index();
        });
    }

    pub fn start_auto_watch(&self) {
        self.apps.start_auto_watch();
    }

    pub fn refresh_apps_if_stale(&self, min_interval: Duration) {
        self.apps.refresh_if_stale(min_interval);
    }

    pub fn refresh_apps_now(&self) {
        let apps = self.apps.clone();
        thread::spawn(move || apps.refresh_index());
    }

    /// 图一：紧凑极简浮窗空态推荐（最近使用应用 + 1 条快捷操作）。
    pub fn get_compact_home_feed(&self, app_count: usize) -> Vec<SearchResult> {
        let mut list = self.apps.get_recent_or_popular_apps(app_count);
        list.push(commands::get_quick_toggle_action());
        list
    }

    /// 图二：开始菜单极简大面板空态「最近的搜索」。
    pub fn get_minimal_start_recent_feed(&self, max_count: usize) -> Vec<SearchResult> {
        self.apps.get_recent_or_popular_apps(max_count)
    }

    pub fn get_popular_apps(&self, max_count: usize) -> Vec<SearchResult> {
        self.apps.get_popular_apps(max_count)
    }

    pub fn get_quick_tools(&self) -> Vec<SearchResult> {
        settings::get_quick_tools(&self.history)
    }

    pub fn get_home_recommendations(&self, filter: SearchCategory) -> Vec<SearchResult> {
        let mut list = Vec::new();
        if filter == SearchCategory::All || filter == SearchCategory::App {
            list.extend(self.apps.get_popular_apps(10));
        }
        if filter == SearchCategory::All || filter == SearchCategory::Setting {
            list.extend(settings::get_quick_tools(&self.history));
        }
        list.truncate(16);
        list
    }

    /// 执行同步检索（可运行在后台线程中），在“全部”标签下确保应用严格优先于普通文件展示。
    pub fn search(&self, query: &str, filter: SearchCategory) -> Vec<SearchResult> {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return self.get_home_recommendations(filter);
        }

        let mut merged = Vec::new();
        match filter {
            SearchCategory::App => merged.extend(self.apps.search(trimmed)),
            SearchCategory::File => merged.extend(self.files.search(trimmed, Some(80))),
            SearchCategory::Setting => merged.extend(settings::search(trimmed, &self.history)),
            SearchCategory::Command => merged.extend(commands::search_commands(trimmed, &self.callbacks)),
            SearchCategory::Calculator => merged.extend(calculator::search(trimmed)),
            SearchCategory::Web => merged.extend(commands::search_web(trimmed, &self.config)),
            SearchCategory::All => {
                merged.extend(calculator::search(trimmed));
                merged.extend(self.apps.search(trimmed));
                merged.extend(settings::search(trimmed, &self.history));
                merged.extend(commands::search_commands(trimmed, &self.callbacks));
                merged.extend(self.files.search(trimmed, None));
                merged.extend(commands::search_web(trimmed, &self.config));
            }
        }

        let final_limit = if filter == SearchCategory::File { 80 } else { 60 };
        if filter != SearchCategory::All {
            merged.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.title.len().cmp(&b.title.len())));
            merged.truncate(final_limit);
            return decorate_results(merged, trimmed, filter);
        }

        let is_local_path = files::is_local_abs_path(trimmed);
        merged.sort_by(|a, b| {
            all_tab_tier(a, is_local_path)
                .cmp(&all_tab_tier(b, is_local_path))
                .then_with(|| b.score.cmp(&a.score))
                .then_with(|| (a.category as u8).cmp(&(b.category as u8)))
                .then_with(|| a.title.len().cmp(&b.title.len()))
        });

        let mut capped = Vec::with_capacity(final_limit);
        let (mut apps_c, mut set_c, mut cmd_c, mut file_c, mut web_c) = (0, 0, 0, 0, 0);
        for r in merged {
            match r.category {
                SearchCategory::App => {
                    if apps_c >= 16 { continue; }
                    apps_c += 1;
                }
                SearchCategory::Setting => {
                    if set_c >= 10 { continue; }
                    set_c += 1;
                }
                SearchCategory::Command => {
                    if cmd_c >= 8 { continue; }
                    cmd_c += 1;
                }
                SearchCategory::File => {
                    if file_c >= 35 { continue; }
                    file_c += 1;
                }
                SearchCategory::Web => {
                    if web_c >= 4 { continue; }
                    web_c += 1;
                }
                SearchCategory::Calculator | SearchCategory::All => {}
            }
            capped.push(r);
            if capped.len() >= final_limit {
                break;
            }
        }

        decorate_results(capped, trimmed, filter)
    }

    pub fn dispose(&self) {
        self.apps.dispose();
        self.files.dispose();
    }
}

fn all_tab_tier(result: &SearchResult, query_is_local_path: bool) -> u8 {
    match result.category {
        SearchCategory::Calculator => 0,
        SearchCategory::File if query_is_local_path => 0,
        SearchCategory::App | SearchCategory::Setting | SearchCategory::Command => 1,
        SearchCategory::File => 2,
        _ => 3,
    }
}

fn decorate_results(
    mut raw: Vec<SearchResult>,
    query: &str,
    filter: SearchCategory,
) -> Vec<SearchResult> {
    if raw.is_empty() {
        return raw;
    }
    let hl = (!query.is_empty()).then(|| query.to_string());
    for item in &mut raw {
        item.group_header = None;
        item.highlight_query = hl.clone();
    }

    if !query.is_empty() && filter == SearchCategory::All {
        let mut ordered = Vec::with_capacity(raw.len());
        let mut iter = raw.into_iter();
        if let Some(mut first) = iter.next() {
            first.group_header = Some("最佳匹配".to_string());
            ordered.push(first);
        }
        let rest: Vec<SearchResult> = iter.collect();
        let mut buckets: Vec<(SearchCategory, i32, Vec<SearchResult>)> = Vec::new();
        for item in rest {
            if let Some(b) = buckets.iter_mut().find(|x| x.0 == item.category) {
                b.1 = b.1.max(item.score);
                b.2.push(item);
            } else {
                buckets.push((item.category, item.score, vec![item]));
            }
        }
        buckets.sort_by(|a, b| {
            group_order(a.0)
                .cmp(&group_order(b.0))
                .then_with(|| b.1.cmp(&a.1))
        });
        for (cat, _, mut items) in buckets {
            if let Some(first) = items.first_mut() {
                first.group_header = Some(group_title(cat).to_string());
            }
            ordered.extend(items);
        }
        return ordered;
    }

    if filter != SearchCategory::All {
        raw[0].group_header = Some(group_title(filter).to_string());
    }
    raw
}

fn group_title(cat: SearchCategory) -> &'static str {
    match cat {
        SearchCategory::App => "应用程序",
        SearchCategory::File => "文件与文件夹",
        SearchCategory::Setting => "系统设置与工具",
        SearchCategory::Calculator => "数学计算与色彩",
        SearchCategory::Command => "系统命令",
        SearchCategory::Web => "网页搜索",
        SearchCategory::All => "其他结果",
    }
}

fn group_order(cat: SearchCategory) -> u8 {
    match cat {
        SearchCategory::Calculator => 0,
        SearchCategory::App => 1,
        SearchCategory::Setting => 2,
        SearchCategory::Command => 3,
        SearchCategory::File => 4,
        SearchCategory::Web => 5,
        SearchCategory::All => 9,
    }
}
