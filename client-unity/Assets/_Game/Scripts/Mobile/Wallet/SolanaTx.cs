using System;
using System.Collections.Generic;
using System.Security.Cryptography;
using System.Text;
using Chaos.NaCl;
using Chaos.NaCl.Internal.Ed25519Ref10;

namespace FallRush.Mobile.Wallet
{
    /// <summary>Base58 (Bitcoin alphabet), as Solana addresses.</summary>
    public static class Base58
    {
        private const string Alphabet = "123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz";

        public static string Encode(byte[] data)
        {
            var zeros = 0;
            while (zeros < data.Length && data[zeros] == 0)
                zeros++;
            var b = new List<byte>();
            for (var i = zeros; i < data.Length; i++)
            {
                int carry = data[i];
                for (var j = 0; j < b.Count; j++)
                {
                    carry += b[j] << 8;
                    b[j] = (byte)(carry % 58);
                    carry /= 58;
                }

                while (carry > 0)
                {
                    b.Add((byte)(carry % 58));
                    carry /= 58;
                }
            }

            var sb = new StringBuilder(zeros + b.Count);
            sb.Append('1', zeros);
            for (var i = b.Count - 1; i >= 0; i--)
                sb.Append(Alphabet[b[i]]);
            return sb.ToString();
        }

        public static byte[] Decode(string s)
        {
            var zeros = 0;
            while (zeros < s.Length && s[zeros] == '1')
                zeros++;
            var b = new List<byte>();
            for (var i = zeros; i < s.Length; i++)
            {
                var carry = Alphabet.IndexOf(s[i]);
                if (carry < 0)
                    throw new FormatException("bad base58 character");
                for (var j = 0; j < b.Count; j++)
                {
                    carry += b[j] * 58;
                    b[j] = (byte)(carry & 0xff);
                    carry >>= 8;
                }

                while (carry > 0)
                {
                    b.Add((byte)(carry & 0xff));
                    carry >>= 8;
                }
            }

            var r = new byte[zeros + b.Count];
            for (var i = 0; i < b.Count; i++)
                r[r.Length - 1 - i] = b[i];
            return r;
        }
    }

    /// <summary>An Ed25519 key held in memory (the phone's session key). <see cref="Seed"/> is never logged.</summary>
    public sealed class Ed25519Key
    {
        public readonly byte[] PublicKey;
        private readonly byte[] _expanded;
        internal byte[] Seed { get; }

        public Ed25519Key(byte[] seed32)
        {
            if (seed32 == null || seed32.Length != 32)
                throw new ArgumentException("seed must be 32 bytes");
            Seed = (byte[])seed32.Clone();
            Ed25519.KeyPairFromSeed(out PublicKey, out _expanded, Seed);
        }

        public static Ed25519Key Generate()
        {
            var seed = new byte[32];
            using (var rng = RandomNumberGenerator.Create())
                rng.GetBytes(seed);
            var k = new Ed25519Key(seed); // keeps its own copy
            Array.Clear(seed, 0, seed.Length); // S10: no stray copy of the seed in managed memory
            return k;
        }

        public byte[] Sign(byte[] message) => Ed25519.Sign(message, _expanded);
        public string Address => Base58.Encode(PublicKey);
    }

    public readonly struct AccountMeta
    {
        public readonly byte[] Key;
        public readonly bool Signer, Writable;
        public AccountMeta(byte[] key, bool signer, bool writable) { Key = key; Signer = signer; Writable = writable; }
    }

    public sealed class Instruction
    {
        public byte[] ProgramId;
        public List<AccountMeta> Accounts = new List<AccountMeta>();
        public byte[] Data = Array.Empty<byte>();
    }

    /// <summary>
    /// Minimal legacy Solana transaction (the only kind the phone sends: create_session_v2, join_lobby, submit_input).
    /// Account order and header follow @solana/web3.js <c>Transaction.compileMessage</c>: fee payer first, then
    /// signer-writable, signer-readonly, writable, readonly (stable order of first appearance within each group,
    /// program ids appended as readonly non-signers). Checked byte-for-byte against web3.js fixtures
    /// (Mobile/Tests/SolanaTxTests.cs).
    /// </summary>
    public sealed class LegacyTx
    {
        public byte[] FeePayer;
        public byte[] RecentBlockhash;
        public readonly List<Instruction> Instructions = new List<Instruction>();

        private sealed class Meta
        {
            public byte[] Key;
            public bool Signer, Writable;
        }

        /// <summary>Signer public keys in signature order (after <see cref="CompileMessage"/>).</summary>
        public List<byte[]> SignerKeys { get; private set; }

        public byte[] CompileMessage()
        {
            if (FeePayer == null || RecentBlockhash == null || RecentBlockhash.Length != 32)
                throw new InvalidOperationException("fee payer and a 32-byte blockhash are required");
            var metas = new List<Meta>();

            Meta Find(byte[] k)
            {
                foreach (var m in metas)
                    if (BytesEq(m.Key, k))
                        return m;
                return null;
            }

            foreach (var ix in Instructions)
            {
                foreach (var a in ix.Accounts)
                {
                    var m = Find(a.Key);
                    if (m == null)
                        metas.Add(new Meta { Key = a.Key, Signer = a.Signer, Writable = a.Writable });
                    else
                    {
                        m.Signer |= a.Signer;
                        m.Writable |= a.Writable;
                    }
                }

                if (Find(ix.ProgramId) == null)
                    metas.Add(new Meta { Key = ix.ProgramId, Signer = false, Writable = false });
            }

            // web3.js: sort by signer desc, writable desc, then base58 localeCompare; then the fee payer to the front
            var sorted = new List<Meta>(metas);
            var b58 = new Dictionary<Meta, string>();
            foreach (var m in metas)
                b58[m] = Base58.Encode(m.Key);
            sorted.Sort((x, y) =>
            {
                if (x.Signer != y.Signer)
                    return x.Signer ? -1 : 1;
                if (x.Writable != y.Writable)
                    return x.Writable ? -1 : 1;
                return LocaleCompareAlnum(b58[x], b58[y]);
            });
            var fp = sorted.FindIndex(m => BytesEq(m.Key, FeePayer));
            if (fp >= 0)
                sorted.RemoveAt(fp);
            sorted.Insert(0, new Meta { Key = FeePayer, Signer = true, Writable = true });

            int nSig = 0, nRoSigned = 0, nRoUnsigned = 0;
            SignerKeys = new List<byte[]>();
            foreach (var m in sorted)
            {
                if (m.Signer)
                {
                    nSig++;
                    SignerKeys.Add(m.Key);
                    if (!m.Writable)
                        nRoSigned++;
                }
                else if (!m.Writable)
                    nRoUnsigned++;
            }

            var o = new List<byte> { (byte)nSig, (byte)nRoSigned, (byte)nRoUnsigned };
            CompactU16(o, sorted.Count);
            foreach (var m in sorted)
                o.AddRange(m.Key);
            o.AddRange(RecentBlockhash);
            CompactU16(o, Instructions.Count);
            foreach (var ix in Instructions)
            {
                o.Add((byte)sorted.FindIndex(m => BytesEq(m.Key, ix.ProgramId)));
                CompactU16(o, ix.Accounts.Count);
                foreach (var a in ix.Accounts)
                    o.Add((byte)sorted.FindIndex(m => BytesEq(m.Key, a.Key)));
                CompactU16(o, ix.Data.Length);
                o.AddRange(ix.Data);
            }

            return o.ToArray();
        }

        /// <summary>Wire form: compact-u16 signature count, signatures (64 B each, zeros = not yet signed), message.</summary>
        public static byte[] Serialize(byte[] message, IList<byte[]> signatures)
        {
            var o = new List<byte>(1 + signatures.Count * 64 + message.Length);
            CompactU16(o, signatures.Count);
            foreach (var s in signatures)
                o.AddRange(s ?? new byte[64]);
            o.AddRange(message);
            return o.ToArray();
        }

        /// <summary>Compiles, signs with the given local keys (others left zero for the wallet), serializes.</summary>
        public byte[] SignPartial(params Ed25519Key[] keys)
        {
            var msg = CompileMessage();
            var sigs = new byte[SignerKeys.Count][];
            for (var i = 0; i < sigs.Length; i++)
                foreach (var k in keys)
                    if (BytesEq(k.PublicKey, SignerKeys[i]))
                        sigs[i] = k.Sign(msg);
            return Serialize(msg, sigs);
        }

        /// <summary>ICU root collation for ASCII alphanumerics, as JS <c>localeCompare(b, 'en', {caseFirst: 'lower'})</c>:
        /// primary = digits &lt; letters, letters case-insensitive; tie → first case difference, lowercase first.</summary>
        public static int LocaleCompareAlnum(string a, string b)
        {
            var n = Math.Min(a.Length, b.Length);
            for (var i = 0; i < n; i++)
            {
                var pa = Primary(a[i]);
                var pb = Primary(b[i]);
                if (pa != pb)
                    return pa < pb ? -1 : 1;
            }

            if (a.Length != b.Length)
                return a.Length < b.Length ? -1 : 1;
            for (var i = 0; i < n; i++)
                if (a[i] != b[i])
                    return char.IsLower(a[i]) ? -1 : 1;
            return 0;
        }

        private static int Primary(char c) => c <= '9' ? c - '0' : 10 + (char.ToLowerInvariant(c) - 'a');

        public static void CompactU16(List<byte> o, int v)
        {
            while (true)
            {
                var b = v & 0x7f;
                v >>= 7;
                if (v == 0)
                {
                    o.Add((byte)b);
                    return;
                }

                o.Add((byte)(b | 0x80));
            }
        }

        public static bool BytesEq(byte[] a, byte[] b)
        {
            if (a == null || b == null || a.Length != b.Length)
                return false;
            for (var i = 0; i < a.Length; i++)
                if (a[i] != b[i])
                    return false;
            return true;
        }
    }

    /// <summary>Program-derived addresses (as web3.js <c>PublicKey.findProgramAddressSync</c>).</summary>
    public static class Pda
    {
        private static readonly byte[] Marker = Encoding.ASCII.GetBytes("ProgramDerivedAddress");

        public static bool IsOnCurve(byte[] key)
        {
            return GroupOperations.ge_frombytes_negate_vartime(out _, key, 0) == 0;
        }

        public static byte[] Create(IList<byte[]> seeds, byte[] programId)
        {
            var buf = new List<byte>();
            foreach (var s in seeds)
            {
                if (s.Length > 32)
                    throw new ArgumentException("seed longer than 32 bytes");
                buf.AddRange(s);
            }

            buf.AddRange(programId);
            buf.AddRange(Marker);
            byte[] h;
            using (var sha = SHA256.Create())
                h = sha.ComputeHash(buf.ToArray());
            if (IsOnCurve(h))
                throw new ArgumentException("on curve");
            return h;
        }

        public static (byte[] address, byte bump) Find(IList<byte[]> seeds, byte[] programId)
        {
            for (var bump = 255; bump >= 0; bump--)
            {
                var s = new List<byte[]>(seeds) { new[] { (byte)bump } };
                try
                {
                    return (Create(s, programId), (byte)bump);
                }
                catch (ArgumentException e) when (e.Message == "on curve")
                {
                }
            }

            throw new InvalidOperationException("no viable bump");
        }
    }
}
