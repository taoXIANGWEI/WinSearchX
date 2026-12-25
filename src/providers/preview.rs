use crate::native::icons::BgraIcon;
use std::fs::{self, File};
use std::io::Read;
use std::path::Path;
use std::sync::Arc;
use windows::core::HSTRING;
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory,
    WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant, WICBitmapPaletteTypeCustom,
    WICDecodeMetadataCacheOnLoad,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
};
use windows::Win32::Foundation::GENERIC_READ;

const IMAGE_EXTS: &[&str] = &["png", "jpg", "jpeg", "bmp", "webp", "gif", "ico"];
const TEXT_EXTS: &[&str] = &[
    "txt", "md", "json", "rs", "cs", "js", "ts", "tsx", "jsx", "py", "xml", "yaml", "yml", "ini",
    "cfg", "log", "bat", "cmd", "ps1", "css", "html", "htm", "sql", "iss", "csproj", "sln", "toml",
    "env", "csv",
];

#[derive(Clone)]
pub struct ImagePreview {
    pub image: BgraIcon,
    pub orig_width: u32,
    pub orig_height: u32,
    pub file_size: u64,
}

#[derive(Clone)]
pub struct TextPreview {
    pub snippet: String,
    pub ext_tag: String,
    pub shown_lines: usize,
    pub truncated: bool,
    pub file_size: u64,
}

pub fn is_image_file(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| IMAGE_EXTS.contains(&e.to_ascii_lowercase().as_str()))
}

pub fn is_text_file(path: &Path) -> bool {
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        if TEXT_EXTS.contains(&ext.to_ascii_lowercase().as_str()) {
            return true;
        }
    }
    if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
        let low = name.to_ascii_lowercase();
        return low == "readme" || low == "license" || low == ".gitignore";
    }
    false
}

/// 读取图片缩略图（通过 WIC 原生解码至 32bpp PBGRA，最大允许 25 MB）。
pub fn load_image_preview(path: &Path) -> Option<ImagePreview> {
    if !is_image_file(path) {
        return None;
    }
    let meta = fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() == 0 || meta.len() > 25 * 1024 * 1024 {
        return None;
    }

    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let res = (|| -> Option<ImagePreview> {
            let factory: IWICImagingFactory =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
            let path_w = HSTRING::from(path.as_os_str());
            let decoder = factory
                .CreateDecoderFromFilename(
                    &path_w,
                    None,
                    GENERIC_READ,
                    WICDecodeMetadataCacheOnLoad,
                )
                .ok()?;
            let frame = decoder.GetFrame(0).ok()?;
            let mut orig_w = 0u32;
            let mut orig_h = 0u32;
            frame.GetSize(&mut orig_w, &mut orig_h).ok()?;
            if orig_w == 0 || orig_h == 0 {
                return None;
            }
            let max_w = 340u32;
            let max_h = 200u32;
            let scale = (max_w as f32 / orig_w as f32)
                .min(max_h as f32 / orig_h as f32)
                .min(1.0);
            let out_w = ((orig_w as f32 * scale).round() as u32).max(1);
            let out_h = ((orig_h as f32 * scale).round() as u32).max(1);

            let scaler = factory.CreateBitmapScaler().ok()?;
            scaler
                .Initialize(&frame, out_w, out_h, WICBitmapInterpolationModeFant)
                .ok()?;

            let conv = factory.CreateFormatConverter().ok()?;
            conv.Initialize(
                &scaler,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeCustom,
            )
            .ok()?;

            let stride = out_w * 4;
            let mut pixels = vec![0u8; (stride * out_h) as usize];
            conv.CopyPixels(std::ptr::null(), stride, &mut pixels).ok()?;

            Some(ImagePreview {
                image: BgraIcon {
                    width: out_w,
                    height: out_h,
                    pixels: Arc::new(pixels),
                },
                orig_width: orig_w,
                orig_height: orig_h,
                file_size: meta.len(),
            })
        })();
        CoUninitialize();
        res
    }
}

/// 读取文本/代码文件前 12 行安全预览片段（含零字节的二进制文件直接拒绝，最大 2 MB）。
pub fn load_text_preview(path: &Path) -> Option<TextPreview> {
    if !is_text_file(path) {
        return None;
    }
    let meta = fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() == 0 || meta.len() > 2 * 1024 * 1024 {
        return None;
    }

    let mut f = File::open(path).ok()?;
    let to_read = (meta.len() as usize).min(16384);
    let mut buf = vec![0u8; to_read];
    let n = f.read(&mut buf).ok()?;
    buf.truncate(n);

    // 过滤包含零字节的伪装文本/二进制文件
    if buf.contains(&0) {
        return None;
    }

    let content = String::from_utf8_lossy(&buf);
    let mut lines: Vec<&str> = Vec::with_capacity(12);
    let mut truncated = meta.len() > to_read as u64;
    for (idx, line) in content.lines().enumerate() {
        if idx >= 12 {
            truncated = true;
            break;
        }
        let clipped = if line.chars().count() > 88 {
            line.chars().take(88).collect::<String>()
        } else {
            line.to_string()
        };
        let _ = clipped;
        lines.push(line);
    }
    if lines.is_empty() {
        return None;
    }
    let snippet = lines
        .iter()
        .map(|l| {
            if l.chars().count() > 96 {
                let t: String = l.chars().take(96).collect();
                format!("{t}…")
            } else {
                l.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("\n");

    let ext_tag = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_uppercase())
        .unwrap_or_else(|| "TEXT".to_string());

    Some(TextPreview {
        snippet,
        ext_tag,
        shown_lines: lines.len(),
        truncated,
        file_size: meta.len(),
    })
}
