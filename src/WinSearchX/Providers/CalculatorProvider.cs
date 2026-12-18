using System.Globalization;
using System.Text.RegularExpressions;
using WinSearchX.Models;
using WinSearchX.Native;

namespace WinSearchX.Providers;

/// <summary>
/// 轻量级安全数学表达式计算器与颜色代码解析器（支持四则运算、乘方、括号、十六进制/二进制、常用函数与 HEX/RGB 色块预览）。
/// </summary>
public sealed class CalculatorProvider : ISearchProvider
{
    public sealed record ColorInfo(
        string NormalizedHex,
        byte A,
        byte R,
        byte G,
        byte B,
        string RgbText,
        string HslText,
        bool IsLightColor);

    private static readonly Regex HexColorRegex = new(
        @"^#([0-9a-fA-F]{3}|[0-9a-fA-F]{6}|[0-9a-fA-F]{8})$",
        RegexOptions.Compiled);

    private static readonly Regex RgbColorRegex = new(
        @"^rgba?\(\s*(\d{1,3})\s*,\s*(\d{1,3})\s*,\s*(\d{1,3})(?:\s*,\s*([0-9]*\.?[0-9]+))?\s*\)$",
        RegexOptions.Compiled | RegexOptions.IgnoreCase);

    public string Name => "计算器与颜色";

    public Task<IReadOnlyList<SearchResult>> SearchAsync(string query, CancellationToken cancellationToken)
    {
        string trimmed = query.Trim();
        if (trimmed.Length < 2)
        {
            return Task.FromResult<IReadOnlyList<SearchResult>>(Array.Empty<SearchResult>());
        }

        // 1. 优先尝试颜色代码解析 (#4CC2FF / #0AF / rgb(76, 194, 255))
        if (TryParseColor(trimmed, out var colorInfo))
        {
            return Task.FromResult<IReadOnlyList<SearchResult>>(new[] { BuildColorResult(trimmed, colorInfo) });
        }

        // 2. 数学表达式解析
        if (!LooksLikeMath(trimmed))
        {
            return Task.FromResult<IReadOnlyList<SearchResult>>(Array.Empty<SearchResult>());
        }

        if (!TryEvaluate(trimmed, out double value, out string formatted))
        {
            return Task.FromResult<IReadOnlyList<SearchResult>>(Array.Empty<SearchResult>());
        }

        string copyText = formatted;
        string hexVal = TryToHex(value);
        string binVal = TryToBinary(value);
        string octVal = TryToOctal(value);

        var actions = new List<SearchAction>
        {
            new SearchAction
            {
                Title = "复制表达式与结果",
                Glyph = "\uE8C8",
                ShortcutHint = "Ctrl+Enter",
                ShowInPreview = true,
                Execute = () =>
                {
                    Win32Interop.CopyTextToClipboard($"{trimmed} = {copyText}");
                    return true;
                }
            }
        };

        if (hexVal != "不适用")
        {
            actions.Add(new SearchAction
            {
                Title = $"复制十六进制 ({hexVal})",
                Glyph = "\uE8EF",
                ShowInPreview = true,
                Execute = () =>
                {
                    Win32Interop.CopyTextToClipboard(hexVal);
                    return true;
                }
            });
        }

        if (binVal != "不适用")
        {
            actions.Add(new SearchAction
            {
                Title = $"复制二进制 ({binVal})",
                Glyph = "\uE943",
                ShowInPreview = false,
                Execute = () =>
                {
                    Win32Interop.CopyTextToClipboard(binVal);
                    return true;
                }
            });
        }

        var detailFields = new List<(string Key, string Value)>
        {
            ("表达式", trimmed),
            ("十进制结果", formatted),
            ("十六进制", hexVal)
        };
        if (binVal != "不适用") detailFields.Add(("二进制", binVal));
        if (octVal != "不适用") detailFields.Add(("八进制", octVal));

        var result = new SearchResult
        {
            Id = "calc:" + trimmed,
            Title = $"= {formatted}",
            Subtitle = $"{trimmed}  （按 Enter 复制计算结果到剪贴板）",
            Category = SearchCategory.Calculator,
            Score = 1250,
            Glyph = "\uE8EF",
            TargetPath = copyText,
            Arguments = $"CALC|{trimmed}|{formatted}|{hexVal}|{binVal}",
            DetailFields = detailFields,
            PrimaryAction = () =>
            {
                Win32Interop.CopyTextToClipboard(copyText);
                return true;
            },
            SecondaryActions = actions
        };

        return Task.FromResult<IReadOnlyList<SearchResult>>(new[] { result });
    }

    private static SearchResult BuildColorResult(string rawQuery, ColorInfo info)
    {
        var actions = new List<SearchAction>
        {
            new SearchAction
            {
                Title = $"复制 RGB ({info.RgbText})",
                Glyph = "\uE8C8",
                ShortcutHint = "Ctrl+Enter",
                ShowInPreview = true,
                Execute = () =>
                {
                    Win32Interop.CopyTextToClipboard(info.RgbText);
                    return true;
                }
            },
            new SearchAction
            {
                Title = $"复制 HSL ({info.HslText})",
                Glyph = "\uE790",
                ShowInPreview = true,
                Execute = () =>
                {
                    Win32Interop.CopyTextToClipboard(info.HslText);
                    return true;
                }
            }
        };

        return new SearchResult
        {
            Id = "color:" + info.NormalizedHex,
            Title = $"颜色 {info.NormalizedHex}",
            Subtitle = $"{info.RgbText} · {info.HslText}（按 Enter 复制 HEX）",
            Category = SearchCategory.Calculator,
            Score = 1240,
            Glyph = "\uE790",
            TargetPath = info.NormalizedHex,
            Arguments = $"COLOR|{info.NormalizedHex}|{info.RgbText}|{info.HslText}|{(info.IsLightColor ? 1 : 0)}|{info.A},{info.R},{info.G},{info.B}",
            DetailFields = new[]
            {
                ("输入值", rawQuery),
                ("HEX", info.NormalizedHex),
                ("RGB", info.RgbText),
                ("HSL", info.HslText)
            },
            PrimaryAction = () =>
            {
                Win32Interop.CopyTextToClipboard(info.NormalizedHex);
                return true;
            },
            SecondaryActions = actions
        };
    }

    /// <summary>
    /// 解析 #RGB、#RRGGBB、#AARRGGBB 或 rgb(r,g,b)/rgba(r,g,b,a) 颜色字符串。
    /// </summary>
    public static bool TryParseColor(string input, out ColorInfo info)
    {
        info = null!;
        if (string.IsNullOrWhiteSpace(input)) return false;
        string s = input.Trim();

        byte a = 255, r = 0, g = 0, b = 0;
        var hexMatch = HexColorRegex.Match(s);
        if (hexMatch.Success)
        {
            string h = hexMatch.Groups[1].Value.ToUpperInvariant();
            if (h.Length == 3)
            {
                r = byte.Parse($"{h[0]}{h[0]}", NumberStyles.HexNumber, CultureInfo.InvariantCulture);
                g = byte.Parse($"{h[1]}{h[1]}", NumberStyles.HexNumber, CultureInfo.InvariantCulture);
                b = byte.Parse($"{h[2]}{h[2]}", NumberStyles.HexNumber, CultureInfo.InvariantCulture);
            }
            else if (h.Length == 6)
            {
                r = byte.Parse(h[0..2], NumberStyles.HexNumber, CultureInfo.InvariantCulture);
                g = byte.Parse(h[2..4], NumberStyles.HexNumber, CultureInfo.InvariantCulture);
                b = byte.Parse(h[4..6], NumberStyles.HexNumber, CultureInfo.InvariantCulture);
            }
            else
            {
                a = byte.Parse(h[0..2], NumberStyles.HexNumber, CultureInfo.InvariantCulture);
                r = byte.Parse(h[2..4], NumberStyles.HexNumber, CultureInfo.InvariantCulture);
                g = byte.Parse(h[4..6], NumberStyles.HexNumber, CultureInfo.InvariantCulture);
                b = byte.Parse(h[6..8], NumberStyles.HexNumber, CultureInfo.InvariantCulture);
            }
        }
        else
        {
            var rgbMatch = RgbColorRegex.Match(s);
            if (!rgbMatch.Success) return false;

            if (!int.TryParse(rgbMatch.Groups[1].Value, out int ri) || ri is < 0 or > 255 ||
                !int.TryParse(rgbMatch.Groups[2].Value, out int gi) || gi is < 0 or > 255 ||
                !int.TryParse(rgbMatch.Groups[3].Value, out int bi) || bi is < 0 or > 255)
            {
                return false;
            }

            r = (byte)ri;
            g = (byte)gi;
            b = (byte)bi;

            if (rgbMatch.Groups[4].Success)
            {
                if (!double.TryParse(rgbMatch.Groups[4].Value, NumberStyles.Float, CultureInfo.InvariantCulture, out double af) ||
                    af is < 0.0 or > 1.0)
                {
                    return false;
                }
                a = (byte)Math.Round(af * 255.0);
            }
        }

        string normHex = a == 255
            ? $"#{r:X2}{g:X2}{b:X2}"
            : $"#{a:X2}{r:X2}{g:X2}{b:X2}";
        string rgbText = a == 255
            ? $"rgb({r}, {g}, {b})"
            : $"rgba({r}, {g}, {b}, {(a / 255.0).ToString("0.##", CultureInfo.InvariantCulture)})";

        (int hDeg, int sPct, int lPct) = RgbToHsl(r, g, b);
        string hslText = $"hsl({hDeg}°, {sPct}%, {lPct}%)";
        double luminance = 0.299 * r + 0.587 * g + 0.114 * b;

        info = new ColorInfo(normHex, a, r, g, b, rgbText, hslText, luminance > 160);
        return true;
    }

    private static (int H, int S, int L) RgbToHsl(byte rByte, byte gByte, byte bByte)
    {
        double r = rByte / 255.0;
        double g = gByte / 255.0;
        double b = bByte / 255.0;
        double max = Math.Max(r, Math.Max(g, b));
        double min = Math.Min(r, Math.Min(g, b));
        double l = (max + min) / 2.0;

        double h = 0;
        double s = 0;
        if (Math.Abs(max - min) > 1e-6)
        {
            double d = max - min;
            s = l > 0.5 ? d / (2.0 - max - min) : d / (max + min);
            if (Math.Abs(max - r) < 1e-6) h = (g - b) / d + (g < b ? 6 : 0);
            else if (Math.Abs(max - g) < 1e-6) h = (b - r) / d + 2;
            else h = (r - g) / d + 4;
            h /= 6.0;
        }

        return ((int)Math.Round(h * 360.0) % 360, (int)Math.Round(s * 100.0), (int)Math.Round(l * 100.0));
    }

    private static string TryToHex(double v)
    {
        if (double.IsNaN(v) || double.IsInfinity(v) || Math.Abs(v % 1) > 1e-9 || Math.Abs(v) > long.MaxValue / 2)
            return "不适用";
        return "0x" + ((long)Math.Round(v)).ToString("X", CultureInfo.InvariantCulture);
    }

    private static string TryToBinary(double v)
    {
        if (double.IsNaN(v) || double.IsInfinity(v) || Math.Abs(v % 1) > 1e-9 || v < 0 || v > uint.MaxValue)
            return "不适用";
        long n = (long)Math.Round(v);
        return "0b" + Convert.ToString(n, 2);
    }

    private static string TryToOctal(double v)
    {
        if (double.IsNaN(v) || double.IsInfinity(v) || Math.Abs(v % 1) > 1e-9 || v < 0 || v > uint.MaxValue)
            return "不适用";
        long n = (long)Math.Round(v);
        return "0o" + Convert.ToString(n, 8);
    }

    private static bool LooksLikeMath(string s)
    {
        if (s.StartsWith("0x", StringComparison.OrdinalIgnoreCase)) return true;
        bool hasDigit = false;
        bool hasOpOrFunc = false;
        foreach (char c in s)
        {
            if (char.IsDigit(c)) hasDigit = true;
            else if (c is '+' or '-' or '*' or '/' or '%' or '^' or '(' or ')') hasOpOrFunc = true;
        }
        return hasDigit && hasOpOrFunc;
    }

    public static bool TryEvaluate(string expr, out double result, out string formatted)
    {
        result = 0;
        formatted = string.Empty;
        try
        {
            var parser = new Parser(expr);
            double val = parser.ParseAll();
            if (double.IsNaN(val) || double.IsInfinity(val)) return false;

            // 消除浮点精度微小尾差（例如 0.1 + 0.2）
            double rounded = Math.Round(val, 10);
            if (Math.Abs(val - rounded) < 1e-12) val = rounded;

            result = val;
            formatted = val.ToString("G15", CultureInfo.InvariantCulture);
            return true;
        }
        catch
        {
            return false;
        }
    }

    private sealed class Parser
    {
        private readonly string _s;
        private int _pos;

        public Parser(string s) => _s = s;

        public double ParseAll()
        {
            double v = ParseAddSub();
            SkipWhite();
            if (_pos < _s.Length) throw new FormatException("存在无法识别的多余字符");
            return v;
        }

        private void SkipWhite()
        {
            while (_pos < _s.Length && char.IsWhiteSpace(_s[_pos])) _pos++;
        }

        private double ParseAddSub()
        {
            double left = ParseMulDiv();
            while (true)
            {
                SkipWhite();
                if (_pos >= _s.Length) break;
                char op = _s[_pos];
                if (op != '+' && op != '-') break;
                _pos++;
                double right = ParseMulDiv();
                left = op == '+' ? left + right : left - right;
            }
            return left;
        }

        private double ParseMulDiv()
        {
            double left = ParsePower();
            while (true)
            {
                SkipWhite();
                if (_pos >= _s.Length) break;
                char op = _s[_pos];
                if (op != '*' && op != '/' && op != '%') break;
                _pos++;
                double right = ParsePower();
                if (op == '*') left *= right;
                else if (op == '/') left = right == 0 ? throw new DivideByZeroException() : left / right;
                else left = right == 0 ? throw new DivideByZeroException() : left % right;
            }
            return left;
        }

        private double ParsePower()
        {
            double left = ParseUnary();
            SkipWhite();
            if (_pos < _s.Length && _s[_pos] == '^')
            {
                _pos++;
                double right = ParsePower();
                return Math.Pow(left, right);
            }
            return left;
        }

        private double ParseUnary()
        {
            SkipWhite();
            if (_pos < _s.Length && (_s[_pos] == '+' || _s[_pos] == '-'))
            {
                char op = _s[_pos++];
                double v = ParseUnary();
                return op == '-' ? -v : v;
            }
            return ParsePrimary();
        }

        private double ParsePrimary()
        {
            SkipWhite();
            if (_pos >= _s.Length) throw new FormatException("表达式不完整");

            if (_s[_pos] == '(')
            {
                _pos++;
                double inner = ParseAddSub();
                SkipWhite();
                if (_pos >= _s.Length || _s[_pos] != ')') throw new FormatException("缺少右括号");
                _pos++;
                return inner;
            }

            // 十六进制字面量 0x...
            if (_pos + 2 < _s.Length && _s[_pos] == '0' && (_s[_pos + 1] == 'x' || _s[_pos + 1] == 'X'))
            {
                _pos += 2;
                int start = _pos;
                while (_pos < _s.Length && IsHexDigit(_s[_pos])) _pos++;
                if (_pos == start) throw new FormatException("无效十六进制数字");
                return long.Parse(_s[start.._pos], NumberStyles.HexNumber, CultureInfo.InvariantCulture);
            }

            // 数字
            if (char.IsDigit(_s[_pos]) || _s[_pos] == '.')
            {
                int start = _pos;
                while (_pos < _s.Length && (char.IsDigit(_s[_pos]) || _s[_pos] == '.')) _pos++;
                return double.Parse(_s[start.._pos], CultureInfo.InvariantCulture);
            }

            // 常量与函数名
            if (char.IsLetter(_s[_pos]))
            {
                int start = _pos;
                while (_pos < _s.Length && char.IsLetterOrDigit(_s[_pos])) _pos++;
                string ident = _s[start.._pos].ToLowerInvariant();
                if (ident == "pi") return Math.PI;
                if (ident == "e") return Math.E;

                SkipWhite();
                if (_pos >= _s.Length || _s[_pos] != '(') throw new FormatException("未知标识符");
                _pos++;
                double arg = ParseAddSub();
                SkipWhite();
                if (_pos >= _s.Length || _s[_pos] != ')') throw new FormatException("函数缺少右括号");
                _pos++;

                return ident switch
                {
                    "sqrt" => Math.Sqrt(arg),
                    "abs" => Math.Abs(arg),
                    "sin" => Math.Sin(arg),
                    "cos" => Math.Cos(arg),
                    "tan" => Math.Tan(arg),
                    "log" => Math.Log10(arg),
                    "ln" => Math.Log(arg),
                    "round" => Math.Round(arg),
                    "floor" => Math.Floor(arg),
                    "ceil" => Math.Ceiling(arg),
                    _ => throw new FormatException("不支持的函数")
                };
            }

            throw new FormatException("意外字符");
        }

        private static bool IsHexDigit(char c) =>
            c is >= '0' and <= '9' or >= 'a' and <= 'f' or >= 'A' and <= 'F';
    }
}
