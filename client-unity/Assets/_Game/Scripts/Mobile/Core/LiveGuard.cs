using System;
using System.Collections.Generic;

namespace FallRush.Mobile
{
    /// <summary>
    /// MD-09 (hard rule 1): the phone app must never reach the live Fall Rush deployment (MagicBlock Blitz game).
    /// <list type="bullet">
    /// <item>Any endpoint on <c>fallrush.fun</c> or a subdomain is refused, always, but one: FIN-07 (Akash) hosts the
    /// Arena's relay at exactly <see cref="AppRelay"/> (<c>wss://app.fallrush.fun/relay</c>: that scheme, host, port 443
    /// and path, no query or user info). Every other fallrush.fun host or URL stays refused.</item>
    /// <item>The live program ID is refused unless every endpoint is loopback: the local stack deploys the same
    /// program ID on localhost (reached from the phone over <c>adb reverse</c>), which is not the live deployment.</item>
    /// </list>
    /// Every mobile connect path calls <see cref="Check"/> first and refuses to connect on a non-null result.
    /// Pure C# so the EditMode test runs without a device.
    /// </summary>
    public static class LiveGuard
    {
        public const string LiveProgramId = "4yehffTS5zxw9vqHpmiAgxoqqUDBVgrCTyH5eyL4Dsk4";
        public const string LiveDomain = "fallrush.fun";

        /// <summary>FIN-07: the release relay, the one fallrush.fun endpoint the phone may use (the Arena's own VPS).</summary>
        public const string AppRelay = "wss://app.fallrush.fun/relay";

        /// <summary>FIN-07: <paramref name="url"/> is exactly <see cref="AppRelay"/> (<see cref="SameEndpoint"/>).</summary>
        public static bool IsAppRelay(string url) => SameEndpoint(url, AppRelay);

        /// <summary>Null when allowed, else the reason (safe to show: names no key or secret).</summary>
        public static string Check(string programId, IEnumerable<string> endpoints)
        {
            var allLoopback = true;
            var any = false;
            if (endpoints != null)
            {
                foreach (var e in endpoints)
                {
                    if (string.IsNullOrWhiteSpace(e))
                        continue;
                    any = true;
                    var host = HostOf(e);
                    if (host == null)
                        return $"refused: unparseable endpoint '{e}'";
                    if (IsLiveDomain(host) && !IsAppRelay(e))
                        return $"refused: {host} is the live Fall Rush deployment";
                    if (!IsLoopback(host))
                        allLoopback = false;
                }
            }

            if (string.Equals(programId?.Trim(), LiveProgramId, StringComparison.Ordinal) && (!any || !allLoopback))
                return "refused: the live Fall Rush program is only allowed on the local stack (loopback endpoints)";
            return null;
        }

        /// <summary>
        /// The connect check for the phone (installed as <c>ChainConfig.ConnectGuard</c>). A11 S1 / S7:
        /// <list type="bullet">
        /// <item>the target must have a phone chain config shipped in this build (<paramref name="pinnedRelay"/> non-null);</item>
        /// <item>the relay URL must be that config's pinned relay, exactly (scheme, host, port, path): a URL from a deep
        /// link, launch arguments or anywhere else never reaches a socket;</item>
        /// <item>the relay must pass <see cref="CheckEndpoint"/> (wss:// for every non-loopback host; loopback only in
        /// development builds) and <see cref="Check"/> (never fallrush.fun).</item>
        /// </list>
        /// The chain emulator target (<c>emu</c>) is a development tool: loopback, development builds only.
        /// </summary>
        public static string CheckConnect(string target, string relayUrl, string pinnedRelay, bool development)
        {
            var t = (target ?? "").Trim().ToLowerInvariant();
            if (t.Length == 0)
                return "refused: no chain target";
            if (string.IsNullOrWhiteSpace(relayUrl))
                return "refused: no relay url";
            if (t == "emu")
            {
                if (!development)
                    return "refused: the chain emulator is a development tool";
                var h = HostOf(relayUrl);
                return h != null && IsLoopback(h) ? Check(null, new[] { relayUrl }) : "refused: the chain emulator must be on loopback";
            }

            if (pinnedRelay == null)
                return $"refused: target '{target}' has no phone chain config in this build";
            if (!SameEndpoint(relayUrl, pinnedRelay))
                return "refused: the relay is not the one pinned in this build's chain config";
            return CheckEndpoint(relayUrl, development, true) ?? Check(null, new[] { relayUrl });
        }

        /// <summary>A11 S7: an endpoint the phone talks to. WebSocket: wss://, RPC: https://; plain ws:// / http:// only to
        /// loopback (adb reverse to the local stack), and loopback only in development builds. Null when allowed.</summary>
        public static string CheckEndpoint(string url, bool development, bool websocket)
        {
            if (string.IsNullOrWhiteSpace(url) || !Uri.TryCreate(url.Trim(), UriKind.Absolute, out var u) || string.IsNullOrEmpty(u.Host))
                return $"refused: unparseable endpoint '{url}'";
            if (!string.IsNullOrEmpty(u.UserInfo))
                return "refused: endpoint carries user info";
            var secure = websocket ? "wss" : "https";
            var plain = websocket ? "ws" : "http";
            var scheme = u.Scheme.ToLowerInvariant();
            if (scheme != secure && scheme != plain)
                return $"refused: {u.Scheme}:// is not a {(websocket ? "WebSocket" : "RPC")} endpoint";
            var loop = IsLoopback(u.Host);
            if (loop && !development)
                return "refused: loopback endpoints are for development builds only";
            if (!loop && scheme != secure)
                return $"refused: {u.Host} needs {secure}:// (TLS)";
            if (IsLiveDomain(u.Host) && !(websocket && IsAppRelay(url)))
                return $"refused: {u.Host} is the live Fall Rush deployment";
            return null;
        }

        /// <summary>Same scheme, host, port and path (case-insensitive scheme / host; a trailing slash ignored).</summary>
        public static bool SameEndpoint(string a, string b)
        {
            if (!Uri.TryCreate(a?.Trim() ?? "", UriKind.Absolute, out var x) || !Uri.TryCreate(b?.Trim() ?? "", UriKind.Absolute, out var y))
                return false;
            return string.Equals(x.Scheme, y.Scheme, StringComparison.OrdinalIgnoreCase)
                   && string.Equals(x.Host, y.Host, StringComparison.OrdinalIgnoreCase)
                   && x.Port == y.Port
                   && string.Equals(x.AbsolutePath.TrimEnd('/'), y.AbsolutePath.TrimEnd('/'), StringComparison.Ordinal)
                   && string.IsNullOrEmpty(x.Query) && string.IsNullOrEmpty(x.Fragment) && string.IsNullOrEmpty(x.UserInfo);
        }

        /// <summary>MD-04: a chain config the phone would sign against. Refused when it names the live program at all (the
        /// phone's configs are the Arena program's) or any fallrush.fun endpoint but the JSON string
        /// <c>"wss://app.fallrush.fun/relay"</c> (FIN-07, exactly).</summary>
        public static string CheckConfigText(string json)
        {
            if (string.IsNullOrEmpty(json))
                return "refused: empty chain config";
            if (json.IndexOf(LiveProgramId, StringComparison.Ordinal) >= 0)
                return "refused: the chain config names the live Fall Rush program";
            if (json.Replace("\"" + AppRelay + "\"", "\"\"").IndexOf(LiveDomain, StringComparison.OrdinalIgnoreCase) >= 0)
                return "refused: the chain config names a fallrush.fun endpoint";
            return null;
        }

        public static bool IsLiveDomain(string host)
        {
            host = host.Trim().TrimEnd('.').ToLowerInvariant();
            return host == LiveDomain || host.EndsWith("." + LiveDomain, StringComparison.Ordinal);
        }

        /// <summary>127.0.0.0/8, ::1, localhost (adb reverse), 10.0.2.2 (the Android emulator's host alias).</summary>
        public static bool IsLoopback(string host)
        {
            host = host.Trim().TrimEnd('.').ToLowerInvariant();
            if (host == "localhost" || host == "::1" || host == "[::1]" || host == "10.0.2.2")
                return true;
            var p = host.Split('.');
            return p.Length == 4 && p[0] == "127" && Array.TrueForAll(p, s => byte.TryParse(s, out _));
        }

        /// <summary>Host of "scheme://host[:port]/…" or a bare "host[:port]"; null if none.</summary>
        public static string HostOf(string endpoint)
        {
            var s = endpoint.Trim();
            if (!s.Contains("://"))
                s = "x://" + s;
            return Uri.TryCreate(s, UriKind.Absolute, out var u) && !string.IsNullOrEmpty(u.Host) ? u.Host : null;
        }
    }
}
