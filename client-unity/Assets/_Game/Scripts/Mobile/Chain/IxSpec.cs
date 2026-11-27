using System;
using System.Collections.Generic;
using System.Text;
using FallRush.Mobile.Wallet;

namespace FallRush.Mobile.Chain
{
    /// <summary>
    /// MD-04: C# port of packages/chain/src/ix.ts (config-driven instructions: program id, 8-byte discriminator, account
    /// metas fixed / "$ref" / PDA / optional, Borsh-style args). Same rules, same bytes: checked against ix.ts output in
    /// Tests/PhoneTxTests.cs. Ref values: byte[32] (pubkey), byte[] (raw), long, bool, string (base58 pubkey or number).
    /// </summary>
    public static class IxSpec
    {
        private static readonly Dictionary<string, byte[]> PdaCache = new Dictionary<string, byte[]>();

        public static object Resolve(object v, IDictionary<string, object> refs)
        {
            if (v is string s && s.StartsWith("$", StringComparison.Ordinal))
            {
                if (!refs.TryGetValue(s.Substring(1), out var r) || r == null)
                    throw new ArgumentException("unresolved ref " + s);
                return r;
            }

            return v;
        }

        public static byte[] ToPubkey(object v)
        {
            if (v is byte[] b && b.Length == 32)
                return b;
            if (v is string s)
            {
                var d = Base58.Decode(s);
                if (d.Length == 32)
                    return d;
            }

            throw new ArgumentException("not a pubkey: " + v);
        }

        public static byte[] Pubkey(object v, IDictionary<string, object> refs) => ToPubkey(Resolve(v, refs));

        private static long Num(object v, IDictionary<string, object> refs)
        {
            var r = Resolve(v, refs);
            switch (r)
            {
                case long l: return l;
                case int n: return n;
                case byte u: return u;
                case double d when Math.Abs(d - Math.Round(d)) < 1e-9: return (long)d;
                case string s when long.TryParse(s, out var p): return p;
                default: throw new ArgumentException("not a number: " + v);
            }
        }

        private static byte[] Le(long n, int bytes)
        {
            var o = new byte[bytes];
            var u = unchecked((ulong)n);
            for (var i = 0; i < bytes; i++)
                o[i] = (byte)(u >> (8 * i));
            return o;
        }

        public static byte[] Seed(object spec, IDictionary<string, object> refs)
        {
            var d = MiniJson.Obj(spec) ?? throw new ArgumentException("bad seed spec");
            if (d.TryGetValue("utf8", out var u)) return Encoding.UTF8.GetBytes((string)u);
            if (d.TryGetValue("hex", out var h)) return Hex((string)h);
            if (d.TryGetValue("pubkey", out var p)) return Pubkey(p, refs);
            if (d.TryGetValue("u8", out var a)) return Le(Num(a, refs), 1);
            if (d.TryGetValue("u16le", out var b)) return Le(Num(b, refs), 2);
            if (d.TryGetValue("u32le", out var c)) return Le(Num(c, refs), 4);
            if (d.TryGetValue("u64le", out var e)) return Le(Num(e, refs), 8);
            throw new ArgumentException("bad seed spec");
        }

        public static byte[] Account(object spec, byte[] programId, IDictionary<string, object> refs)
        {
            var addr = MiniJson.Get(spec, "address");
            if (addr != null)
                return Pubkey(addr, refs);
            var pda = MiniJson.Get(spec, "pda");
            if (pda != null)
            {
                var pidSpec = MiniJson.Get(pda, "programId");
                var pid = pidSpec != null ? Pubkey(pidSpec, refs) : programId;
                var seeds = new List<byte[]>();
                var key = new StringBuilder(Base58.Encode(pid));
                foreach (var s in (List<object>)MiniJson.Get(pda, "seeds"))
                {
                    var b = Seed(s, refs);
                    seeds.Add(b);
                    key.Append('|').Append(Convert.ToBase64String(b));
                }

                // the input PDA is searched for every submit_input (10/s): cache by program + seeds
                lock (PdaCache)
                {
                    if (PdaCache.TryGetValue(key.ToString(), out var hit))
                        return hit;
                }

                var found = Pda.Find(seeds, pid).address;
                lock (PdaCache)
                {
                    if (PdaCache.Count > 256)
                        PdaCache.Clear();
                    PdaCache[key.ToString()] = found;
                }

                return found;
            }

            throw new ArgumentException("account spec needs address or pda");
        }

        public static byte[] Args(List<object> args, IDictionary<string, object> refs)
        {
            var o = new List<byte>();
            if (args == null)
                return o.ToArray();
            foreach (var a in args)
            {
                var type = MiniJson.Str(a, "type");
                var from = MiniJson.Get(a, "from");
                var val = from != null ? Resolve(from, refs) : MiniJson.Get(a, "value");
                switch (type)
                {
                    case "raw":
                    case "vec":
                        if (!(val is byte[] bytes))
                            throw new ArgumentException("arg " + type + " needs bytes");
                        if (type == "vec")
                            o.AddRange(Le(bytes.Length, 4));
                        o.AddRange(bytes);
                        break;
                    case "u8": o.AddRange(Le(Num(val, refs), 1)); break;
                    case "u16": o.AddRange(Le(Num(val, refs), 2)); break;
                    case "u32": o.AddRange(Le(Num(val, refs), 4)); break;
                    case "u64":
                    case "i64": o.AddRange(Le(Num(val, refs), 8)); break;
                    case "bool": o.Add((byte)(val is bool t && t ? 1 : 0)); break;
                    case "pubkey": o.AddRange(ToPubkey(val)); break;
                    case "string":
                        var sb = Encoding.UTF8.GetBytes(Convert.ToString(val));
                        o.AddRange(Le(sb.Length, 4));
                        o.AddRange(sb);
                        break;
                    default: throw new ArgumentException("bad arg type " + type);
                }
            }

            return o.ToArray();
        }

        public static Instruction Build(object spec, IDictionary<string, object> refs)
        {
            var programId = Pubkey(MiniJson.Get(spec, "programId"), refs);
            var disc = Hex(MiniJson.Str(spec, "discriminator"));
            if (disc.Length != 8)
                throw new ArgumentException("discriminator must be 8 bytes");
            var ix = new Instruction { ProgramId = programId };
            foreach (var a in (List<object>)MiniJson.Get(spec, "accounts"))
            {
                var signer = MiniJson.Bool(a, "signer");
                var writable = MiniJson.Bool(a, "writable");
                if (MiniJson.Bool(a, "optional"))
                {
                    byte[] pk = null;
                    try { pk = Account(a, programId, refs); } catch (ArgumentException) { pk = null; }
                    ix.Accounts.Add(pk == null ? new AccountMeta(programId, false, false) : new AccountMeta(pk, signer, writable)); // Anchor: None = program id
                    continue;
                }

                ix.Accounts.Add(new AccountMeta(Account(a, programId, refs), signer, writable));
            }

            var args = Args(MiniJson.Get(spec, "args") as List<object>, refs);
            ix.Data = new byte[8 + args.Length];
            Buffer.BlockCopy(disc, 0, ix.Data, 0, 8);
            Buffer.BlockCopy(args, 0, ix.Data, 8, args.Length);
            return ix;
        }

        public static byte[] Hex(string h)
        {
            var o = new byte[h.Length / 2];
            for (var i = 0; i < o.Length; i++)
                o[i] = Convert.ToByte(h.Substring(i * 2, 2), 16);
            return o;
        }
    }
}
