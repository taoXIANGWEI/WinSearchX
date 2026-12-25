use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::{
    DeleteObject, GetDIBits, GetDC, ReleaseDC, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
    DIB_RGB_COLORS, HBITMAP,
};
use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_NORMAL;
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows::Win32::UI::Shell::{
    IShellItemImageFactory, SHCreateItemFromParsingName, SHGetFileInfoW, SHFILEINFOW, SHGFI_ICON,
    SHGFI_LARGEICON, SIIGBF_ICONONLY,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateIconFromResourceEx, DestroyIcon, DrawIconEx, HICON, DI_NORMAL, LR_DEFAULTCOLOR,
};
use windows::Win32::Graphics::Gdi::{CreateCompatibleDC, CreateDIBSection, DeleteDC, SelectObject};

/// 预乘 Alpha BGRA 像素图标（直接上传至 Direct2D 位图）。
#[derive(Clone)]
pub struct BgraIcon {
    pub width: u32,
    pub height: u32,
    /// BGRA8 预乘像素数据（长度 = width * height * 4）。
    pub pixels: Arc<Vec<u8>>,
}

/// 线程安全应用/文件图标提取与缓存服务。
#[derive(Clone, Default)]
pub struct IconService {
    cache: Arc<Mutex<HashMap<String, Option<BgraIcon>>>>,
}

impl IconService {
    pub fn new() -> Self {
        Self::default()
    }

    /// 优先从缓存获取；未命中时同步提取（建议仅对可见条目或后台预热调用）。
    pub fn get_icon(&self, key: &str, target: &str, is_uwp: bool) -> Option<BgraIcon> {
        {
            let guard = self.cache.lock().unwrap();
            if let Some(cached) = guard.get(key) {
                return cached.clone();
            }
        }
        let icon = extract_icon_pixels(target, is_uwp);
        let mut guard = self.cache.lock().unwrap();
        guard.insert(key.to_string(), icon.clone());
        icon
    }

    pub fn get_cached(&self, key: &str) -> Option<BgraIcon> {
        self.cache.lock().unwrap().get(key).cloned().flatten()
    }
}

fn extract_icon_pixels(target: &str, is_uwp: bool) -> Option<BgraIcon> {
    if target.is_empty() {
        return None;
    }
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let res = (|| {
            // 1. 优先尝试 IShellItemImageFactory（完美支持 UWP / shell:AppsFolder 高清图标与 .lnk）
            let parse_path = if is_uwp && !target.starts_with("shell:") {
                format!("shell:AppsFolder\\{target}")
            } else {
                target.to_string()
            };
            if let Some(bmp) = try_shell_item_image_factory(&parse_path, 48) {
                return Some(bmp);
            }
            if !is_uwp {
                // 2. 回退 SHGetFileInfoW（严格 Unicode SHFILEINFOW）
                return try_shgetfileinfo_icon(target, 32);
            }
            None
        })();
        CoUninitialize();
        res
    }
}

unsafe fn try_shell_item_image_factory(parse_path: &str, size: i32) -> Option<BgraIcon> {
    let path_w = HSTRING::from(parse_path);
    let factory: IShellItemImageFactory =
        SHCreateItemFromParsingName(PCWSTR(path_w.as_ptr()), None).ok()?;
    let hbmp = factory
        .GetImage(SIZE { cx: size, cy: size }, SIIGBF_ICONONLY)
        .ok()?;
    let icon = hbitmap_to_bgra(hbmp);
    let _ = DeleteObject(hbmp);
    icon
}

unsafe fn try_shgetfileinfo_icon(target: &str, size: u32) -> Option<BgraIcon> {
    let path_w = HSTRING::from(target);
    let mut sfi = SHFILEINFOW::default();
    let ret = SHGetFileInfoW(
        PCWSTR(path_w.as_ptr()),
        FILE_ATTRIBUTE_NORMAL,
        Some(&mut sfi),
        std::mem::size_of::<SHFILEINFOW>() as u32,
        SHGFI_ICON | SHGFI_LARGEICON,
    );
    if ret == 0 || sfi.hIcon.0.is_null() {
        return None;
    }
    let icon = hicon_to_bgra(sfi.hIcon, size);
    let _ = DestroyIcon(sfi.hIcon);
    icon
}

unsafe fn hbitmap_to_bgra(hbmp: HBITMAP) -> Option<BgraIcon> {
    let screen_dc = GetDC(None);
    let mut bi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            ..Default::default()
        },
        ..Default::default()
    };
    if GetDIBits(screen_dc, hbmp, 0, 0, None, &mut bi, DIB_RGB_COLORS) == 0 {
        ReleaseDC(None, screen_dc);
        return None;
    }
    let w = bi.bmiHeader.biWidth.unsigned_abs();
    let h = bi.bmiHeader.biHeight.unsigned_abs();
    if w == 0 || h == 0 || w > 512 || h > 512 {
        ReleaseDC(None, screen_dc);
        return None;
    }
    bi.bmiHeader.biWidth = w as i32;
    bi.bmiHeader.biHeight = -(h as i32); // 自上而下
    bi.bmiHeader.biPlanes = 1;
    bi.bmiHeader.biBitCount = 32;
    bi.bmiHeader.biCompression = BI_RGB.0;

    let mut pixels = vec![0u8; (w * h * 4) as usize];
    let lines = GetDIBits(
        screen_dc,
        hbmp,
        0,
        h,
        Some(pixels.as_mut_ptr() as *mut _),
        &mut bi,
        DIB_RGB_COLORS,
    );
    ReleaseDC(None, screen_dc);
    if lines == 0 {
        return None;
    }
    ensure_premultiplied(&mut pixels);
    Some(BgraIcon {
        width: w,
        height: h,
        pixels: Arc::new(pixels),
    })
}

unsafe fn hicon_to_bgra(hicon: HICON, size: u32) -> Option<BgraIcon> {
    let screen_dc = GetDC(None);
    let mem_dc = CreateCompatibleDC(screen_dc);
    let bi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: size as i32,
            biHeight: -(size as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
    let Ok(hbmp) = CreateDIBSection(mem_dc, &bi, DIB_RGB_COLORS, &mut bits, None, 0) else {
        let _ = DeleteDC(mem_dc);
        ReleaseDC(None, screen_dc);
        return None;
    };
    if bits.is_null() {
        let _ = DeleteObject(hbmp);
        let _ = DeleteDC(mem_dc);
        ReleaseDC(None, screen_dc);
        return None;
    }
    let byte_len = (size * size * 4) as usize;
    std::ptr::write_bytes(bits as *mut u8, 0, byte_len);

    let old = SelectObject(mem_dc, hbmp);
    let _ = DrawIconEx(mem_dc, 0, 0, hicon, size as i32, size as i32, 0, None, DI_NORMAL);
    SelectObject(mem_dc, old);

    let mut pixels = vec![0u8; byte_len];
    std::ptr::copy_nonoverlapping(bits as *const u8, pixels.as_mut_ptr(), byte_len);

    let _ = DeleteObject(hbmp);
    let _ = DeleteDC(mem_dc);
    ReleaseDC(None, screen_dc);

    ensure_premultiplied(&mut pixels);
    Some(BgraIcon {
        width: size,
        height: size,
        pixels: Arc::new(pixels),
    })
}

/// 若图标所有 Alpha 字节均为 0（旧版非 32 位图标），自动补全为不透明，否则按预乘格式规范化。
fn ensure_premultiplied(pixels: &mut [u8]) {
    let any_alpha = pixels.chunks_exact(4).any(|p| p[3] != 0);
    if !any_alpha {
        for p in pixels.chunks_exact_mut(4) {
            if p[0] != 0 || p[1] != 0 || p[2] != 0 {
                p[3] = 255;
            }
        }
        return;
    }
    // 将可能未预乘的像素安全限制在 alpha 范围（避免 Direct2D 高亮溢出）
    for p in pixels.chunks_exact_mut(4) {
        let a = p[3] as u32;
        if a < 255 {
            p[0] = ((p[0] as u32).min(a)) as u8;
            p[1] = ((p[1] as u32).min(a)) as u8;
            p[2] = ((p[2] as u32).min(a)) as u8;
        }
    }
}

/// 从内嵌的 `.ico` 文件字节流创建 Win32 `HICON`（用于系统托盘与窗口图标，零外部资源依赖）。
pub fn load_embedded_hicon(ico_bytes: &[u8], desired_size: i32) -> Option<HICON> {
    if ico_bytes.len() < 22 {
        return None;
    }
    let count = u16::from_le_bytes([ico_bytes[4], ico_bytes[5]]) as usize;
    if count == 0 || ico_bytes.len() < 6 + count * 16 {
        return None;
    }
    let mut best_idx = 0usize;
    let mut best_diff = i32::MAX;
    for i in 0..count {
        let off = 6 + i * 16;
        let w = if ico_bytes[off] == 0 {
            256
        } else {
            ico_bytes[off] as i32
        };
        let diff = (w - desired_size).abs();
        if diff < best_diff {
            best_diff = diff;
            best_idx = i;
        }
    }
    let off = 6 + best_idx * 16;
    let size = u32::from_le_bytes([
        ico_bytes[off + 8],
        ico_bytes[off + 9],
        ico_bytes[off + 10],
        ico_bytes[off + 11],
    ]) as usize;
    let offset = u32::from_le_bytes([
        ico_bytes[off + 12],
        ico_bytes[off + 13],
        ico_bytes[off + 14],
        ico_bytes[off + 15],
    ]) as usize;
    if offset.checked_add(size).is_none_or(|end| end > ico_bytes.len()) {
        return None;
    }
    unsafe {
        CreateIconFromResourceEx(
            &ico_bytes[offset..offset + size],
            true,
            0x0003_0000,
            desired_size,
            desired_size,
            LR_DEFAULTCOLOR,
        )
        .ok()
    }
}
