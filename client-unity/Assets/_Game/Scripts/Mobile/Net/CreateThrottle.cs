using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;

namespace FallRush.Mobile.Net
{
    /// <summary>
    /// MD-04 skeptic #4 / A11 S3: the phone signs at most one create_session per 60 s and 5 per hour, whatever a relay
    /// asks, and the count survives an app restart or a new transport (it was per transport, in memory). Wall-clock
    /// seconds in a small plain file (no secret in it). A clock moved backwards counts as "just now" (fail closed).
    /// </summary>
    public sealed class CreateThrottle
    {
        public const int PerHour = 5;
        public const int MinGapSec = 60;
        private readonly string _path;
        private readonly List<long> _at = new List<long>();

        public CreateThrottle(string path)
        {
            _path = path;
            try
            {
                if (path != null && File.Exists(path))
                    foreach (var l in File.ReadAllLines(path))
                        if (long.TryParse(l.Trim(), out var t))
                            _at.Add(t);
            }
            catch (IOException) { /* unreadable: start empty, the next Allow() rewrites it */ }
        }

        /// <summary>Null and records the attempt when a create may be signed now; else why not.</summary>
        public string TryTake(long nowSec)
        {
            for (var i = 0; i < _at.Count; i++)
                if (_at[i] > nowSec)
                    _at[i] = nowSec; // clock went backwards: treat as just now
            _at.RemoveAll(t => nowSec - t >= 3600);
            if (_at.Count >= PerHour)
                return "too many session requests in the last hour";
            if (_at.Count > 0 && nowSec - _at.Max() < MinGapSec)
                return "a session was requested less than a minute ago";
            _at.Add(nowSec);
            try
            {
                if (_path != null)
                    File.WriteAllLines(_path, _at.Select(t => t.ToString()));
            }
            catch (IOException) { /* best effort; the in-memory count still holds */ }
            return null;
        }
    }
}
