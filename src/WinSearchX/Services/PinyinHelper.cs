using System.Text;

namespace WinSearchX.Services;

/// <summary>
/// 中文拼音首字母提取与综合匹配打分工具（基于 GB2312 一级汉字区位 + 补充常用字映射）。
/// </summary>
public static class PinyinHelper
{
    private static readonly Encoding? GbkEncoding;

    private static readonly (int StartCode, char Letter)[] GbAreas =
    {
        (0xB0A1, 'a'), (0xB0C5, 'b'), (0xB2C1, 'c'), (0xB4EE, 'd'),
        (0xB6EA, 'e'), (0xB7A2, 'f'), (0xB8C1, 'g'), (0xB9FE, 'h'),
        (0xBBF7, 'j'), (0xBFA6, 'k'), (0xC0AC, 'l'), (0xC2E8, 'm'),
        (0xC4C3, 'n'), (0xC5B6, 'o'), (0xC5BE, 'p'), (0xC6DA, 'q'),
        (0xC8BB, 'r'), (0xC8F6, 's'), (0xCBFA, 't'), (0xCDDA, 'w'),
        (0xCEF4, 'x'), (0xD1B9, 'y'), (0xD4D1, 'z')
    };

    // 补充 GB2312 二级字及常见软件/系统词汇易用字映射
    private static readonly Dictionary<char, char> ExtraMap = new()
    {
        ['哔'] = 'b', ['哩'] = 'l', ['啰'] = 'l', ['讯'] = 'x', ['钛'] = 't',
        ['喵'] = 'm', ['钉'] = 'd', ['飞'] = 'f', ['剪'] = 'j', ['映'] = 'y',
        ['夸'] = 'k', ['克'] = 'k', ['搜'] = 's', ['狗'] = 'g', ['豆'] = 'd',
        ['包'] = 'b', ['智'] = 'z', ['谱'] = 'p', ['元'] = 'y', ['宝'] = 'b',
        ['骁'] = 'x', ['龙'] = 'l', ['曜'] = 'y', ['启'] = 'q', ['炫'] = 'x'
    };

    static PinyinHelper()
    {
        Encoding.RegisterProvider(CodePagesEncodingProvider.Instance);
        try
        {
            GbkEncoding = Encoding.GetEncoding("GBK");
        }
        catch
        {
            GbkEncoding = null;
        }
    }

    /// <summary>
    /// 提取字符串的拼音首字母序列（英文与数字原样保留小写）。
    /// </summary>
    public static string GetInitials(string? text)
    {
        if (string.IsNullOrWhiteSpace(text)) return string.Empty;

        var sb = new StringBuilder(text.Length);
        foreach (char ch in text)
        {
            if (ch is >= 'a' and <= 'z' or >= '0' and <= '9')
            {
                sb.Append(ch);
            }
            else if (ch is >= 'A' and <= 'Z')
            {
                sb.Append((char)(ch + 32));
            }
            else if (ExtraMap.TryGetValue(ch, out char mapped))
            {
                sb.Append(mapped);
            }
            else if (ch >= 0x4E00 && ch <= 0x9FFF)
            {
                char initial = GetGbInitial(ch);
                if (initial != '\0') sb.Append(initial);
            }
        }
        return sb.ToString();
    }

    private static char GetGbInitial(char ch)
    {
        if (GbkEncoding == null) return '\0';
        byte[] bytes = GbkEncoding.GetBytes(new[] { ch });
        if (bytes.Length != 2) return '\0';

        int code = (bytes[0] << 8) + bytes[1];
        if (code < 0xB0A1 || code > 0xD7F9) return '\0';

        char res = 'a';
        foreach (var (startCode, letter) in GbAreas)
        {
            if (code >= startCode) res = letter;
            else break;
        }
        return res;
    }

    /// <summary>
    /// 综合计算标题、拼音首字母与附加关键词对查询词的匹配分（0 表示不匹配）。
    /// </summary>
    public static int MatchScore(string query, string title, string? pinyinInitials = null, string? keywords = null)
    {
        if (string.IsNullOrWhiteSpace(query)) return 0;
        string q = query.Trim();
        string qLower = q.ToLowerInvariant();
        string tLower = title.ToLowerInvariant();

        if (string.Equals(tLower, qLower, StringComparison.Ordinal)) return 1000;
        if (tLower.StartsWith(qLower, StringComparison.Ordinal)) return 880 - Math.Min(title.Length, 40);

        int idx = tLower.IndexOf(qLower, StringComparison.Ordinal);
        if (idx >= 0) return 740 - Math.Min(idx * 4, 80);

        // 拼音首字母匹配
        string initials = string.IsNullOrEmpty(pinyinInitials) ? GetInitials(title) : pinyinInitials.ToLowerInvariant();
        if (!string.IsNullOrEmpty(initials))
        {
            if (initials.Equals(qLower, StringComparison.Ordinal)) return 820;
            if (initials.StartsWith(qLower, StringComparison.Ordinal)) return 760 - Math.Min(initials.Length, 30);
            int pIdx = initials.IndexOf(qLower, StringComparison.Ordinal);
            if (pIdx >= 0) return 650 - Math.Min(pIdx * 5, 60);
        }

        // 附加关键词匹配（支持空格分词 AND 匹配）
        if (!string.IsNullOrWhiteSpace(keywords))
        {
            string kwLower = keywords.ToLowerInvariant();
            if (kwLower.StartsWith(qLower, StringComparison.Ordinal)) return 690;
            if (kwLower.Contains(qLower, StringComparison.Ordinal)) return 610;
        }

        // 子序列模糊匹配（例如 "vsc" 匹配 "Visual Studio Code"）
        if (qLower.Length >= 2 && IsSubsequence(qLower, tLower))
        {
            return 520;
        }

        return 0;
    }

    private static bool IsSubsequence(string needle, string haystack)
    {
        int i = 0;
        for (int j = 0; j < haystack.Length && i < needle.Length; j++)
        {
            if (needle[i] == haystack[j]) i++;
        }
        return i == needle.Length;
    }
}
