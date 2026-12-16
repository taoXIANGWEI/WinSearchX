using System.Globalization;
using WinSearchX.Models;
using WinSearchX.Native;

namespace WinSearchX.Providers;

/// <summary>
/// 轻量级安全数学表达式计算器（递归下降解析，支持四则运算、乘方、括号、十六进制与常用函数）。
/// </summary>
public sealed class CalculatorProvider : ISearchProvider
{
    public string Name => "计算器";

    public Task<IReadOnlyList<SearchResult>> SearchAsync(string query, CancellationToken cancellationToken)
    {
        string trimmed = query.Trim();
        if (trimmed.Length < 2 || !LooksLikeMath(trimmed))
        {
            return Task.FromResult<IReadOnlyList<SearchResult>>(Array.Empty<SearchResult>());
        }

        if (!TryEvaluate(trimmed, out double value, out string formatted))
        {
            return Task.FromResult<IReadOnlyList<SearchResult>>(Array.Empty<SearchResult>());
        }

        string copyText = formatted;
        string hexVal = TryToHex(value);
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
                ShowInPreview = false,
                Execute = () =>
                {
                    Win32Interop.CopyTextToClipboard(hexVal);
                    return true;
                }
            });
        }

        var result = new SearchResult
        {
            Id = "calc:" + trimmed,
            Title = $"= {formatted}",
            Subtitle = $"{trimmed}  （按 Enter 复制计算结果到剪贴板）",
            Category = SearchCategory.Calculator,
            Score = 960,
            Glyph = "\uE8EF",
            TargetPath = copyText,
            DetailFields = new[]
            {
                ("表达式", trimmed),
                ("十进制结果", formatted),
                ("十六进制", hexVal)
            },
            PrimaryAction = () =>
            {
                Win32Interop.CopyTextToClipboard(copyText);
                return true;
            },
            SecondaryActions = actions
        };

        return Task.FromResult<IReadOnlyList<SearchResult>>(new[] { result });
    }

    private static string TryToHex(double v)
    {
        if (double.IsNaN(v) || double.IsInfinity(v) || Math.Abs(v % 1) > 1e-9 || Math.Abs(v) > long.MaxValue / 2)
            return "不适用";
        return "0x" + ((long)Math.Round(v)).ToString("X", CultureInfo.InvariantCulture);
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
