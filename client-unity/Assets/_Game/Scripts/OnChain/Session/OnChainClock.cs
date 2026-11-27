using System;

namespace FallRush.OnChain
{
    /// <summary>
    /// P3-D: the chain's tick from World notifications (replaces the server-snapshot <c>TickSync</c> for on-chain play).
    /// <list type="bullet">
    /// <item>Each World of tick w received at t gives an offset sample w − t·rate; the newest-earliest sample of the last
    /// 2 s (max offset) is the least-delayed one, and one-way ≈ RTT/2 is added: chain now ≈ t·rate + offset + one-way.</item>
    /// <item>The local present = chain now + lead + batch − 1 (inputs for [T+lead, T+lead+batch) leave at T).</item>
    /// <item><see cref="Lagging"/> after <c>lagMs</c> without a World (HUD "! LAGGING", chip Pending).</item>
    /// </list>
    /// </summary>
    public sealed class OnChainClock
    {
        private const int Window = 64;
        private readonly double[] _tick = new double[Window];
        private readonly double[] _at = new double[Window];
        private int _n, _i;
        private readonly int _rate;
        public double LastRecvAt { get; private set; } = double.NaN;
        public uint NewestTick { get; private set; }
        public float RttMs = float.NaN;
        public float LagMs = 300f;
        /// <summary>
        /// Input run 2 (2026-11-25): cap of the one-way delay added to the freshest World. RttMs is the bundle's HTTP
        /// getSlot probe, which queues behind the input sends and polls in the browser (measured 700–1,900 ms), so RTT/2
        /// put our clock 10–28 ticks ahead of the arena: production match EmLEdj…, 307 of 412 refused input batches were
        /// stamped too far ahead. A pushed World already carries its delay; the true one-way to the ER is tens of ms.
        /// </summary>
        public float MaxOneWayMs = 60f;
        public long Samples;

        public OnChainClock(int rate) => _rate = rate;

        // input run 3: the disciplined clock (see ChainNow)
        private bool _discInit;
        private double _discOff, _discAt; // the disciplined clock's tick at _discAt
        /// <summary>Largest forward / backward slew of the disciplined clock (fraction of real time) and the snap threshold (ticks).</summary>
        public double SlewUp = 0.20, SlewDown = 0.01, SnapTicks = 90; // a World can only arrive after its tick: the raw estimate is a lower bound, so it pulls the clock up fast and down barely
        public long Snaps;
        /// <summary>false = the raw estimate (the old behaviour; tests and A/B).</summary>
        public bool Disciplined = true;
        /// <summary>Input run 3: the rollup runs exactly <c>rate</c> ticks/s; a rate measured from bunched, late arrivals
        /// read 15–20/s in gaps and walked the estimate seconds off. Only the local stack (20/s) needs the measured rate.</summary>
        public bool NominalRateOnly;
#if UNITY_ANDROID
        /// <summary>A11 N3: when &gt; 0, the snap threshold is this many seconds of chain time at the current rate
        /// (a fixed 90 ticks is 13 s on a 7 ticks/s local stack). Set by OnChainSession on the phone only.</summary>
        public double PhoneSnapSeconds;
#endif

        public void Reset()
        {
            _discInit = false;
            _n = _i = 0;
            LastRecvAt = double.NaN;
            NewestTick = 0;
        }

        public void OnWorld(uint tick, double recvAt)
        {
            if (tick + 30 < NewestTick)
                Reset(); // a new arena (tick restarted)
            if (tick > NewestTick || double.IsNaN(LastRecvAt))
                NewestTick = tick;
            _tick[_i] = tick;
            _at[_i] = recvAt;
            _i = (_i + 1) % Window;
            if (_n < Window)
                _n++;
            LastRecvAt = recvAt;
            Samples++;
        }

        public bool HasData => _n > 0;

        /// <summary>
        /// Measured tick rate (ticks/s) from the World arrivals of the last 4 s (≥ 1.5 s span), else the nominal rate.
        /// The local stack runs 20 ticks/s (50 ms slots: 0.66 × real time); devnet-as runs 30.
        /// </summary>
        public double Rate(double now)
        {
            if (NominalRateOnly)
                return _rate;
#if UNITY_ANDROID
            if (PhoneSnapSeconds > 0)
                return PhoneRate(now);
#endif
            int lo = -1, hi = -1;
            for (var k = 0; k < _n; k++)
            {
                if (now - _at[k] > 4.0)
                    continue;
                if (lo < 0 || _at[k] < _at[lo])
                    lo = k;
                if (hi < 0 || _at[k] > _at[hi])
                    hi = k;
            }

            if (lo < 0 || _at[hi] - _at[lo] < 1.5)
                return _rate;
            var r = (_tick[hi] - _tick[lo]) / (_at[hi] - _at[lo]);
            // only a clearly slower chain (the local stack: 20/s) overrides the nominal rate: on devnet-as the chain runs
            // at exactly 30/s and an estimate from bunched arrivals would only add error (late inputs, measured)
            return r < 5 || r > _rate * 0.85 ? _rate : r;
        }

        /// <summary>
        /// The chain's current tick (fractional) at <paramref name="now"/>. Input run 3 (2026-11-25): disciplined. The
        /// arena runs a steady 30 ticks/s (measured from the account: +15 per 0.5 s), but its Worlds reach the browser late
        /// and in bursts (lateness p95 up to 4.8 s, update gaps of seconds). The raw estimate (freshest World of the last
        /// 2 s) then jumped back when the fresh samples aged out, the prediction found itself ahead of the target, and
        /// AdvanceAndSend resynced every frame without sending inputs (229 resyncs in 10 s at 60 fps; inputs applied 13 %).
        /// Now the clock runs on wall time and the raw estimate only steers it: forward ≤ 20 %, backward ≤ 1 % of real
        /// time, a snap only past 3 s (a new match / a long outage).
        /// </summary>
        public double ChainNow(double now)
        {
            var raw = RawChainNow(now);
            if (!Disciplined || _n == 0)
                return raw;
#if UNITY_ANDROID
            if (PhoneSnapSeconds > 0)
                SnapTicks = PhoneSnapSeconds * Math.Max(1.0, Rate(now)); // A11 N3: 30/s → 90 ticks (unchanged), 7/s → 21
#endif
            if (!_discInit || Math.Abs(raw - Project(now)) > SnapTicks)
            {
                if (_discInit)
                    Snaps++;
                _discInit = true;
                _discOff = raw; // the clock's tick at _discAt
                _discAt = now;
                return raw;
            }

            if (now <= _discAt)
                return _discOff;
            // integrate: advance at the chain rate, then steer toward the raw estimate within the slew limits, so a
            // rate re-estimate or an aged-out sample can never step it back
            var rate = Rate(now);
            var dt = now - _discAt;
            var pred = _discOff + rate * dt;
            var err = raw - pred;
            pred += err > 0 ? Math.Min(err, SlewUp * rate * dt) : Math.Max(err, -SlewDown * rate * dt);
            _discOff = pred;
            _discAt = now;
            return pred;
        }

#if UNITY_ANDROID
        private double _phoneRate = -1;

        /// <summary>
        /// A11 N3 (phone): the rate measured only over the ticks since the last chain stall (no new tick for
        /// max(0.5 s, 4 ticks)), from each tick's first arrival; with no valid measurement the last good one is kept
        /// (not the nominal 30: on a 7 ticks/s stack that ran the clock 4× too fast). The rest is the rule above:
        /// 5 ≤ r ≤ 0.85 × nominal, else nominal. Without this a stall inside the 4 s window read as a slow chain
        /// (8–23 ticks/s on a 30/s chain) and the clock fell 20–30 ticks behind for ~8 s (simulated).
        /// </summary>
        private double PhoneRate(double now)
        {
            if (_phoneRate < 0)
                _phoneRate = _rate;
            if (now == _phoneRateAt)
                return _phoneRate; // ChainNow asks several times per call: measure once per instant
            _phoneRateAt = now;
            // each tick's first arrival in the last 4 s, newest tick first (the ring is in arrival order)
            var n = 0;
            for (var s = _n - 1; s >= 0; s--)
            {
                var k = (_i - _n + s + 2 * Window) % Window; // oldest → newest
                if (now - _at[k] > 4.0)
                    continue;
                var at = _at[k];
                var t = _tick[k];
                var seen = false;
                for (var j = 0; j < n; j++)
                    if (_rTick[j] == t)
                    {
                        _rAt[j] = Math.Min(_rAt[j], at);
                        seen = true;
                        break;
                    }
                if (!seen && n < Window)
                {
                    _rTick[n] = t;
                    _rAt[n] = at;
                    n++;
                }
            }

            // newest tick → older ones, stopping at a stall (the next tick came > stallGap after this one)
            Array.Sort(_rTick, _rAt, 0, n);
            var stallGap = Math.Max(0.5, 4.0 / Math.Max(1.0, _phoneRate));
            var hi = n - 1;
            var lo = hi;
            while (lo > 0 && _rAt[lo] - _rAt[lo - 1] <= stallGap && _rAt[lo - 1] <= _rAt[lo])
                lo--;
            if (hi > 0 && _rAt[hi] - _rAt[lo] >= 1.5)
            {
                var r = (_rTick[hi] - _rTick[lo]) / (_rAt[hi] - _rAt[lo]);
                if (r > _rate * 0.85)
                    _phoneRate = _rate;
                else if (r >= 5)
                    _phoneRate = r; // below 5 is no real chain rate: keep the last good one
            }

            return _phoneRate;
        }

        private readonly double[] _rTick = new double[Window], _rAt = new double[Window];
        private double _phoneRateAt = double.NaN;
        public long PhoneResyncs, PhoneAheadRefusals, PhoneRefusalsUnconfirmed;
        private double _phoneRefusalAt = double.NegativeInfinity, _phoneResyncAt = double.NegativeInfinity;
        /// <summary>Ticks this clock must run ahead of the phone's own chain read before an ahead refusal restarts it.</summary>
        public const double PhoneAheadTicks = 4;
        public const double PhoneResyncGapSec = 2.0;

        /// <summary>
        /// A11 N3 (phone): a batch was refused as too far ahead (status 2, reported by the untrusted relay). The clock
        /// restarts from the freshest World only when (1) a second such refusal comes within 1 s of the previous one,
        /// (2) the last restart is ≥ 2 s ago and (3) the phone's own chain read agrees: this clock is more than
        /// <see cref="PhoneAheadTicks"/> ahead of <paramref name="ownTick"/> + rate × <paramref name="ownAge"/> (an upper
        /// bound of the chain's tick: the age counts from the request's send time). No own read = no restart. A relay
        /// that fakes refusals therefore cannot move the clock. Returns true when it restarted.
        /// </summary>
        public bool PhoneAheadRefusal(double now, double ownTick, double ownAge)
        {
            PhoneAheadRefusals++;
            var second = now - _phoneRefusalAt <= 1.0;
            _phoneRefusalAt = now;
            if (!second || now - _phoneResyncAt < PhoneResyncGapSec || !_discInit)
                return false;
            if (double.IsNaN(ownTick) || ChainNow(now) - (ownTick + Rate(now) * Math.Max(0, ownAge)) <= PhoneAheadTicks)
            {
                PhoneRefusalsUnconfirmed++;
                return false;
            }

            _phoneResyncAt = now;
            PhoneResync();
            return true;
        }

        /// <summary>A11 N3 (phone): the arena refused a batch as too far ahead although this clock put it inside the
        /// window, so this clock runs ahead (after a chain stall the chain does not catch up, and the 1 % slew-down
        /// needs minutes): restart it from the freshest World.</summary>
        public void PhoneResync()
        {
            if (!_discInit)
                return;
            _discInit = false;
            PhoneResyncs++;
        }

#endif
        private double Project(double now) => _discOff + Rate(now) * Math.Max(0, now - _discAt);

        /// <summary>The raw estimate: freshest World of the last 2 s + a capped one-way delay.</summary>
        public double RawChainNow(double now)
        {
            if (_n == 0)
                return 0;
            var rate = Rate(now);
            var best = double.MinValue;
            for (var k = 0; k < _n; k++)
                if (now - _at[k] <= 2.0)
                    best = Math.Max(best, _tick[k] - _at[k] * rate);
            if (best == double.MinValue)
            {
                var j = (_i + Window - 1) % Window;
                best = _tick[j] - _at[j] * rate;
            }

            var oneWay = float.IsNaN(RttMs) ? 45f : Math.Min(MaxOneWayMs, RttMs * 0.5f);
            return now * rate + best + oneWay * 0.001 * rate;
        }

        public bool Lagging(double now) => double.IsNaN(LastRecvAt) || (now - LastRecvAt) * 1000.0 > LagMs;

        public float AgeMs(double now) => double.IsNaN(LastRecvAt) ? float.NaN : (float)((now - LastRecvAt) * 1000.0);
    }
}
