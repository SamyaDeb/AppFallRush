using System;
using System.Collections.Generic;
using System.IO;
using UnityEngine;

namespace FallRush.Mobile.Wallet
{
    /// <summary>
    /// MD-02 / A11 S3 / S4 / S10: the phone's keys. Each 32-byte seed is wrapped by an AES-256-GCM key that never leaves
    /// the Android Keystore (Plugins/Android/FallRushKeystore.java), bound to its role by AAD, in the app's private files
    /// dir (never PlayerPrefs, never logged; backups are off: AndroidManifest + data_extraction_rules).
    /// <list type="bullet">
    /// <item><b>Missing vs failed (S4):</b> a file that exists but does not decrypt is never treated as "no key". It is
    /// moved aside (<c>*.aside-&lt;ms&gt;</c>) and the caller fails closed with <see cref="LastError"/>. A later attempt
    /// first tries the moved-aside copies again (a transient Keystore error heals), then makes a new key.</item>
    /// <item><b>No overwrite:</b> a key file is only ever created (<c>saveNew</c> refuses an existing file) or moved
    /// aside; no seed is deleted.</item>
    /// <item><b>Rotation (S3):</b> a new session key is first saved as <c>pending</c>; it replaces the current key only after
    /// the phone has read the new session token on its own RPC (<see cref="PromotePending"/>). The old key is moved aside,
    /// not deleted (its lamports can still be swept).</item>
    /// <item>v1 files (no AAD) are migrated on first load and the v1 file is moved aside.</item>
    /// </list>
    /// Off Android (editor, tests) the files live in memory (<see cref="MemoryFiles"/>).
    /// </summary>
    public static class SessionKeyStore
    {
        public enum Role { Session, PendingSession, DevWallet, DeviceWallet }

        public enum State { Ok, Missing, Failed }

        /// <summary>The file layer (Android: Keystore-wrapped files; tests: memory). Replaceable for EditMode tests.</summary>
        public interface IFiles
        {
            /// <summary>(Missing, null) if absent; (Ok, bytes) if decrypted; (Failed, null) if present but unreadable.</summary>
            (State state, byte[] data) Load(string name, string aad);
            /// <summary>Null on success; refuses ("exists") an existing file.</summary>
            string SaveNew(string name, byte[] secret, string aad);
            string Move(string from, string to);
            bool Exists(string name);
            /// <summary>Names starting with the prefix, newest first.</summary>
            string[] List(string prefix);
        }

        public static IFiles Files = DefaultFiles();

        /// <summary>The last failure, in words for the player (no key material). Null when the last call succeeded.</summary>
        public static string LastError { get; private set; }

        public static string FileOf(Role r) => r switch
        {
            Role.Session => "session.v2.bin",
            Role.PendingSession => "session.v2.pending.bin",
            Role.DevWallet => "devwallet.v2.bin",
            Role.DeviceWallet => "devicewallet.v1.bin", // A11 G4: the player's device wallet (devnet test chips)
            _ => throw new ArgumentOutOfRangeException(nameof(r)),
        };

        private static string LegacyOf(Role r) => r switch
        {
            Role.Session => "session.v1.bin",
            Role.DevWallet => "devwallet.v1.bin",
            _ => null,
        };

        public static string AadOf(Role r) => r switch
        {
            Role.Session => "fallrush-arena/session/v2",
            Role.PendingSession => "fallrush-arena/session-pending/v2",
            Role.DevWallet => "fallrush-arena/devwallet/v2",
            Role.DeviceWallet => "fallrush-arena/devicewallet/v1",
            _ => throw new ArgumentOutOfRangeException(nameof(r)),
        };

        private static long NowMs => DateTimeOffset.UtcNow.ToUnixTimeMilliseconds();

        /// <summary>The key for a role: the stored one; else a recovered moved-aside copy; else (v1) a migrated one; else a
        /// new one. Null (fail closed, <see cref="LastError"/> set) when a stored key exists but cannot be decrypted, or a
        /// new key cannot be persisted.</summary>
        public static Ed25519Key LoadOrCreate(Role role)
        {
            LastError = null;
            var name = FileOf(role);
            var aad = AadOf(role);
            var (st, seed) = Files.Load(name, aad);
            if (st == State.Ok)
                return FromSeed(seed);
            if (st == State.Failed)
            {
                var aside = $"{name}.aside-{NowMs}";
                var mv = Files.Move(name, aside);
                LastError = mv == null
                    ? $"Your saved play key could not be unlocked. It was kept ({aside}) and nothing was overwritten. Tap Play again to try once more."
                    : "Your saved play key could not be unlocked, and could not be set aside (" + mv + "). Nothing was changed.";
                return null;
            }

            // a promotion interrupted after the new key was written (red team A5): finish it
            var next = name + ".next";
            if (role == Role.Session && Files.Exists(next))
            {
                var (nst, nseed) = Files.Load(next, aad);
                if (nst == State.Ok && Files.Move(next, name) == null)
                {
                    Files.Move(FileOf(Role.PendingSession), $"{FileOf(Role.PendingSession)}.promoted-{NowMs}");
                    Debug.Log("[mobile-key] finished an interrupted key rotation");
                    return FromSeed(nseed);
                }

                Wipe(nseed);
            }

            // missing: a copy moved aside after a transient failure may decrypt now
            var asides = Files.List(name + ".aside-");
            foreach (var a in asides)
            {
                var (ast, aseed) = Files.Load(a, aad);
                if (ast != State.Ok)
                    continue;
                var back = Files.Move(a, name);
                if (back != null)
                {
                    Wipe(aseed);
                    LastError = "A saved play key was found again but could not be restored (" + back + ").";
                    return null;
                }

                Debug.Log("[mobile-key] restored a key that had been set aside");
                return FromSeed(aseed);
            }

            // red team A5: a key that exists but cannot be decrypted may still hold funds: never quietly replace it.
            // A fresh key needs the player's explicit "start over" (AllowFreshKeyOnce), which the play card offers.
            var legacy0 = LegacyOf(role);
            var stuck = asides.Length > 0 || (legacy0 != null && Files.List(legacy0 + ".aside-").Length > 0);
            if (stuck && !_allowFresh.Remove(role))
            {
                LastError = "Your saved play key still can't be unlocked on this phone (it is kept). " +
                            "Tap START OVER to make a new one; the old one stays on the phone.";
                return null;
            }

            // v1 (no AAD) → v2; the v1 file is moved aside, never deleted
            var legacy = LegacyOf(role);
            if (legacy != null && Files.Exists(legacy))
            {
                var (lst, lseed) = Files.Load(legacy, null);
                if (lst == State.Ok)
                {
                    var k = FromSeed(lseed);
                    var err = Save(k, role);
                    if (err != null)
                    {
                        LastError = "Could not migrate the saved play key (" + err + ").";
                        return null;
                    }

                    Files.Move(legacy, $"{legacy}.migrated-{NowMs}");
                    return k;
                }

                Files.Move(legacy, $"{legacy}.aside-{NowMs}");
            }

            var fresh = Ed25519Key.Generate();
            var se = Save(fresh, role);
            if (se != null)
            {
                LastError = "Could not save a new play key (" + se + ").";
                return null;
            }

            return fresh;
        }

        private static readonly HashSet<Role> _allowFresh = new HashSet<Role>();

        /// <summary>A5: the player chose "start over": the next LoadOrCreate may make a new key although an old one that
        /// cannot be unlocked is still on the phone (it stays there, moved aside).</summary>
        public static void AllowFreshKeyOnce(Role role) => _allowFresh.Add(role);

        /// <summary>A5: retired session keys that still decrypt (for the sign-out sweep of their leftover lamports).</summary>
        public static List<Ed25519Key> RetiredSessionKeys()
        {
            var l = new List<Ed25519Key>();
            foreach (var n in Files.List(FileOf(Role.Session) + ".replaced-"))
            {
                var (st, seed) = Files.Load(n, AadOf(Role.Session));
                if (st == State.Ok)
                    l.Add(FromSeed(seed));
            }

            return l;
        }

        /// <summary>S3: the rotation candidate. Reuses an existing pending key (an earlier rotation that never confirmed:
        /// it may already hold a top-up) instead of making another one.</summary>
        public static Ed25519Key LoadOrCreatePending() => LoadOrCreate(Role.PendingSession);

        public static bool HasPending => Files.Exists(FileOf(Role.PendingSession));

        /// <summary>S3: the pending key becomes the session key (after its token was read on the phone's own RPC). The old
        /// session key is moved aside, never deleted. Null on success.</summary>
        public static string PromotePending()
        {
            var cur = FileOf(Role.Session);
            var pend = FileOf(Role.PendingSession);
            if (!Files.Exists(pend))
                return "no pending key";
            // the pending blob is bound to the pending role: re-seal it under the session role, then retire the files
            var (st, seed) = Files.Load(pend, AadOf(Role.PendingSession));
            if (st != State.Ok)
                return "pending key unreadable";
            // crash-safe order (red team A5): write cur.next, retire the old key, rename next → cur, retire pending.
            // LoadOrCreate finishes an interrupted run from cur.next.
            var ts = NowMs;
            var next = cur + ".next";
            if (Files.Exists(next))
                Files.Move(next, $"{next}.aside-{ts}");
            var save = Files.SaveNew(next, seed, AadOf(Role.Session));
            Wipe(seed);
            if (save != null)
                return "could not save the new key: " + save;
            if (Files.Exists(cur))
            {
                var mv = Files.Move(cur, $"{cur}.replaced-{ts}");
                if (mv != null)
                    return "could not set the old key aside: " + mv;
            }

            var fin = Files.Move(next, cur);
            if (fin != null)
                return "could not finish the rotation: " + fin;
            return Files.Move(pend, $"{pend}.promoted-{ts}");
        }

        /// <summary>S9: after a revoke the session key is retired: moved aside (<c>*.revoked-&lt;ms&gt;</c>), never deleted.</summary>
        public static string RetireSession() =>
            Files.Exists(FileOf(Role.Session)) ? Files.Move(FileOf(Role.Session), $"{FileOf(Role.Session)}.revoked-{NowMs}") : null;

        public static bool HasSession => Files.Exists(FileOf(Role.Session));

        /// <summary>S3: a rotation that did not land: the pending key is moved aside (never deleted).</summary>
        public static string DiscardPending() =>
            Files.Exists(FileOf(Role.PendingSession)) ? Files.Move(FileOf(Role.PendingSession), $"{FileOf(Role.PendingSession)}.aside-{NowMs}") : null;

        private static string Save(Ed25519Key k, Role role)
        {
            var copy = (byte[])k.Seed.Clone();
            var err = Files.SaveNew(FileOf(role), copy, AadOf(role));
            Wipe(copy);
            return err;
        }

        private static Ed25519Key FromSeed(byte[] seed)
        {
            var k = new Ed25519Key(seed);
            Wipe(seed);
            return k;
        }

        public static void Wipe(byte[] b)
        {
            if (b != null)
                Array.Clear(b, 0, b.Length);
        }

        // ---------- non-key blobs (the MWA auth token): replaced, may be deleted ----------

        public static byte[] LoadBlob(string file)
        {
#if UNITY_ANDROID && !UNITY_EDITOR
            try
            {
                using var ks = new AndroidJavaClass("com.fallrusharena.mobile.FallRushKeystore");
                return ks.CallStatic<byte[]>("load", PathOf(file), "fallrush-arena/blob/" + file);
            }
            catch (Exception)
            {
                return null; // an auth token that does not decrypt = authorize again (no funds at stake)
            }
#else
            return Blobs.TryGetValue(file, out var b) ? b : null;
#endif
        }

        public static string SaveBlob(string file, byte[] data)
        {
#if UNITY_ANDROID && !UNITY_EDITOR
            using var ks = new AndroidJavaClass("com.fallrusharena.mobile.FallRushKeystore");
            return ks.CallStatic<string>("saveBlob", PathOf(file), data, "fallrush-arena/blob/" + file);
#else
            Blobs[file] = (byte[])data.Clone();
            return null;
#endif
        }

        public static void DeleteBlob(string file)
        {
#if UNITY_ANDROID && !UNITY_EDITOR
            using var ks = new AndroidJavaClass("com.fallrusharena.mobile.FallRushKeystore");
            ks.CallStatic<bool>("deleteBlob", PathOf(file));
#else
            Blobs.Remove(file);
#endif
        }

        private static readonly Dictionary<string, byte[]> Blobs = new Dictionary<string, byte[]>();

        private static string PathOf(string file) => Path.Combine(Application.persistentDataPath, file);

        private static IFiles DefaultFiles()
        {
#if UNITY_ANDROID && !UNITY_EDITOR
            return new AndroidFiles();
#else
            return new MemoryFiles();
#endif
        }

#if UNITY_ANDROID && !UNITY_EDITOR
        private sealed class AndroidFiles : IFiles
        {
            private static AndroidJavaClass Ks() => new AndroidJavaClass("com.fallrusharena.mobile.FallRushKeystore");

            public (State state, byte[] data) Load(string name, string aad)
            {
                using var ks = Ks();
                if (!ks.CallStatic<bool>("exists", PathOf(name)))
                    return (State.Missing, null);
                try
                {
                    var b = ks.CallStatic<byte[]>("load", PathOf(name), aad);
                    return b == null ? (State.Missing, null) : b.Length == 32 ? (State.Ok, b) : (State.Failed, null);
                }
                catch (Exception)
                {
                    return (State.Failed, null); // never "missing": the caller moves it aside
                }
            }

            public string SaveNew(string name, byte[] secret, string aad)
            {
                using var ks = Ks();
                return ks.CallStatic<string>("saveNew", PathOf(name), secret, aad);
            }

            public string Move(string from, string to)
            {
                using var ks = Ks();
                return ks.CallStatic<string>("move", PathOf(from), PathOf(to));
            }

            public bool Exists(string name)
            {
                using var ks = Ks();
                return ks.CallStatic<bool>("exists", PathOf(name));
            }

            public string[] List(string prefix)
            {
                using var ks = Ks();
                return ks.CallStatic<string[]>("list", Application.persistentDataPath, prefix) ?? Array.Empty<string>();
            }
        }
#endif

        /// <summary>In-memory files (editor / tests): same semantics as the Android layer, with failure injection.</summary>
        public sealed class MemoryFiles : IFiles
        {
            public readonly Dictionary<string, (byte[] data, string aad, long at)> Map = new Dictionary<string, (byte[], string, long)>();
            /// <summary>Names whose next Load fails (a transient Keystore error, a corrupt blob).</summary>
            public readonly HashSet<string> FailNext = new HashSet<string>();
            private long _clock;

            public (State state, byte[] data) Load(string name, string aad)
            {
                if (!Map.TryGetValue(name, out var v))
                    return (State.Missing, null);
                if (FailNext.Remove(name) || v.aad != aad)
                    return (State.Failed, null);
                return (State.Ok, (byte[])v.data.Clone());
            }

            public string SaveNew(string name, byte[] secret, string aad)
            {
                if (Map.ContainsKey(name))
                    return "exists";
                Map[name] = ((byte[])secret.Clone(), aad, ++_clock);
                return null;
            }

            public string Move(string from, string to)
            {
                if (!Map.TryGetValue(from, out var v))
                    return "NoSuchFileException";
                if (Map.ContainsKey(to))
                    return "FileAlreadyExistsException";
                Map.Remove(from);
                Map[to] = (v.data, v.aad, ++_clock);
                return null;
            }

            public bool Exists(string name) => Map.ContainsKey(name);

            public string[] List(string prefix)
            {
                var l = new List<(string n, long at)>();
                foreach (var kv in Map)
                    if (kv.Key.StartsWith(prefix, StringComparison.Ordinal))
                        l.Add((kv.Key, kv.Value.at));
                l.Sort((a, b) => b.at.CompareTo(a.at));
                return l.ConvertAll(x => x.n).ToArray();
            }
        }
    }
}
