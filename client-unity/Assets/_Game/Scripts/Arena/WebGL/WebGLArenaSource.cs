using System.Runtime.InteropServices;

namespace FallRush.Arena
{
    /// <summary>
    /// <see cref="IArenaFrameSource"/> for the WebGL spectator (W6-01): the socket, reconnect with backoff, resume and the
    /// ring live in <c>arena-bridge.js</c> (the ArenaSpectate template); this class only polls it through
    /// <c>ArenaBridge.jslib</c>. Main thread only. Outside a WebGL player (editor, tests) every call is inert.
    /// </summary>
    public sealed class WebGLArenaSource : IArenaFrameSource, IArenaClock
    {
        /// <summary>Unix epoch ms from the page (performance.timeOrigin + performance.now()): the same base as the
        /// records' recvMs, so the playback clock compares like with like.</summary>
        public double NowMs => ar_now();

#if UNITY_WEBGL && !UNITY_EDITOR
        [DllImport("__Internal")] private static extern void ar_connect(string url, int fromBeat);
        [DllImport("__Internal")] private static extern void ar_resume(int beat);
        [DllImport("__Internal")] private static extern void ar_close();
        [DllImport("__Internal")] private static extern int ar_state();
        [DllImport("__Internal")] private static extern int ar_last_beat();
        [DllImport("__Internal")] private static extern int ar_conn_gen();
        [DllImport("__Internal")] private static extern int ar_drain(byte[] buf, int cap, int maxMsgs);
        [DllImport("__Internal")] private static extern int ar_pending();
        [DllImport("__Internal")] private static extern string ar_watch_url();
        [DllImport("__Internal")] private static extern double ar_now();
        [DllImport("__Internal")] private static extern string ar_gfx();
        [DllImport("__Internal")] private static extern string ar_cluster();
        private const bool Live = true;
#else
        private static void ar_connect(string url, int fromBeat) { }
        private static void ar_resume(int beat) { }
        private static void ar_close() { }
        private static int ar_state() => 0;
        private static int ar_last_beat() => -1;
        private static int ar_conn_gen() => 0;
        private static int ar_drain(byte[] buf, int cap, int maxMsgs) => 0;
        private static int ar_pending() => 0;
        private static string ar_watch_url() => string.Empty;
        private static string ar_gfx() => string.Empty;
        private static string ar_cluster() => string.Empty;
        private static double ar_now() => (System.DateTimeOffset.UtcNow - System.DateTimeOffset.UnixEpoch).TotalMilliseconds;
        private const bool Live = false;
#endif

        /// <summary>True in a WebGL player, where the bridge exists.</summary>
        public static bool Available => Live;

        /// <summary>The watch url the page resolved (<c>?ws=</c> / <c>?world=</c>, default the page's host), or empty.</summary>
        public static string PageWatchUrl => ar_watch_url() ?? string.Empty;

        /// <summary>The page's <c>?gfx=low|high</c> (empty = auto).</summary>
        public static string PageGfx => ar_gfx() ?? string.Empty;

        /// <summary>The page's <c>?chain=local|devnet</c> (empty = Solana): names the cluster in the chain ticker.</summary>
        public static string PageCluster => ar_cluster() ?? string.Empty;

        public ArenaLinkState State => (ArenaLinkState)ar_state();
        public int LastBeat => ar_last_beat();
        public int ConnGen => ar_conn_gen();

        /// <summary>Messages received and not yet drained (the backlog after a hidden tab).</summary>
        public int Pending => ar_pending();

        public void Connect(string url, int fromBeat) => ar_connect(url, fromBeat);
        public void Resume(int beat) => ar_resume(beat);
        public void Close() => ar_close();

        public int Drain(byte[] buf, int cap, int maxMsgs)
        {
            if (buf == null || cap <= 0)
                return 0;
            return ar_drain(buf, cap > buf.Length ? buf.Length : cap, maxMsgs);
        }
    }
}
