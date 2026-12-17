using System.IO;
using System.Text;
using System.Windows.Media;
using System.Windows.Media.Imaging;

namespace WinSearchX.Services;

/// <summary>
/// 富媒体右侧预览加载器：异步生成图片缩略图与像素尺寸，以及文本/代码文件安全头部片段。
/// </summary>
public static class RichPreviewService
{
    public sealed record ImagePreviewData(ImageSource Image, int PixelWidth, int PixelHeight, long FileSizeBytes);

    public sealed record TextPreviewData(string Snippet, string ExtensionTag, int ShownLines, bool Truncated, long FileSizeBytes);

    private static readonly HashSet<string> ImageExtensions = new(StringComparer.OrdinalIgnoreCase)
    {
        ".png", ".jpg", ".jpeg", ".bmp", ".webp", ".gif", ".ico"
    };

    private static readonly HashSet<string> TextExtensions = new(StringComparer.OrdinalIgnoreCase)
    {
        ".txt", ".md", ".json", ".cs", ".js", ".ts", ".tsx", ".jsx", ".py",
        ".xml", ".yaml", ".yml", ".ini", ".cfg", ".log", ".bat", ".cmd",
        ".ps1", ".css", ".html", ".htm", ".sql", ".iss", ".csproj", ".sln",
        ".gitignore", ".toml", ".env", ".csv"
    };

    public static bool IsImageFile(string? path)
    {
        if (string.IsNullOrWhiteSpace(path)) return false;
        return ImageExtensions.Contains(Path.GetExtension(path));
    }

    public static bool IsTextPreviewFile(string? path)
    {
        if (string.IsNullOrWhiteSpace(path)) return false;
        string ext = Path.GetExtension(path);
        if (TextExtensions.Contains(ext)) return true;
        string name = Path.GetFileName(path);
        return string.Equals(name, "README", StringComparison.OrdinalIgnoreCase) ||
               string.Equals(name, "LICENSE", StringComparison.OrdinalIgnoreCase) ||
               string.Equals(name, ".gitignore", StringComparison.OrdinalIgnoreCase);
    }

    /// <summary>
    /// 异步加载图片文件的缩略图并读出真实像素分辨率（最大允许 25 MB，返回已 Freeze 的 ImageSource）。
    /// </summary>
    public static Task<ImagePreviewData?> LoadImagePreviewAsync(string path, CancellationToken ct = default)
    {
        return Task.Run(() =>
        {
            if (ct.IsCancellationRequested || !IsImageFile(path)) return null;
            try
            {
                var fi = new FileInfo(path);
                if (!fi.Exists || fi.Length <= 0 || fi.Length > 25L * 1024 * 1024) return null;

                int origWidth = 0;
                int origHeight = 0;
                using (var metaStream = new FileStream(path, FileMode.Open, FileAccess.Read, FileShare.ReadWrite))
                {
                    var frame = BitmapFrame.Create(metaStream, BitmapCreateOptions.DelayCreation, BitmapCacheOption.None);
                    origWidth = frame.PixelWidth;
                    origHeight = frame.PixelHeight;
                }

                if (ct.IsCancellationRequested) return null;

                var bmp = new BitmapImage();
                using (var imgStream = new FileStream(path, FileMode.Open, FileAccess.Read, FileShare.ReadWrite))
                {
                    bmp.BeginInit();
                    bmp.StreamSource = imgStream;
                    bmp.CacheOption = BitmapCacheOption.OnLoad;
                    bmp.CreateOptions = BitmapCreateOptions.IgnoreColorProfile;
                    if (origWidth > 360 || origWidth == 0)
                    {
                        bmp.DecodePixelWidth = 360;
                    }
                    bmp.EndInit();
                }
                bmp.Freeze();

                if (origWidth <= 0) origWidth = bmp.PixelWidth;
                if (origHeight <= 0) origHeight = bmp.PixelHeight;
                return new ImagePreviewData(bmp, origWidth, origHeight, fi.Length);
            }
            catch
            {
                return null;
            }
        }, ct);
    }

    /// <summary>
    /// 异步读取文本/代码文件前 12 行安全片段（过滤含零字节的二进制文件，最大 2 MB）。
    /// </summary>
    public static Task<TextPreviewData?> LoadTextPreviewAsync(string path, CancellationToken ct = default)
    {
        return Task.Run(() => LoadTextPreviewSync(path, ct), ct);
    }

    public static TextPreviewData? LoadTextPreviewSync(string path, CancellationToken ct = default)
    {
        if (ct.IsCancellationRequested || !IsTextPreviewFile(path)) return null;
        try
        {
            var fi = new FileInfo(path);
            if (!fi.Exists || fi.Length <= 0 || fi.Length > 2L * 1024 * 1024) return null;

            const int MaxReadBytes = 8192;
            int toRead = (int)Math.Min(fi.Length, MaxReadBytes);
            byte[] buf = new byte[toRead];
            int bytesRead = 0;

            using (var fs = new FileStream(path, FileMode.Open, FileAccess.Read, FileShare.ReadWrite))
            {
                while (bytesRead < toRead)
                {
                    if (ct.IsCancellationRequested) return null;
                    int r = fs.Read(buf, bytesRead, toRead - bytesRead);
                    if (r <= 0) break;
                    bytesRead += r;
                }
            }

            if (bytesRead == 0) return null;

            // 检测零字节：若存在则视为二进制文件，拒绝作为代码片段预览
            for (int i = 0; i < bytesRead; i++)
            {
                if (buf[i] == 0) return null;
            }

            string decoded = DecodeSafeText(buf, bytesRead);
            string[] lines = decoded.Replace("\r\n", "\n").Replace('\r', '\n').Split('\n');

            const int MaxLines = 12;
            const int MaxChars = 720;
            var sb = new StringBuilder();
            int shown = 0;
            bool truncated = fi.Length > bytesRead || lines.Length > MaxLines;

            for (int i = 0; i < lines.Length && shown < MaxLines; i++)
            {
                string line = lines[i];
                if (sb.Length + line.Length + 1 > MaxChars)
                {
                    int avail = Math.Max(0, MaxChars - sb.Length);
                    if (avail > 0) sb.Append(line.AsSpan(0, Math.Min(avail, line.Length)));
                    truncated = true;
                    shown++;
                    break;
                }
                if (shown > 0) sb.Append('\n');
                sb.Append(line);
                shown++;
            }

            string snippet = sb.ToString();
            if (string.IsNullOrWhiteSpace(snippet)) return null;

            string ext = Path.GetExtension(path).TrimStart('.').ToUpperInvariant();
            if (string.IsNullOrEmpty(ext)) ext = "TEXT";

            return new TextPreviewData(snippet, ext, shown, truncated, fi.Length);
        }
        catch
        {
            return null;
        }
    }

    private static string DecodeSafeText(byte[] buf, int length)
    {
        // BOM 检测
        if (length >= 3 && buf[0] == 0xEF && buf[1] == 0xBB && buf[2] == 0xBF)
        {
            return Encoding.UTF8.GetString(buf, 3, length - 3);
        }

        try
        {
            var strictUtf8 = new UTF8Encoding(encoderShouldEmitUTF8Identifier: false, throwOnInvalidBytes: true);
            return strictUtf8.GetString(buf, 0, length);
        }
        catch
        {
            try
            {
                Encoding.RegisterProvider(CodePagesEncodingProvider.Instance);
                return Encoding.GetEncoding("GBK").GetString(buf, 0, length);
            }
            catch
            {
                return Encoding.Latin1.GetString(buf, 0, length);
            }
        }
    }
}
