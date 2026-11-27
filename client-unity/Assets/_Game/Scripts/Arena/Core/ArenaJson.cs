using System;
using System.Text;

namespace FallRush.Arena
{
    public sealed class ArenaJsonException : Exception
    {
        public readonly int Position;

        public ArenaJsonException(string message, int position) : base(message + " at byte " + position)
        {
            Position = position;
        }
    }

    /// <summary>
    /// A small forward-only JSON reader over a UTF-8 byte span (no System.Text.Json / Newtonsoft: neither ships in Unity
    /// WebGL). Allocation-free for keys, numbers, booleans, enum-like strings (matched against ASCII constants in place)
    /// and base64 decoded into caller buffers; only real string values materialise (<see cref="ReadString"/>).
    /// <para>Pattern: <c>r.BeginObject(); while (r.NextKey(out var k)) { if (r.KeyIs(k, "tick")) … else r.SkipValue(); }</c>
    /// and <c>r.BeginArray(); while (r.NextElement()) { … }</c>.</para>
    /// </summary>
    public struct ArenaJson
    {
        private readonly byte[] _s;
        private readonly int _end;
        private int _i;

        public ArenaJson(byte[] utf8, int offset, int length)
        {
            _s = utf8 ?? Array.Empty<byte>();
            _i = offset;
            _end = offset + length;
        }

        public int Position
        {
            get => _i;
            set => _i = value;
        }

        public byte[] Source => _s;

        /// <summary>A key token: its position and length in the source (without quotes).</summary>
        public struct Key
        {
            public int Start;
            public int Length;
            public bool Escaped;
        }

        public void SkipWs()
        {
            while (_i < _end)
            {
                var c = _s[_i];
                if (c == ' ' || c == '\n' || c == '\r' || c == '\t')
                    _i++;
                else
                    break;
            }
        }

        public bool AtEnd
        {
            get
            {
                SkipWs();
                return _i >= _end;
            }
        }

        public byte Peek()
        {
            SkipWs();
            return _i < _end ? _s[_i] : (byte)0;
        }

        public void Expect(char c)
        {
            SkipWs();
            if (_i >= _end || _s[_i] != c)
                throw Error("expected '" + c + "'");
            _i++;
        }

        public ArenaJsonException Error(string what) => new ArenaJsonException(what, _i);

        // ---------------------------------------------------------------- containers

        public void BeginObject() => Expect('{');

        /// <summary>Reads the next key and its ':'; false (and consumes '}') at the end of the object.</summary>
        public bool NextKey(out Key key)
        {
            SkipWs();
            if (_i >= _end)
                throw Error("unterminated object");
            var c = _s[_i];
            if (c == '}')
            {
                _i++;
                key = default;
                return false;
            }

            if (c == ',')
            {
                _i++;
                SkipWs();
            }

            ReadStringToken(out var st, out var len, out var esc);
            key = new Key { Start = st, Length = len, Escaped = esc };
            Expect(':');
            return true;
        }

        /// <summary>Compares a key with an ASCII name.</summary>
        public bool KeyIs(in Key k, string name) => !k.Escaped && Equal(k.Start, k.Length, name);

        private bool Equal(int start, int len, string ascii)
        {
            if (len != ascii.Length)
                return false;
            for (var j = 0; j < len; j++)
                if (_s[start + j] != ascii[j])
                    return false;
            return true;
        }

        public void BeginArray() => Expect('[');

        /// <summary>True when another element follows (consumes a separating ','); false (and consumes ']') at the end.</summary>
        public bool NextElement()
        {
            SkipWs();
            if (_i >= _end)
                throw Error("unterminated array");
            var c = _s[_i];
            if (c == ']')
            {
                _i++;
                return false;
            }

            if (c == ',')
            {
                _i++;
                SkipWs();
                if (_i < _end && _s[_i] == ']')
                    throw Error("trailing comma");
            }

            return true;
        }

        // ---------------------------------------------------------------- scalars

        public bool TryReadNull()
        {
            SkipWs();
            if (_i + 4 <= _end && _s[_i] == 'n' && _s[_i + 1] == 'u' && _s[_i + 2] == 'l' && _s[_i + 3] == 'l')
            {
                _i += 4;
                return true;
            }

            return false;
        }

        public bool ReadBool()
        {
            SkipWs();
            if (_i + 4 <= _end && Equal(_i, 4, "true"))
            {
                _i += 4;
                return true;
            }

            if (_i + 5 <= _end && Equal(_i, 5, "false"))
            {
                _i += 5;
                return false;
            }

            if (TryReadNull())
                return false;
            throw Error("expected a boolean");
        }

        /// <summary>An integer (a fractional / exponent number is truncated; null gives <paramref name="ifNull"/>).</summary>
        public long ReadLong(long ifNull = 0)
        {
            SkipWs();
            if (_i >= _end)
                throw Error("expected a number");
            if (_s[_i] == 'n' && TryReadNull())
                return ifNull;
            var start = _i;
            var neg = false;
            if (_s[_i] == '-')
            {
                neg = true;
                _i++;
            }

            long v = 0;
            var digits = 0;
            while (_i < _end)
            {
                var c = _s[_i];
                if (c < '0' || c > '9')
                    break;
                // saturate instead of wrapping
                v = v > (long.MaxValue - 9) / 10 ? long.MaxValue : v * 10 + (c - '0');
                _i++;
                digits++;
            }

            if (digits == 0)
                throw Error("expected a number");
            if (_i < _end)
            {
                var c = _s[_i];
                if (c == '.' || c == 'e' || c == 'E')
                {
                    _i = start;
                    var d = ReadDouble();
                    if (double.IsNaN(d))
                        return 0;
                    return d >= 9.2e18 ? long.MaxValue : d <= -9.2e18 ? long.MinValue : (long)d;
                }
            }

            return neg ? -v : v;
        }

        /// <summary>An int, clamped (never wrapped) to the int range.</summary>
        public int ReadInt(int ifNull = 0)
        {
            var v = ReadLong(ifNull);
            return v > int.MaxValue ? int.MaxValue : v < int.MinValue ? int.MinValue : (int)v;
        }

        private static readonly double[] Pow10 =
        {
            1e0, 1e1, 1e2, 1e3, 1e4, 1e5, 1e6, 1e7, 1e8, 1e9, 1e10, 1e11, 1e12, 1e13, 1e14, 1e15, 1e16, 1e17, 1e18, 1e19, 1e20, 1e21, 1e22,
        };

        /// <summary>A number as a double (within an ulp or two for ≤ 17 significant digits; null gives NaN).</summary>
        public double ReadDouble()
        {
            SkipWs();
            if (_i >= _end)
                throw Error("expected a number");
            if (_s[_i] == 'n' && TryReadNull())
                return double.NaN;
            var neg = false;
            if (_s[_i] == '-')
            {
                neg = true;
                _i++;
            }

            ulong mant = 0;
            var exp = 0;
            var digits = 0;
            var sig = 0;
            while (_i < _end && _s[_i] >= '0' && _s[_i] <= '9')
            {
                if (sig < 19)
                {
                    mant = mant * 10 + (ulong)(_s[_i] - '0');
                    if (mant != 0)
                        sig++;
                }
                else
                {
                    exp++;
                }

                _i++;
                digits++;
            }

            if (_i < _end && _s[_i] == '.')
            {
                _i++;
                while (_i < _end && _s[_i] >= '0' && _s[_i] <= '9')
                {
                    if (sig < 19)
                    {
                        mant = mant * 10 + (ulong)(_s[_i] - '0');
                        if (mant != 0)
                            sig++;
                        exp--;
                    }

                    _i++;
                    digits++;
                }
            }

            if (digits == 0)
                throw Error("expected a number");
            if (_i < _end && (_s[_i] == 'e' || _s[_i] == 'E'))
            {
                _i++;
                var eneg = false;
                if (_i < _end && (_s[_i] == '+' || _s[_i] == '-'))
                {
                    eneg = _s[_i] == '-';
                    _i++;
                }

                var e = 0;
                while (_i < _end && _s[_i] >= '0' && _s[_i] <= '9')
                {
                    if (e < 10000)
                        e = e * 10 + (_s[_i] - '0');
                    _i++;
                }

                exp += eneg ? -e : e;
            }

            double d = mant;
            if (exp > 0)
                d = exp < Pow10.Length ? d * Pow10[exp] : d * Math.Pow(10, exp);
            else if (exp < 0)
                d = -exp < Pow10.Length ? d / Pow10[-exp] : d / Math.Pow(10, -exp);
            return neg ? -d : d;
        }

        /// <summary>Reads a string token in place: start/length of the raw bytes between the quotes.</summary>
        public void ReadStringToken(out int start, out int length, out bool escaped)
        {
            SkipWs();
            if (_i >= _end || _s[_i] != '"')
                throw Error("expected a string");
            _i++;
            start = _i;
            escaped = false;
            while (_i < _end)
            {
                var c = _s[_i];
                if (c == '"')
                {
                    length = _i - start;
                    _i++;
                    return;
                }

                if (c == '\\')
                {
                    escaped = true;
                    _i += 2;
                    continue;
                }

                _i++;
            }

            throw Error("unterminated string");
        }

        /// <summary>A string value (null for JSON null). Allocates.</summary>
        public string ReadString()
        {
            if (TryReadNull())
                return null;
            ReadStringToken(out var st, out var len, out var esc);
            var raw = Encoding.UTF8.GetString(_s, st, len);
            return esc ? Unescape(raw) : raw;
        }

        /// <summary>Reads a string and returns the matching constant from <paramref name="known"/> (no allocation), or a
        /// fresh string when none matches. <paramref name="index"/> is the match index or −1.</summary>
        public string ReadStringKnown(string[] known, out int index)
        {
            index = -1;
            if (TryReadNull())
                return null;
            ReadStringToken(out var st, out var len, out var esc);
            if (!esc)
            {
                for (var k = 0; k < known.Length; k++)
                {
                    if (Equal(st, len, known[k]))
                    {
                        index = k;
                        return known[k];
                    }
                }

                return Encoding.UTF8.GetString(_s, st, len);
            }

            var u = Unescape(Encoding.UTF8.GetString(_s, st, len));
            index = Array.IndexOf(known, u);
            return index >= 0 ? known[index] : u;
        }

        /// <summary>The key's text (allocates; for maps keyed by id such as market odds).</summary>
        public string KeyString(in Key k)
        {
            var raw = Encoding.UTF8.GetString(_s, k.Start, k.Length);
            return k.Escaped ? Unescape(raw) : raw;
        }

        private static string Unescape(string s)
        {
            var sb = new StringBuilder(s.Length);
            for (var i = 0; i < s.Length; i++)
            {
                var c = s[i];
                if (c != '\\' || i + 1 >= s.Length)
                {
                    sb.Append(c);
                    continue;
                }

                var e = s[++i];
                switch (e)
                {
                    case 'b': sb.Append('\b'); break;
                    case 'f': sb.Append('\f'); break;
                    case 'n': sb.Append('\n'); break;
                    case 'r': sb.Append('\r'); break;
                    case 't': sb.Append('\t'); break;
                    case 'u':
                        if (i + 4 < s.Length)
                        {
                            var v = 0;
                            for (var k = 1; k <= 4; k++)
                                v = v * 16 + Hex(s[i + k]);
                            sb.Append((char)v); // a surrogate pair arrives as two \u escapes and passes through as two chars
                            i += 4;
                        }

                        break;
                    default: sb.Append(e); break; // " \ /
                }
            }

            return sb.ToString();
        }

        private static int Hex(char c)
        {
            if (c >= '0' && c <= '9') return c - '0';
            if (c >= 'a' && c <= 'f') return c - 'a' + 10;
            if (c >= 'A' && c <= 'F') return c - 'A' + 10;
            return 0;
        }

        /// <summary>Skips any value.</summary>
        public void SkipValue()
        {
            SkipWs();
            if (_i >= _end)
                throw Error("expected a value");
            var c = _s[_i];
            if (c == '"')
            {
                ReadStringToken(out _, out _, out _);
                return;
            }

            if (c != '{' && c != '[')
            {
                var st = _i;
                while (_i < _end)
                {
                    c = _s[_i];
                    if (c == ',' || c == '}' || c == ']' || c == ' ' || c == '\n' || c == '\r' || c == '\t')
                        break;
                    _i++;
                }

                if (_i == st)
                    throw Error("expected a value");
                return;
            }

            var depth = 0;
            while (_i < _end)
            {
                c = _s[_i];
                if (c == '"')
                {
                    ReadStringToken(out _, out _, out _);
                    continue;
                }

                if (c == '{' || c == '[')
                    depth++;
                else if (c == '}' || c == ']')
                {
                    depth--;
                    if (depth == 0)
                    {
                        _i++;
                        return;
                    }
                }

                _i++;
            }

            throw Error("unterminated container");
        }

        /// <summary>Skips the value and returns its byte span.</summary>
        public void SkipValue(out int start, out int end)
        {
            SkipWs();
            start = _i;
            SkipValue();
            end = _i;
        }

        // ---------------------------------------------------------------- base64

        private static readonly sbyte[] B64 = BuildB64();

        private static sbyte[] BuildB64()
        {
            var t = new sbyte[256];
            for (var i = 0; i < t.Length; i++)
                t[i] = -1;
            const string a = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
            for (var i = 0; i < a.Length; i++)
                t[a[i]] = (sbyte)i;
            t['-'] = 62; // url-safe alphabet, accepted too
            t['_'] = 63;
            return t;
        }

        /// <summary>Reads a base64 string value into a new array (null for JSON null). For rare, large fields
        /// (<c>world_bytes</c>).</summary>
        public byte[] ReadBase64()
        {
            if (TryReadNull())
                return null;
            ReadStringToken(out var st, out var len, out _);
            var o = new byte[DecodedLength(_s, st, len)];
            DecodeBase64(_s, st, len, o, 0);
            return o;
        }

        /// <summary>Reads a base64 string of lid nibbles and expands it into <paramref name="states"/> (one state per
        /// lid, low nibble first; grows the array when needed). Returns the lid count (2 per byte), −1 for null.</summary>
        public int ReadLidNibbles(ref byte[] states)
        {
            if (TryReadNull())
                return -1;
            ReadStringToken(out var st, out var len, out _);
            var n = DecodedLength(_s, st, len);
            if (states == null || states.Length < 2 * n)
                states = new byte[Math.Max(2 * n, 256)];
            // decode packed bytes into the upper half, then expand in place from the front (2·i+1 ≥ i, so no overlap)
            DecodeBase64(_s, st, len, states, n);
            for (var i = 0; i < n; i++)
            {
                var b = states[n + i];
                states[2 * i] = (byte)(b & 0xF);
                states[2 * i + 1] = (byte)(b >> 4);
            }

            return 2 * n;
        }

        public static int DecodedLength(byte[] s, int start, int len)
        {
            var n = 0;
            for (var i = start; i < start + len; i++)
                if (B64[s[i]] >= 0)
                    n++;
            return n * 3 / 4;
        }

        /// <summary>Decodes base64 bytes (skipping '=', whitespace and JSON '\' escapes) into <paramref name="dst"/>.</summary>
        public static int DecodeBase64(byte[] s, int start, int len, byte[] dst, int dstOffset)
        {
            var outLen = DecodedLength(s, start, len);
            int acc = 0, bits = 0, w = 0;
            for (var i = start; i < start + len && w < outLen; i++)
            {
                int v = B64[s[i]];
                if (v < 0)
                    continue;
                acc = (acc << 6) | v;
                bits += 6;
                if (bits >= 8)
                {
                    bits -= 8;
                    dst[dstOffset + w++] = (byte)(acc >> bits);
                    acc &= (1 << bits) - 1;
                }
            }

            return w;
        }
    }
}
