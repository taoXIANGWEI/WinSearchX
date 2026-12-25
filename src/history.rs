use crate::config::ConfigService;
use std::collections::HashSet;
use std::time::{SystemTime, UNIX_EPOCH};

/// 0001-01-01 到 1970-01-01 的 .NET DateTime.Ticks 偏移量（100ns 为单位）。
pub const DOTNET_EPOCH_TICKS: i64 = 621_355_968_000_000_000;
const TICKS_PER_SECOND: i64 = 10_000_000;

/// 搜索历史与启动频率/最近时间记录服务。
#[derive(Clone)]
pub struct HistoryService {
    config: ConfigService,
}

impl HistoryService {
    pub fn new(config: ConfigService) -> Self {
        Self { config }
    }

    pub fn recent_queries(&self, max_count: usize) -> Vec<String> {
        let cfg = self.config.get();
        cfg.recent_queries.into_iter().take(max_count).collect()
    }

    pub fn record_query(&self, query: &str) {
        let q = query.trim();
        if q.is_empty() {
            return;
        }
        self.config.update(|cfg| {
            cfg.recent_queries
                .retain(|x| !x.eq_ignore_ascii_case(q));
            cfg.recent_queries.insert(0, q.to_string());
            cfg.recent_queries.truncate(20);
        });
    }

    pub fn record_launch(&self, id: &str) {
        if id.is_empty() {
            return;
        }
        let now_ticks = current_utc_dotnet_ticks();
        self.config.update(|cfg| {
            let entry = cfg.launch_counts.entry(id.to_string()).or_insert(0);
            *entry += 1;
            cfg.last_launch_utc_ticks.insert(id.to_string(), now_ticks);
            cfg.hidden_recent_ids.retain(|x| x != id);
        });
    }

    /// 从最近使用/常用列表中移除指定条目并记住隐藏状态（不影响主动搜索）。
    pub fn remove_from_recent(&self, id: &str) {
        if id.is_empty() {
            return;
        }
        self.config.update(|cfg| {
            cfg.launch_counts.remove(id);
            cfg.last_launch_utc_ticks.remove(id);
            if !cfg.hidden_recent_ids.iter().any(|x| x == id) {
                cfg.hidden_recent_ids.push(id.to_string());
            }
        });
    }

    pub fn is_hidden_recent(&self, id: &str) -> bool {
        self.config.get().hidden_recent_ids.iter().any(|x| x == id)
    }

    pub fn hidden_recent_set(&self) -> HashSet<String> {
        self.config.get().hidden_recent_ids.into_iter().collect()
    }

    pub fn get_launch_boost(&self, id: &str) -> i32 {
        let cfg = self.config.get();
        let count = cfg.launch_counts.get(id).copied().unwrap_or(0);
        (count * 12).min(180)
    }

    pub fn get_last_launch_ticks(&self, id: &str) -> Option<i64> {
        self.config
            .get()
            .last_launch_utc_ticks
            .get(id)
            .copied()
            .filter(|&t| t > DOTNET_EPOCH_TICKS)
    }

    pub fn get_last_launch_relative(&self, id: &str) -> String {
        match self.get_last_launch_ticks(id) {
            Some(ticks) => format_relative_time_ticks(ticks, current_utc_dotnet_ticks()),
            None => String::new(),
        }
    }
}

pub fn current_utc_dotnet_ticks() -> i64 {
    let dur = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    DOTNET_EPOCH_TICKS + (dur.as_secs() as i64) * TICKS_PER_SECOND + (dur.subsec_nanos() as i64 / 100)
}

/// 将两个 .NET UTC Ticks 差值格式化为中文相对时间文案。
pub fn format_relative_time_ticks(event_ticks: i64, now_ticks: i64) -> String {
    let diff_secs = ((now_ticks - event_ticks) / TICKS_PER_SECOND).max(0);
    format_relative_seconds(diff_secs)
}

pub fn format_relative_seconds(diff_secs: i64) -> String {
    if diff_secs < 60 {
        "刚刚".to_string()
    } else if diff_secs < 3600 {
        format!("{} 分钟前", diff_secs / 60)
    } else if diff_secs < 86_400 {
        format!("{} 小时前", diff_secs / 3600)
    } else if diff_secs < 86_400 * 30 {
        format!("{} 天前", diff_secs / 86_400)
    } else if diff_secs < 86_400 * 365 {
        format!("{} 个月前", (diff_secs / (86_400 * 30)).max(1))
    } else {
        format!("{} 年前", (diff_secs / (86_400 * 365)).max(1))
    }
}
