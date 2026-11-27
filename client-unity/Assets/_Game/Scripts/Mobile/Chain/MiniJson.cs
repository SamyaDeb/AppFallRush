using System;
using System.Collections.Generic;
using System.Globalization;
using System.Text;

namespace FallRush.Mobile.Chain
{
    /// <summary>
    /// Minimal JSON reader for the chain config's polymorphic instruction specs (JsonUtility cannot read
    /// <c>{"u8": "$slot"}</c> next to <c>{"u8": 3}</c>). Objects → Dictionary&lt;string, object&gt;, arrays → List&lt;object&gt;,
    /// numbers → double, plus string / bool / null. Throws FormatException on bad input, and ONLY FormatException
    /// (red team M2 #4: it parses untrusted gateway frames): nesting deeper than <see cref="MaxDepth"/> and truncated or
    /// non-hex <c>\u</c> escapes are FormatExceptions too, never a stack overflow or an ArgumentOutOfRange.
    /// </summary>
    public static class MiniJson
    {
        public const int MaxDepth = 32;

        public static object Parse(string s)
        {
            if (s == null)
                throw new FormatException("null input");
            var i = 0;
            var v = Value(s, ref i, 0);
            Ws(s, ref i);
            if (i != s.Length)
                throw new FormatException("trailing data at " + i);
            return v;
        }

        public static Dictionary<string, object> Obj(object o) => o as Dictionary<string, object>;

        public static object Get(object o, string key) => o is Dictionary<string, object> d && d.TryGetValue(key, out var v) ? v : null;

        public static string Str(object o, string key) => Get(o, key) as string;

        public static bool Bool(object o, string key) => Get(o, key) is bool b && b;

        private static void Ws(string s, ref int i)
        {
            while (i < s.Length && char.IsWhiteSpace(s[i]))
                i++;
        }

        private static object Value(string s, ref int i, int depth)
        {
            if (depth > MaxDepth)
                throw new FormatException("nesting deeper than " + MaxDepth);
            Ws(s, ref i);
            if (i >= s.Length)
                throw new FormatException("unexpected end");
            var c = s[i];
            if (c == '{')
            {
                i++;
                var d = new Dictionary<string, object>();
                Ws(s, ref i);
                if (i < s.Length && s[i] == '}') { i++; return d; }
                for (;;)
                {
                    Ws(s, ref i);
                    var k = String(s, ref i);
                    Ws(s, ref i);
                    Expect(s, ref i, ':');
                    d[k] = Value(s, ref i, depth + 1);
                    Ws(s, ref i);
                    if (i < s.Length && s[i] == ',') { i++; continue; }
                    Expect(s, ref i, '}');
                    return d;
                }
            }

            if (c == '[')
            {
                i++;
                var l = new List<object>();
                Ws(s, ref i);
                if (i < s.Length && s[i] == ']') { i++; return l; }
                for (;;)
                {
                    l.Add(Value(s, ref i, depth + 1));
                    Ws(s, ref i);
                    if (i < s.Length && s[i] == ',') { i++; continue; }
                    Expect(s, ref i, ']');
                    return l;
                }
            }

            if (c == '"')
                return String(s, ref i);
            if (Word(s, ref i, "true")) return true;
            if (Word(s, ref i, "false")) return false;
            if (Word(s, ref i, "null")) return null;
            var st = i;
            while (i < s.Length && "+-0123456789.eE".IndexOf(s[i]) >= 0)
                i++;
            if (st == i)
                throw new FormatException("bad value at " + st);
            if (!double.TryParse(s.Substring(st, i - st), NumberStyles.Float, CultureInfo.InvariantCulture, out var num))
                throw new FormatException("bad number at " + st);
            return num;
        }

        private static bool Word(string s, ref int i, string w)
        {
            if (string.CompareOrdinal(s, i, w, 0, w.Length) != 0)
                return false;
            i += w.Length;
            return true;
        }

        private static void Expect(string s, ref int i, char c)
        {
            if (i >= s.Length || s[i] != c)
                throw new FormatException($"expected '{c}' at {i}");
            i++;
        }

        private static string String(string s, ref int i)
        {
            Expect(s, ref i, '"');
            var sb = new StringBuilder();
            while (i < s.Length)
            {
                var c = s[i++];
                if (c == '"')
                    return sb.ToString();
                if (c != '\\')
                {
                    sb.Append(c);
                    continue;
                }

                if (i >= s.Length)
                    break;
                var e = s[i++];
                switch (e)
                {
                    case 'n': sb.Append('\n'); break;
                    case 't': sb.Append('\t'); break;
                    case 'r': sb.Append('\r'); break;
                    case 'b': sb.Append('\b'); break;
                    case 'f': sb.Append('\f'); break;
                    case 'u':
                        if (i + 4 > s.Length || !int.TryParse(s.Substring(i, 4), NumberStyles.AllowHexSpecifier, CultureInfo.InvariantCulture, out var cp))
                            throw new FormatException("bad \\u escape at " + i);
                        sb.Append((char)cp);
                        i += 4;
                        break;
                    default: sb.Append(e); break;
                }
            }

            throw new FormatException("unterminated string");
        }
    }
}
