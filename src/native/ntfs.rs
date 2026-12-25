use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::thread;
use std::time::Duration;
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ACCESS_DENIED, GENERIC_READ, HANDLE, INVALID_HANDLE_VALUE,
};
use windows::Win32::Security::{
    GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY,
};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, GetDriveTypeW, GetLogicalDriveStringsW, GetVolumeInformationW,
    FILE_ATTRIBUTE_DIRECTORY, FILE_FLAG_BACKUP_SEMANTICS, FILE_SHARE_DELETE, FILE_SHARE_READ,
    FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::Ioctl::{
    FSCTL_ENUM_USN_DATA, FSCTL_QUERY_USN_JOURNAL, FSCTL_READ_USN_JOURNAL, MFT_ENUM_DATA_V0,
    READ_USN_JOURNAL_DATA_V0, USN_JOURNAL_DATA_V0, USN_REASON_FILE_CREATE, USN_REASON_FILE_DELETE,
    USN_REASON_RENAME_NEW_NAME, USN_RECORD_V2,
};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

const DRIVE_FIXED: u32 = 3;
const ENUM_BUF_SIZE: usize = 64 * 1024;
const ROOT_FRN: u64 = 0x0005_0000_0000_0005;

/// 内置 NTFS MFT / USN 引擎实时状态。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NtfsIndexStatus {
    Idle,
    Indexing { volume_count: usize },
    Ready { volume_count: usize, entry_count: usize },
    NeedsElevation { volume_count: usize },
    Unavailable(String),
}

/// 单条 NTFS 命中记录。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NtfsHit {
    pub name: String,
    pub full_path: String,
    pub is_dir: bool,
    pub score: i32,
}

#[derive(Clone, Copy)]
struct NtfsNode {
    frn: u64,
    parent_frn: u64,
    name_off: u32,
    name_len: u16,
    is_dir: bool,
}

/// 紧凑扁平单卷 NTFS 索引（字节池存储文件名 + FRN 父链动态还原路径，极大节省内存）。
pub struct VolumeIndex {
    pub drive: char,
    name_arena: Vec<u8>,
    lower_arena: Vec<u8>,
    nodes: Vec<NtfsNode>,
    frn_to_idx: HashMap<u64, u32>,
}

impl VolumeIndex {
    pub fn new(drive: char) -> Self {
        Self {
            drive: drive.to_ascii_uppercase(),
            name_arena: Vec::new(),
            lower_arena: Vec::new(),
            nodes: Vec::new(),
            frn_to_idx: HashMap::new(),
        }
    }

    pub fn entry_count(&self) -> usize {
        self.frn_to_idx.len()
    }

    /// 新增或更新一个文件/目录节点（可用于全量 MFT 枚举或 USN 实时增量事件）。
    pub fn upsert_node(&mut self, frn: u64, parent_frn: u64, name: &str, is_dir: bool) {
        if name.is_empty() || name.starts_with('$') {
            return;
        }
        let name_bytes = name.as_bytes();
        let lower = name.to_lowercase();
        let lower_bytes = lower.as_bytes();
        if name_bytes.len() > u16::MAX as usize || lower_bytes.len() != name_bytes.len() {
            // 若小写化导致 UTF-8 字节长度变化，退化保留 ASCII 小写以保持等长偏移
            let safe_lower: Vec<u8> = name_bytes.iter().map(|b| b.to_ascii_lowercase()).collect();
            let off = self.name_arena.len() as u32;
            self.name_arena.extend_from_slice(name_bytes);
            self.lower_arena.extend_from_slice(&safe_lower);
            self.insert_or_replace(frn, parent_frn, off, name_bytes.len() as u16, is_dir);
            return;
        }
        let off = self.name_arena.len() as u32;
        self.name_arena.extend_from_slice(name_bytes);
        self.lower_arena.extend_from_slice(lower_bytes);
        self.insert_or_replace(frn, parent_frn, off, name_bytes.len() as u16, is_dir);
    }

    fn insert_or_replace(&mut self, frn: u64, parent_frn: u64, off: u32, len: u16, is_dir: bool) {
        let node = NtfsNode {
            frn,
            parent_frn,
            name_off: off,
            name_len: len,
            is_dir,
        };
        if let Some(&idx) = self.frn_to_idx.get(&frn) {
            self.nodes[idx as usize] = node;
        } else {
            let idx = self.nodes.len() as u32;
            self.nodes.push(node);
            self.frn_to_idx.insert(frn, idx);
        }
    }

    /// 删除指定 FRN 节点（O(1) 标记失效，避免全表搬移）。
    pub fn remove_node(&mut self, frn: u64) {
        if let Some(idx) = self.frn_to_idx.remove(&frn) {
            self.nodes[idx as usize].name_len = 0;
        }
    }

    /// 按 FRN 父链即时还原完整绝对路径（`X:\dir\sub\file.ext`）。
    pub fn build_full_path(&self, idx: usize) -> String {
        let mut parts: Vec<&str> = Vec::with_capacity(8);
        let mut cur_idx = Some(idx);
        let mut depth = 0usize;

        while let Some(ci) = cur_idx {
            if depth >= 64 {
                break;
            }
            depth += 1;
            let node = self.nodes[ci];
            if node.name_len == 0 {
                break;
            }
            let s = node.name_off as usize;
            let e = s + node.name_len as usize;
            if let Ok(name) = std::str::from_utf8(&self.name_arena[s..e]) {
                parts.push(name);
            }
            if node.parent_frn == node.frn || node.parent_frn == ROOT_FRN {
                break;
            }
            cur_idx = self.frn_to_idx.get(&node.parent_frn).map(|&i| i as usize);
        }

        let mut path = String::with_capacity(parts.iter().map(|p| p.len() + 1).sum::<usize>() + 4);
        path.push(self.drive);
        path.push_str(":\\");
        for (i, part) in parts.iter().rev().enumerate() {
            if i > 0 {
                path.push('\\');
            }
            path.push_str(part);
        }
        path
    }

    /// 在本卷索引中执行快速大小写不敏感子串检索（支持 `dir\file` 路径片段过滤）。
    pub fn search(&self, query: &str, max_results: usize, out: &mut Vec<NtfsHit>) {
        let q = query.trim().to_lowercase();
        if q.is_empty() {
            return;
        }
        let has_path_sep = q.contains('\\') || q.contains('/');
        let q_norm = if has_path_sep {
            q.replace('/', "\\")
        } else {
            q.clone()
        };
        let leaf_q = if has_path_sep {
            q_norm.rsplit('\\').next().unwrap_or(&q_norm)
        } else {
            q_norm.as_str()
        };
        let leaf_bytes = leaf_q.as_bytes();
        let collect_cap = max_results.saturating_mul(3).max(40);
        let mut found = 0usize;

        for (idx, node) in self.nodes.iter().enumerate() {
            if node.name_len == 0 {
                continue;
            }
            // 跳过已被 remove_node 移除的节点
            if self.frn_to_idx.get(&node.frn).copied() != Some(idx as u32) {
                continue;
            }
            let s = node.name_off as usize;
            let e = s + node.name_len as usize;
            let lower_slice = &self.lower_arena[s..e];

            if !leaf_bytes.is_empty() && !contains_subslice(lower_slice, leaf_bytes) {
                continue;
            }

            let full_path = self.build_full_path(idx);
            if has_path_sep && !full_path.to_lowercase().contains(&q_norm) {
                continue;
            }

            let name = match std::str::from_utf8(&self.name_arena[s..e]) {
                Ok(n) => n.to_string(),
                Err(_) => continue,
            };

            let mut score = if lower_slice == leaf_bytes {
                840
            } else if lower_slice.starts_with(leaf_bytes) {
                730
            } else {
                630
            };
            if node.is_dir {
                score += 10;
            }
            out.push(NtfsHit {
                name,
                full_path,
                is_dir: node.is_dir,
                score,
            });
            found += 1;
            if found >= collect_cap {
                break;
            }
        }
    }
}

#[inline]
fn contains_subslice(haystack: &[u8], needle: &[u8]) -> bool {
    if needle.is_empty() {
        return true;
    }
    if needle.len() > haystack.len() {
        return false;
    }
    let first = needle[0];
    let limit = haystack.len() - needle.len();
    let mut i = 0;
    while i <= limit {
        if haystack[i] == first && &haystack[i..i + needle.len()] == needle {
            return true;
        }
        i += 1;
    }
    false
}

/// 判断当前进程是否以管理员（Elevated）令牌运行。
pub fn is_process_elevated() -> bool {
    unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return false;
        }
        let mut elev = TOKEN_ELEVATION::default();
        let mut ret_len = 0u32;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            Some(&mut elev as *mut TOKEN_ELEVATION as *mut c_void),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut ret_len,
        )
        .is_ok();
        let _ = CloseHandle(token);
        ok && elev.TokenIsElevated != 0
    }
}

/// 枚举本机所有本地固定 NTFS 卷盘符（如 `['C', 'D', 'E']`）。
pub fn list_ntfs_fixed_volumes() -> Vec<char> {
    let mut buf = [0u16; 256];
    let len = unsafe { GetLogicalDriveStringsW(Some(&mut buf)) } as usize;
    if len == 0 {
        return Vec::new();
    }
    let mut drives = Vec::new();
    let mut i = 0usize;
    while i < len {
        let end = buf[i..len].iter().position(|&c| c == 0).unwrap_or(0);
        if end == 0 {
            break;
        }
        let root_w = &buf[i..i + end];
        let root_z: Vec<u16> = root_w.iter().copied().chain(std::iter::once(0)).collect();
        let dtype = unsafe { GetDriveTypeW(PCWSTR(root_z.as_ptr())) };
        if dtype == DRIVE_FIXED {
            let mut fs_name = [0u16; 32];
            let ok = unsafe {
                GetVolumeInformationW(
                    PCWSTR(root_z.as_ptr()),
                    None,
                    None,
                    None,
                    None,
                    Some(&mut fs_name),
                )
                .is_ok()
            };
            if ok {
                let end_fs = fs_name.iter().position(|&c| c == 0).unwrap_or(fs_name.len());
                let fs_str = String::from_utf16_lossy(&fs_name[..end_fs]);
                if fs_str.eq_ignore_ascii_case("NTFS") {
                    if let Some(ch) = char::from_u32(root_w[0] as u32) {
                        if ch.is_ascii_alphabetic() {
                            drives.push(ch.to_ascii_uppercase());
                        }
                    }
                }
            }
        }
        i += end + 1;
    }
    drives
}

/// 纯原生 Rust 内置 NTFS MFT / USN Journal 全盘实时秒搜引擎。
#[derive(Clone)]
pub struct NtfsEngine {
    volumes: Arc<RwLock<Vec<Arc<RwLock<VolumeIndex>>>>>,
    status: Arc<Mutex<NtfsIndexStatus>>,
    started: Arc<AtomicBool>,
    disposed: Arc<AtomicBool>,
}

impl Default for NtfsEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl NtfsEngine {
    pub fn new() -> Self {
        Self {
            volumes: Arc::new(RwLock::new(Vec::new())),
            status: Arc::new(Mutex::new(NtfsIndexStatus::Idle)),
            started: Arc::new(AtomicBool::new(false)),
            disposed: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn status(&self) -> NtfsIndexStatus {
        self.status.lock().unwrap().clone()
    }

    pub fn is_ready(&self) -> bool {
        matches!(*self.status.lock().unwrap(), NtfsIndexStatus::Ready { .. })
    }

    pub fn dispose(&self) {
        self.disposed.store(true, Ordering::SeqCst);
    }

    /// 启动后台全盘 MFT 枚举与 USN 实时增量监听（非管理员时自动降级并记录卷数量）。
    pub fn start(&self) {
        if self
            .started
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return;
        }
        let this = self.clone();
        thread::spawn(move || this.index_all_volumes());
    }

    pub fn rebuild(&self) {
        if !is_process_elevated() {
            let count = list_ntfs_fixed_volumes().len();
            *self.status.lock().unwrap() = NtfsIndexStatus::NeedsElevation {
                volume_count: count,
            };
            return;
        }
        let this = self.clone();
        thread::spawn(move || this.index_all_volumes());
    }

    fn index_all_volumes(&self) {
        let drives = list_ntfs_fixed_volumes();
        if drives.is_empty() {
            *self.status.lock().unwrap() =
                NtfsIndexStatus::Unavailable("未检测到固定 NTFS 卷".to_string());
            return;
        }
        if !is_process_elevated() {
            *self.status.lock().unwrap() = NtfsIndexStatus::NeedsElevation {
                volume_count: drives.len(),
            };
            return;
        }

        *self.status.lock().unwrap() = NtfsIndexStatus::Indexing {
            volume_count: drives.len(),
        };

        let mut loaded = Vec::new();
        let mut total_entries = 0usize;
        let mut denied_any = false;

        for drive in drives {
            if self.disposed.load(Ordering::SeqCst) {
                return;
            }
            match enum_volume_mft(drive, &self.disposed) {
                Ok((idx, journal_id, next_usn)) => {
                    total_entries += idx.entry_count();
                    let arc_idx = Arc::new(RwLock::new(idx));
                    loaded.push(arc_idx.clone());

                    let disposed = self.disposed.clone();
                    thread::spawn(move || {
                        watch_usn_journal(drive, journal_id, next_usn, arc_idx, disposed);
                    });
                }
                Err(true) => denied_any = true,
                Err(false) => {}
            }
        }

        if loaded.is_empty() {
            *self.status.lock().unwrap() = if denied_any {
                NtfsIndexStatus::NeedsElevation {
                    volume_count: list_ntfs_fixed_volumes().len(),
                }
            } else {
                NtfsIndexStatus::Unavailable("未能打开 NTFS 卷 USN 日志".to_string())
            };
            return;
        }

        let vol_count = loaded.len();
        *self.volumes.write().unwrap() = loaded;
        *self.status.lock().unwrap() = NtfsIndexStatus::Ready {
            volume_count: vol_count,
            entry_count: total_entries,
        };
    }

    pub fn search(&self, query: &str, max_results: usize) -> Vec<NtfsHit> {
        if !self.is_ready() || query.trim().is_empty() {
            return Vec::new();
        }
        let vols = self.volumes.read().unwrap().clone();
        let mut hits = Vec::new();
        for v in vols {
            if let Ok(guard) = v.read() {
                guard.search(query, max_results, &mut hits);
            }
        }
        hits.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.name.len().cmp(&b.name.len())));
        hits.truncate(max_results);
        hits
    }
}

fn open_volume_handle(drive: char) -> Result<HANDLE, bool> {
    let path = HSTRING::from(format!(r"\\.\{drive}:"));
    unsafe {
        match CreateFileW(
            PCWSTR(path.as_ptr()),
            GENERIC_READ.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            None,
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS,
            None,
        ) {
            Ok(h) if h != INVALID_HANDLE_VALUE => Ok(h),
            _ => {
                let err = GetLastError();
                Err(err == ERROR_ACCESS_DENIED)
            }
        }
    }
}

/// 枚举单个 NTFS 卷的 MFT 条目（返回 `Err(true)` 表示需要管理员权限）。
fn enum_volume_mft(drive: char, disposed: &AtomicBool) -> Result<(VolumeIndex, u64, i64), bool> {
    let handle = open_volume_handle(drive)?;
    let res = unsafe {
        let mut journal = USN_JOURNAL_DATA_V0::default();
        let mut bytes = 0u32;
        if DeviceIoControl(
            handle,
            FSCTL_QUERY_USN_JOURNAL,
            None,
            0,
            Some(&mut journal as *mut _ as *mut c_void),
            std::mem::size_of::<USN_JOURNAL_DATA_V0>() as u32,
            Some(&mut bytes),
            None,
        )
        .is_err()
        {
            return Err(false);
        }

        let mut med = MFT_ENUM_DATA_V0 {
            StartFileReferenceNumber: 0,
            LowUsn: 0,
            HighUsn: journal.NextUsn,
        };
        let mut buf = vec![0u8; ENUM_BUF_SIZE];
        let mut index = VolumeIndex::new(drive);

        while !disposed.load(Ordering::SeqCst) {
            let ok = DeviceIoControl(
                handle,
                FSCTL_ENUM_USN_DATA,
                Some(&med as *const _ as *const c_void),
                std::mem::size_of::<MFT_ENUM_DATA_V0>() as u32,
                Some(buf.as_mut_ptr() as *mut c_void),
                buf.len() as u32,
                Some(&mut bytes),
                None,
            )
            .is_ok();
            if !ok || bytes <= 8 {
                break;
            }

            let next_frn = u64::from_le_bytes(buf[0..8].try_into().unwrap());
            let mut offset = 8usize;
            while offset + std::mem::size_of::<USN_RECORD_V2>() <= bytes as usize {
                let rec_ptr = buf.as_ptr().add(offset) as *const USN_RECORD_V2;
                let rec_len = (*rec_ptr).RecordLength as usize;
                if rec_len == 0 || offset + rec_len > bytes as usize {
                    break;
                }
                let name_off = (*rec_ptr).FileNameOffset as usize;
                let name_len = (*rec_ptr).FileNameLength as usize;
                if name_off + name_len <= rec_len && name_len >= 2 {
                    let name_ptr = buf.as_ptr().add(offset + name_off) as *const u16;
                    let u16s = std::slice::from_raw_parts(name_ptr, name_len / 2);
                    let name = String::from_utf16_lossy(u16s);
                    let is_dir = ((*rec_ptr).FileAttributes & FILE_ATTRIBUTE_DIRECTORY.0) != 0;
                    index.upsert_node(
                        (*rec_ptr).FileReferenceNumber,
                        (*rec_ptr).ParentFileReferenceNumber,
                        &name,
                        is_dir,
                    );
                }
                offset += rec_len;
            }
            med.StartFileReferenceNumber = next_frn;
        }
        Ok((index, journal.UsnJournalID, journal.NextUsn))
    };
    unsafe {
        let _ = CloseHandle(handle);
    }
    res
}

/// 后台实时监听单个 NTFS 卷的 USN Journal 变更流，空闲几乎 0% CPU。
fn watch_usn_journal(
    drive: char,
    journal_id: u64,
    start_usn: i64,
    index: Arc<RwLock<VolumeIndex>>,
    disposed: Arc<AtomicBool>,
) {
    let Ok(handle) = open_volume_handle(drive) else {
        return;
    };
    let mut read_data = READ_USN_JOURNAL_DATA_V0 {
        StartUsn: start_usn,
        ReasonMask: USN_REASON_FILE_CREATE | USN_REASON_FILE_DELETE | USN_REASON_RENAME_NEW_NAME,
        ReturnOnlyOnClose: 0,
        Timeout: 0,
        BytesToWaitFor: 1,
        UsnJournalID: journal_id,
    };
    let mut buf = vec![0u8; 32 * 1024];

    while !disposed.load(Ordering::SeqCst) {
        let mut bytes = 0u32;
        let ok = unsafe {
            DeviceIoControl(
                handle,
                FSCTL_READ_USN_JOURNAL,
                Some(&read_data as *const _ as *const c_void),
                std::mem::size_of::<READ_USN_JOURNAL_DATA_V0>() as u32,
                Some(buf.as_mut_ptr() as *mut c_void),
                buf.len() as u32,
                Some(&mut bytes),
                None,
            )
            .is_ok()
        };
        if !ok || bytes <= 8 {
            thread::sleep(Duration::from_secs(1));
            continue;
        }
        let next_usn = i64::from_le_bytes(buf[0..8].try_into().unwrap());
        read_data.StartUsn = next_usn;

        if let Ok(mut guard) = index.write() {
            let mut offset = 8usize;
            unsafe {
                while offset + std::mem::size_of::<USN_RECORD_V2>() <= bytes as usize {
                    let rec_ptr = buf.as_ptr().add(offset) as *const USN_RECORD_V2;
                    let rec_len = (*rec_ptr).RecordLength as usize;
                    if rec_len == 0 || offset + rec_len > bytes as usize {
                        break;
                    }
                    let reason = (*rec_ptr).Reason;
                    let frn = (*rec_ptr).FileReferenceNumber;
                    if (reason & USN_REASON_FILE_DELETE) != 0 {
                        guard.remove_node(frn);
                    } else if (reason & (USN_REASON_FILE_CREATE | USN_REASON_RENAME_NEW_NAME)) != 0
                    {
                        let name_off = (*rec_ptr).FileNameOffset as usize;
                        let name_len = (*rec_ptr).FileNameLength as usize;
                        if name_off + name_len <= rec_len && name_len >= 2 {
                            let name_ptr = buf.as_ptr().add(offset + name_off) as *const u16;
                            let u16s = std::slice::from_raw_parts(name_ptr, name_len / 2);
                            let name = String::from_utf16_lossy(u16s);
                            let is_dir =
                                ((*rec_ptr).FileAttributes & FILE_ATTRIBUTE_DIRECTORY.0) != 0;
                            guard.upsert_node(
                                frn,
                                (*rec_ptr).ParentFileReferenceNumber,
                                &name,
                                is_dir,
                            );
                        }
                    }
                    offset += rec_len;
                }
            }
        }
    }

    unsafe {
        let _ = CloseHandle(handle);
    }
}
