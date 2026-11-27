using System;
using System.Diagnostics;
using System.Net.WebSockets;
using System.Text;
using System.Threading;
using System.Threading.Tasks;

namespace FallRush.Mobile.Watch
{
    public enum ArenaFeedState : byte
    {
        Idle = 0,
        Connecting,
        Live,
        Reconnecting,
        Closed,
    }

    /// <summary>
    /// M2: the phone's spectator stream (W6 calls it <c>ClientWebSocketArenaSource</c>): <c>{gateway}/v1/watch/{world}</c>
    /// over a <see cref="ClientWebSocket"/> on a background task, queued in W6's record format (<see cref="ArenaFeedQueue"/>)
    /// for the main thread. Read-only: nothing is sent but <c>{"t":"resume","beat":b}</c>. On a drop it reconnects
    /// forever (0.25 s doubling, capped at 5 s, jittered) with <c>from_beat = LastBeat</c>, +1 <see cref="ConnGen"/> each
    /// time; it never pauses in the background. Every URL is checked by <see cref="LiveGuard.CheckEndpoint"/> first (hard
    /// rule 1: never the live deployment; wss off loopback; loopback only in development builds).
    /// </summary>
    public sealed class ArenaFrameFeed : IDisposable
    {
        public readonly ArenaFeedQueue Queue = new ArenaFeedQueue();
        private readonly bool _development;
        private CancellationTokenSource _cts;
        private ClientWebSocket _ws;
        private volatile ArenaFeedState _state;
        private int _connGen;
        private readonly Random _jitter = new Random();
        /// <summary>W6-02: record times are Unix-epoch milliseconds.</summary>
        public static double EpochMs => DateTimeOffset.UtcNow.ToUnixTimeMilliseconds();
        private int _runGen; // red team M2 #9: a finished or cancelled Run never writes the next Run's state
        public string LastError { get; private set; }
        public long Reconnects { get; private set; }

        public ArenaFrameFeed(bool development) => _development = development;

        public ArenaFeedState State => _state;
        public int ConnGen => Volatile.Read(ref _connGen);
        public int LastBeat => Queue.LastBeat;

        /// <summary>The watch URL for a gateway base and world (W6 ArenaUrls.Watch): {base}/v1/watch/{world}[?from_beat=b].</summary>
        public static string WatchUrl(string gateway, string world, int fromBeat)
        {
            var b = gateway.TrimEnd('/');
            var u = b + "/v1/watch/" + Uri.EscapeDataString(world);
            return fromBeat >= 0 ? u + "?from_beat=" + fromBeat : u;
        }

        /// <summary>Backoff before reconnect attempt <paramref name="attempt"/> (0-based): 0.25 s doubling, ±20 % jitter,
        /// capped at 5 s including the jitter (W6-02).</summary>
        public static double BackoffSeconds(int attempt, double jitter01)
        {
            var s = 0.25 * Math.Pow(2, Math.Min(attempt, 10));
            return Math.Min(5.0, s * (0.8 + 0.4 * Math.Max(0, Math.Min(1, jitter01))));
        }

        /// <summary>Opens the stream; <paramref name="watchBase"/> = {gateway}/v1/watch/{world} (no query).</summary>
        public string Connect(string watchBase, int fromBeat)
        {
            var refused = LiveGuard.CheckEndpoint(watchBase, _development, true);
            if (refused != null)
            {
                LastError = refused;
                _state = ArenaFeedState.Closed;
                return refused;
            }

            Close();
            _cts = new CancellationTokenSource();
            _state = ArenaFeedState.Connecting;
            var ct = _cts.Token;
            var gen = Interlocked.Increment(ref _runGen);
            _ = Task.Run(() => Run(watchBase, fromBeat, ct, gen), ct);
            return null;
        }

        private bool Mine(int gen) => Volatile.Read(ref _runGen) == gen;

        private void SetState(int gen, ArenaFeedState s)
        {
            if (Mine(gen))
                _state = s;
        }

        private async Task Run(string watchBase, int fromBeat, CancellationToken ct, int run)
        {
            var attempt = 0;
            var buf = new byte[64 * 1024];
            var msg = new byte[64 * 1024];
            while (!ct.IsCancellationRequested)
            {
                var from = attempt == 0 ? fromBeat : Queue.LastBeat;
                var url = watchBase + (from >= 0 ? "?from_beat=" + from : "");
                try
                {
                    using (var ws = new ClientWebSocket())
                    {
                        if (!Mine(run))
                            break;
                        _ws = ws;
                        ws.Options.KeepAliveInterval = TimeSpan.FromSeconds(15);
                        await ws.ConnectAsync(new Uri(url), ct);
                        var gen = Interlocked.Increment(ref _connGen);
                        SetState(run, ArenaFeedState.Live);
                        attempt = 0;
                        var len = 0;
                        var tooBig = false;
                        while (ws.State == WebSocketState.Open && !ct.IsCancellationRequested)
                        {
                            var r = await ws.ReceiveAsync(new ArraySegment<byte>(buf), ct);
                            if (r.MessageType == WebSocketMessageType.Close)
                                break;
                            if (r.MessageType != WebSocketMessageType.Text)
                                continue; // the stream is text only
                            if (!tooBig)
                            {
                                if (len + r.Count > ArenaFeedQueue.MaxMessageBytes)
                                    tooBig = true;
                                else
                                {
                                    if (len + r.Count > msg.Length)
                                        Array.Resize(ref msg, Math.Max(msg.Length * 2, len + r.Count));
                                    Buffer.BlockCopy(buf, 0, msg, len, r.Count);
                                    len += r.Count;
                                }
                            }

                            if (!r.EndOfMessage)
                                continue;
                            if (ct.IsCancellationRequested || !Mine(run))
                                break; // closed: nothing more from this socket
                            if (tooBig)
                                Queue.CountOversized(); // drained and dropped whole
                            else
                                Queue.Enqueue(gen, EpochMs, msg, len);
                            len = 0;
                            tooBig = false;
                        }
                    }
                }
                catch (OperationCanceledException) when (ct.IsCancellationRequested)
                {
                    break;
                }
                catch (Exception e)
                {
                    LastError = e.Message;
                }
                finally
                {
                    if (Mine(run))
                        _ws = null;
                }

                if (ct.IsCancellationRequested)
                    break;
                SetState(run, ArenaFeedState.Reconnecting);
                Reconnects++;
                double wait;
                lock (_jitter) wait = BackoffSeconds(attempt++, _jitter.NextDouble());
                try { await Task.Delay(TimeSpan.FromSeconds(wait), ct); } catch (OperationCanceledException) { break; }
            }

            SetState(run, ArenaFeedState.Closed);
        }

        /// <summary>Asks the server to replay from <paramref name="beat"/> on the open socket.</summary>
        public void Resume(int beat)
        {
            var ws = _ws;
            if (ws == null || ws.State != WebSocketState.Open || beat < 0)
                return;
            var bytes = Encoding.UTF8.GetBytes("{\"t\":\"resume\",\"beat\":" + beat + "}");
            _ = ws.SendAsync(new ArraySegment<byte>(bytes), WebSocketMessageType.Text, true, CancellationToken.None);
        }

        public int Drain(byte[] buf, int cap, int maxMsgs) => Queue.Drain(buf, cap, maxMsgs);

        public void Close()
        {
            var c = _cts;
            _cts = null;
            if (c == null)
                return;
            Interlocked.Increment(ref _runGen); // the old Run no longer owns the shared fields
            c.Cancel();
            try { _ws?.Abort(); } catch (Exception) { /* closing anyway */ }
            _ws = null;
            _state = ArenaFeedState.Closed;
        }

        public void Dispose() => Close();
    }
}
