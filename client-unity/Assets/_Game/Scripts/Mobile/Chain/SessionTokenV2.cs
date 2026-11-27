using System;

namespace FallRush.Mobile.Chain
{
    /// <summary>A11 S3: session-keys 3.1.1 <c>SessionTokenV2</c> account, decoded on the phone (packages/chain/src/session.ts
    /// decodeSessionTokenV2): disc b20355fe0d748029 · authority @8 · target @40 · session signer @72 · fee payer @104 ·
    /// valid_until i64 @136; 144 bytes. Expired when now ≥ valid_until (lib.rs:489-492).</summary>
    public sealed class SessionTokenV2
    {
        public static readonly byte[] Discriminator = { 0xb2, 0x03, 0x55, 0xfe, 0x0d, 0x74, 0x80, 0x29 };
        public const int Length = 144;

        public byte[] Authority, TargetProgram, SessionSigner, FeePayer;
        public long ValidUntil;

        /// <summary>Null if the bytes are not a SessionTokenV2.</summary>
        public static SessionTokenV2 Decode(byte[] d)
        {
            if (d == null || d.Length < Length)
                return null;
            for (var i = 0; i < 8; i++)
                if (d[i] != Discriminator[i])
                    return null;
            byte[] Pk(int o)
            {
                var k = new byte[32];
                Buffer.BlockCopy(d, o, k, 0, 32);
                return k;
            }

            return new SessionTokenV2
            {
                Authority = Pk(8), TargetProgram = Pk(40), SessionSigner = Pk(72), FeePayer = Pk(104),
                ValidUntil = BitConverter.ToInt64(d, 136),
            };
        }

        /// <summary>The token authorizes <paramref name="signer"/> for <paramref name="wallet"/> on <paramref name="target"/>
        /// for at least <paramref name="marginSec"/> more seconds.</summary>
        public bool ValidFor(byte[] signer, byte[] wallet, byte[] target, long nowSec, long marginSec) =>
            Same(SessionSigner, signer) && Same(Authority, wallet) && Same(TargetProgram, target) && nowSec + marginSec < ValidUntil;

        private static bool Same(byte[] a, byte[] b)
        {
            if (a == null || b == null || a.Length != b.Length)
                return false;
            for (var i = 0; i < a.Length; i++)
                if (a[i] != b[i])
                    return false;
            return true;
        }
    }
}
