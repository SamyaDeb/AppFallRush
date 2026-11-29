using System;
using System.Collections.Generic;
using System.Text;
using FallRush.Client;
using FallRush.Net;
using FallRush.Shared;
using UnityEngine;
using UnityEngine.InputSystem;
using UnityEngine.SceneManagement;

namespace FallRush.OnChain
{
    /// <summary>
    /// P3-D: on-chain play. Joins an arena (the local chain emulator, P2's local stack or devnet-as), loads its map,
    /// and drives the Classic screens through <see cref="ClientSim.Feed"/> (<see cref="IChainFeed"/>): every World →
    /// snapshot (remote players interpolated 100–150 ms by <see cref="Interpolation"/>), round, events, match state; the
    /// own player is predicted on rush-core (<see cref="OnChainPrediction"/>) with inputs stamped T+3 in batches of 3.
    /// The chain chip reads <see cref="OnChainChainAdapter"/>. F3 (with the netcode HUD) shows tick health.
    /// Entry: menu "Play On-Chain (preview)", <c>?onchain=emu</c> / <c>-fallrushOnchain emu</c>, or the Classic →
    /// on-chain switch at the Final (<see cref="StartFinal"/>).
    /// </summary>
    [DefaultExecutionOrder(-60)] // before ClientSim (-50): its Remote.BeginFrame sees this frame's Worlds
    public sealed class OnChainSession : MonoBehaviour, IChainFeed
    {
        public static OnChainSession Instance { get; private set; }

        public ChainConfig Cfg;
        /// <summary>Switch mode: the Classic match this Final continues (names, places), the slot to take, the arena.</summary>
        public MatchStateMessage BaseMatch;
        public int WantSlot = -1;
        /// <summary>Hybrid pre-join: the Classic match id (hex) whose arena lobby to join.</summary>
        public string MatchHex;
        public bool Spectate;
        /// <summary>fullchain: the arena plays the whole match (rounds 1–4, <c>fonc</c> <c>"all":true</c>): the map follows
        /// the World's <c>map_key</c> (scene + prediction blob per round), the feed reads the World's director, and the
        /// screens go back to the game server only when its match returns to the lobby.</summary>
        public bool FullMatch;
        private byte _mapId = 255;

        private IRushCore _core;
        private IChainTransport _tx;
        private OnChainClock _clock;
        private OnChainPrediction _pred;
        private readonly OnChainMatchFeed _feed = new OnChainMatchFeed();
        private readonly OnChainChainAdapter _adapter = new OnChainChainAdapter();
        private readonly List<WorldMsg> _worlds = new List<WorldMsg>(64);
        private readonly List<InputConfirm> _confirms = new List<InputConfirm>(64);
        private byte[] _map;
        private string _mapKey;
        private bool _sceneRequested;
        private byte[] _newest = new byte[4096];
        private int _newestLen;
        private uint _newestTick;
        private bool _hasNewest;
        private int _ownSlot = 255;
        private uint _arenaKey;
        private double _frac;
        private string _status = "connecting …";
        private bool _panel;
        private float _matchFedAt;
        private MatchPhase _lastMatchPhase = (MatchPhase)255;

        // input batches (wire-v0 §2)
        private readonly byte[] _batch = new byte[6 + 8 * 5];
        private int _pending;
        private uint _pendingFirst;

        // stats
        public long Updates, Batches, BatchesRejected, BatchesUnconfirmed, Resyncs, Lagged;
        /// <summary>P3-J: the arena rejected our session key (revoked or expired SessionTokenV2). harden #13: only on
        /// SessionInvalid (confirm status 5 / 6027), cleared once an input lands again (<see cref="SessionHealth"/>).</summary>
        public bool SessionExpired => _health.Expired;
        private readonly SessionHealth _health = new SessionHealth();
        private readonly JoinSupervisor _joinSup = new JoinSupervisor();
        private long _acceptedBatches;
        private long _updatesMark, _batchesMark;
        public float UpdatesPerSec, BatchesPerSec, ConfirmP50, ConfirmP95;
        private double _statsAt;
        private readonly float[] _confirmMs = new float[128];
        private int _confirmN;
        private double _lastLagAt = -1;

        public IChainTransport Transport => _tx;
        public OnChainPrediction Prediction => _pred;
        public OnChainClock Clock => _clock;
        public string Status => _status;
        public int OwnSlot => _ownSlot;
        /// <summary>P4: our slot is out of the on-chain round (eliminated): the economy HUD shows bets + the drop bar.</summary>
        public bool OwnOut => ClientSim.Instance != null && ClientSim.Instance.OwnOutOfSim;
        public uint NewestTick => _newestTick;

        [RuntimeInitializeOnLoadMethod(RuntimeInitializeLoadType.AfterSceneLoad)]
        private static void Install()
        {
            OnChainEntry.Play = () => Begin(ChainConfig.FromArgs());
            // harden #13: the Deal screen hides the server's local-seed deal while a whole on-chain match is pre-joined
            MatchHud.OnChainDealPending = () => Instance != null && Instance.DealPendingOnChain;
            SceneManager.sceneLoaded -= OnSceneLoaded;
            SceneManager.sceneLoaded += OnSceneLoaded;
            OnSceneLoaded(SceneManager.GetActiveScene(), LoadSceneMode.Single);
        }

        private static bool _autoStarted;

        private static void OnSceneLoaded(Scene scene, LoadSceneMode mode)
        {
            // ?onchain=emu|local|devnet (-fallrushOnchain …): straight into on-chain play from the menu.
            if (_autoStarted || Instance != null || string.IsNullOrEmpty(ChainConfig.TargetArg()) || RcSelfTest.Requested)
                return;
            if (scene.name.IndexOf("Menu", StringComparison.OrdinalIgnoreCase) < 0)
                return;
            _autoStarted = true;
#if UNITY_ANDROID
            // A11: the phone's relay comes from its shipped config, read by a boot coroutine: start once it is there
            if (ChainConfig.AutoStartDeferred(ChainConfig.PhoneConfigReady))
            {
                var go = new GameObject("OnChainAutoStart");
                DontDestroyOnLoad(go);
                go.AddComponent<AutoStartWhenReady>();
                return;
            }
#endif
            Begin(ChainConfig.FromArgs());
        }
#if UNITY_ANDROID

        private sealed class AutoStartWhenReady : MonoBehaviour
        {
            private void Update()
            {
                if (ChainConfig.AutoStartDeferred(ChainConfig.PhoneConfigReady))
                    return;
                if (Instance == null)
                    Begin(ChainConfig.FromArgs());
                Destroy(gameObject);
            }
        }
#endif

        /// <summary>Starts a standalone on-chain session (menu entry / URL arg).</summary>
        public static OnChainSession Begin(ChainConfig cfg)
        {
            if (Instance != null)
                return Instance;
            var go = new GameObject("OnChainSession");
            DontDestroyOnLoad(go);
            var s = go.AddComponent<OnChainSession>();
            s.Cfg = cfg;
            // P3-G: watch only (late joiners, eliminated players): no slot, no inputs, the same spectate camera (Tab).
            s.Spectate = Array.IndexOf(Environment.GetCommandLineArgs(), "-fallrushOnchainSpectate") >= 0 || NetTargets.GetQueryParam(Application.absoluteURL, "onchainspectate") == "1";
            return s;
        }

        /// <summary>The Classic → on-chain switch (task F): continue <paramref name="classic"/> with its Final on the arena.</summary>
        public static OnChainSession StartFinal(ChainConfig cfg, MatchStateMessage classic, int slot)
        {
            var s = Begin(cfg);
            s.BaseMatch = classic;
            s.WantSlot = slot;
            s.Spectate = slot < 0 || slot >= 12;
            return s;
        }

        private void Awake() => Instance = this;

        private void Start()
        {
            Cfg ??= ChainConfig.FromArgs();
            Cfg.ApplyRollupDefaults(); // input run: window 13 / T+5 on the rollup (?window=8 = the old behaviour)
            _clockNominal = Cfg.target == "devnet";
            _createdAt = ClientSim.Now;
            _clock = new OnChainClock(Cfg.rate) { LagMs = Cfg.lagMs, NominalRateOnly = _clockNominal };
            _prevFrameRate = Application.targetFrameRate;
            Application.targetFrameRate = 60; // on-chain play: leave CPU to the chain link (a relay may share the machine)
            _core = RushCoreAbi.Create();
#if UNITY_WEBGL && !UNITY_EDITOR
            _tx = new BundleChainTransport();
            Cfg.world = BundleChainTransport.Layout; // the bundle normalises the account (P2's offsets live in its config)
#else
            _tx = new WsChainTransport();
#endif
            _adapter.Emulator = Cfg.target == "emu";
            _extraLead = Cfg.target == "emu" ? 0 : 2; // rollup: P0.5 saw inputs applied at T+2 (p50) / T+6 (p95)
#if UNITY_ANDROID
            // A11 (hard rule 1): never reach the live Fall Rush deployment; no guard installed = no connection
            var refused = ChainConfig.ConnectGuard == null ? "refused: the mobile live guard is not installed" : ChainConfig.ConnectGuard(Cfg);
            if (refused != null)
            {
                _status = refused;
                Debug.LogError("[onchain] " + refused);
                enabled = false;
                return;
            }

            // A11 MD-04: the phone's own transport (it signs its transactions; the relay holds no keys)
            var phoneTx = ChainConfig.TransportFactory?.Invoke(Cfg);
            if (phoneTx != null)
            {
                _tx.Dispose();
                _tx = phoneTx;
                PhoneInputStart();
            }
#endif
            _tx.Connect(Cfg);
            _tx.Join(NetBootstrap.ClientName(), WantSlot, Spectate, MatchHex, FullMatch);
            _feed.Base = BaseMatch;
            _feed.Full = FullMatch;
            _panel = NetTargets.GetQueryParam(Application.absoluteURL, "hud") == "1" || Array.Exists(Environment.GetCommandLineArgs(), a => a == "-fallrushHud");
            var auto = OnChainAutoPlay.Arg();
            if (auto > 0)
                OnChainAutoPlay.Attach(this, auto);
            // P4 economy (rollup targets): chips on first use, markets, drops, receipt
            if (Cfg.target != "emu")
            {
                ChainEconomy.Ensure();
                EconomyHud.Ensure();
            }
            ChaosDropView.Ensure(); // drop telegraphs (any target: an empty queue shows nothing)
            Debug.Log($"[onchain] session: target {Cfg.target} via {_tx.Name} {Cfg.url}, lead T+{Cfg.inputLead}, {Cfg.batchTicks} ticks per tx, core {(_core.Ready ? $"0x{_core.Version:x}" : "loading")}");
        }

        private int _prevFrameRate = -1;

        private void OnDestroy()
        {
            Application.targetFrameRate = _prevFrameRate;
            if (Instance == this)
                Instance = null;
            var cs = ClientSim.Instance;
            if (cs != null && ReferenceEquals(cs.Feed, this))
            {
                if (BaseMatch != null)
                    cs.FeedHandBack(); // the switch: back to the game server's screens (its champion = the arena's)
                else
                {
                    cs.Feed = null;
                    cs.FeedReset();
                    cs.Remote.Tuning = FallRush.Net.Interpolation.Profile.Classic;
                }
            }

            if (ReferenceEquals(ChainAdapters.Override, _adapter))
                ChainAdapters.Override = null;
            _pred?.Dispose();
            _tx?.Dispose();
            FallRush.Client.ChaosDropFx.Clear();
        }

        /// <summary>Ends on-chain play (back to the game server's state, or the menu).</summary>
        public void End()
        {
            FallRush.Client.ChaosDropFx.Clear();
            Destroy(gameObject);
        }

        // ------------------------------------------------------------------ IChainFeed

        public bool OverridesServer => isActiveAndEnabled && !_handedBack && (MatchHex == null || ServerConfirmed);
        /// <summary>P3-M: a pre-joined session takes over only once the game server confirms the on-chain Final
        /// (<c>fonc final_onchain</c>); if the server runs the Final itself, the client stays on its screens.</summary>
        public bool ServerConfirmed;
        private bool _handedBack;

        /// <summary>harden #13: a whole on-chain match whose feed does not drive the screens yet: the game server's Deal
        /// screen shows its own local-seed deal, while the arena deals from <c>Match.vrf_seed</c>.</summary>
        public bool DealPendingOnChain
        {
            get
            {
                if (!FullMatch || _handedBack || !isActiveAndEnabled)
                    return false;
                var cs = ClientSim.Instance;
                return cs == null || !ReferenceEquals(cs.Feed, this);
            }
        }

        public double PresentTick => _pred != null && _pred.HasState && (OwnPlaying || _pred.Slot < 0) ? _pred.Present + _frac : double.NaN;

        private bool OwnPlaying
        {
            get
            {
                var cs = ClientSim.Instance;
                return _ownSlot < 12 && cs != null && !cs.OwnOutOfSim && _hasNewest;
            }
        }

        public bool TrySampleOwn(out Vector3 feet, out Vector3 vel, out byte flags, out byte yaw, out byte stun)
        {
            feet = vel = Vector3.zero;
            flags = yaw = stun = 0;
            if (_pred == null || !_pred.HasState || !OwnPlaying)
                return false;
            feet = _pred.RenderFeet((float)_frac) + _pred.RenderOffset;
            _pred.Newest(out vel, out flags, out yaw, out stun, out _);
            return true;
        }

        /// <summary>
        /// Smooth run: bots are drawn from the own prediction at the predicted present (their brain runs inside rush-core
        /// step, so they are exact up to the other humans' unknown inputs; any rebase jump is blended per slot). Other
        /// humans stay on the interpolation buffer (<see cref="FallRush.Net.Interpolation.Profile.OnChain"/>) unless
        /// <c>predictHumans</c> is set (live but corrected when they change input). Not while spectating (no prediction).
        /// </summary>
        public bool TrySampleRemote(int slot, out Vector3 feet, out Vector3 vel, out byte flags, out byte yaw, out byte stun)
        {
            feet = vel = Vector3.zero;
            flags = yaw = stun = 0;
            if (_pred == null || !_pred.HasState || slot < 0 || slot >= 12 || slot == _pred.Slot || slot == _ownSlot && _pred.Slot >= 0)
                return false;
            if (_pred.IsBot(slot) ? !Cfg.predictBots : !Cfg.predictHumans)
                return false;
            if (!_pred.RenderSlot(slot, (float)_frac, out feet))
                return false;
            _pred.NewestSlot(slot, out vel, out flags, out yaw, out stun, out _);
            RemotePredicted++;
            return true;
        }

        /// <summary>Remote samples served from the prediction (F3).</summary>
        public long RemotePredicted;

        // ------------------------------------------------------------------ frame

        private void Update()
        {
            var now = ClientSim.Now;
            var kb = Keyboard.current;
            if (kb != null && kb.f3Key.wasPressedThisFrame)
                _panel = !_panel;
            _tx.Pump(now);
            _feed.Full = FullMatch; // fullchain: may be set by the server's confirmation after Start
            _clock.RttMs = _tx.RttMs;
            if (_tx.Error != null)
                _status = _tx.Error;
            if (!_core.Ready)
            {
                _status = _core.Error ?? "loading rush-core …";
                // harden #13 review: rush_core.wasm failed for good (state −1) in a game-server session: end it (else a
                // confirmed whole match froze on the hold, and an unconfirmed pre-join lingered and kept the Deal screen
                // on "Dealing on-chain" for the following Classic matches)
                if (_core.Error != null && BaseMatch != null)
                {
                    Debug.LogWarning("[onchain] " + _core.Error + "; leaving the arena");
                    if (FullMatch && WholeMatchConfirmed)
                        OnChainNotice.Show("Could not start on-chain play: watch this match on /live");
                    End();
                }
                return;
            }

            var j = _tx.Joined;
            // harden #13: a confirmed whole match whose join failed / hangs: re-join once as a spectator, then give up
            // (before, this returned here for good: a frozen hold for the whole match, no timeout ran). Review: a
            // (re)connect during a whole match (final_onchain, no pre-join: MatchHex null) is confirmed by that message
            switch (_joinSup.Step(now, FullMatch, WholeMatchConfirmed, j != null, _tx.Error))
            {
                case JoinSupervisor.Action.RejoinSpectate:
                    Debug.LogWarning($"[onchain] whole match: no on-chain join {(_tx.Error != null ? "(" + _tx.Error + ")" : $"in {JoinSupervisor.RejoinSeconds:F0} s")} after the server's confirmation; re-joining as a spectator");
                    Spectate = true;
                    WantSlot = -1;
                    _tx.Join(NetBootstrap.ClientName(), -1, true, MatchHex, FullMatch);
                    return;
                case JoinSupervisor.Action.GiveUp:
                    Debug.LogWarning($"[onchain] whole match: the spectator join failed too ({_tx.Error ?? "timeout"}); leaving the arena");
                    OnChainNotice.Show("Could not join on-chain: watch this match on /live");
                    End();
                    return;
            }

            if (j == null)
            {
                // harden #13 review: a pre-join that never joined must still notice the server's fallback (it plays the
                // match / Final itself): before, this returned first, the session lingered for good, and its
                // DealPendingOnChain hid the deal of every following Classic match ("Dealing on-chain")
                if (MatchHex != null && !ServerConfirmed && PrejoinAbandoned(ClientSim.Instance, now))
                {
                    Debug.Log("[onchain] pre-join never joined and the server moved on without the arena: leaving the arena");
                    End();
                }
                return;
            }
            if ((!_sceneRequested || j.slot != _ownSlot && j.slot < 255) && (MatchHex == null || ServerConfirmed))
                OnJoined(j);
            else if (_joinedAt < 0)
                _joinedAt = ClientSim.Now;

            var cs = ClientSim.Instance;
            if (cs != null && !ReferenceEquals(cs.Feed, this) && !_handedBack && OverridesServer)
            {
                cs.Feed = this;
                // P7-UX2 (OC-49): drop the Classic server's snapshots at the switch. The buffer held the Classic tick
                // (~300k) and arena ticks restart at 0, so every arena World was refused ("not newer") and a spectator's
                // hazard clock (no prediction → Remote.RenderTick) ran on the Classic clock: every lid ring had "retired"
                // (only the inner 3×3 drew) and the other players froze in mid-air. Alive finalists' opponents too.
                cs.Remote.Reset();
                // smooth run: rollup Worlds arrive late and in bursts; the Classic 100–150 ms buffer froze then jumped them
                if (Cfg.smoothRemotes)
                    cs.Remote.Tuning = FallRush.Net.Interpolation.Profile.OnChain;
            }
            if (MatchHex != null && !ServerConfirmed)
            {
                // pre-joined, not confirmed: keep the arena link warm but do not touch the screens; the server's own
                // Final (failure path) ends this session when its match moves on
                var sm0 = cs != null ? cs.ServerMatch : null;
                if (sm0 != null && (sm0.Phase >= MatchPhase.Champion || sm0.Phase == MatchPhase.LobbyOpen) && _resultLogged == false && _joinedAt >= 0 && now - _joinedAt > 20)
                {
                    Debug.Log("[onchain] the server ran the Final itself (no final_onchain): leaving the arena");
                    End();
                }
                else if (FullMatch && sm0 != null && sm0.Phase == MatchPhase.RoundActive)
                {
                    // fullchain fallback: the server plays this match itself (Classic round running, no final_onchain)
                    Debug.Log("[onchain] the server plays the match itself (no final_onchain): leaving the arena");
                    End();
                }

                _tx.DrainWorlds(_worlds);
                _worlds.Clear();
                return;
            }

            _worlds.Clear();
            _tx.DrainWorlds(_worlds);
            if (!_handedBack) // after the switch hand-back the game server drives the screens again
            {
                foreach (var w in _worlds)
                    OnWorldMsg(in w, cs);
                if (_worlds.Count > 0 && cs != null && _hasNewest)
                    AfterWorlds(cs, now);
            }

            _confirms.Clear();
            _tx.DrainConfirms(_confirms);
            foreach (var c in _confirms)
            {
                // the program refused our session key (SessionInvalid 6027: revoked / expired token): inputs no longer
                // count. harden #13: only status 5 raises the banner; an accepted batch clears it
                if (_health.OnConfirm(c.Status))
                    Debug.LogWarning("[onchain] session expired / revoked: inputs rejected (status " + c.Status + ")");

                if (c.Status == 0)
                    _acceptedBatches++;
                OnBatchConfirm(in c, now);
#if UNITY_ANDROID
                PhoneCountStatus(c.Status);
#endif
                if (c.Status == 1 || c.Status == 2 || c.Status == 3 || c.Status == 5)
                    BatchesRejected++; // late / out of window / bad slot
                else if (c.Status != 0)
                    BatchesUnconfirmed++; // timeout or a transport error: may still have landed
                _confirmMs[_confirmN++ % _confirmMs.Length] = c.LatencyMs;
            }

#if UNITY_ANDROID
            PhoneInputWindowTick();
#endif
            AdaptLead(now);
            ResendHeld();
            AdvanceAndSend(cs, now);
            InputHealthLog(now);
            _pred?.UpdateSmoothing(Time.deltaTime);
            _pred?.UpdateSlotSmoothing(Time.deltaTime);

            var lag = _clock.Lagging(now);
            if (lag && _hasNewest && _lastLagAt < 0)
            {
                Lagged++;
                _lastLagAt = now;
            }
            else if (!lag)
                _lastLagAt = -1;
            _adapter.Live = _hasNewest && (!lag || _handedBack);
            PollSolana();
            Stats(now);
            if (BaseMatch != null)
                SuperviseSwitch(cs, now);
        }

        private double _startedAt = -1, _joinedAt = -1, _createdAt = -1;

        /// <summary>harden #13 review: the game server's confirmation of a whole on-chain match: its
        /// <c>final_onchain</c> after our pre-join, or a (re)connect's <c>final_onchain</c> (no pre-join, no match id).</summary>
        private bool WholeMatchConfirmed => ServerConfirmed || MatchHex == null && BaseMatch != null;

        /// <summary>harden #13 review: an unconfirmed pre-join whose join never resolved, while the server runs the
        /// match itself (whole match: a Classic round is running) or is done with it (champion / lobby, after 20 s).</summary>
        private bool PrejoinAbandoned(ClientSim cs, double now)
        {
            var sm = cs != null ? cs.ServerMatch : null;
            return sm != null && PrejoinRules.Abandoned(sm.Phase, FullMatch, _createdAt >= 0 ? now - _createdAt : 0);
        }

        /// <summary>
        /// P3-F: in the Classic → on-chain switch, hand the screens back to the game server once it has the arena's
        /// result (its match reaches CHAMPION: same champion), or when the arena never delivered a World (failure path:
        /// chip ! Pending, then ● Server).
        /// </summary>
        private void SuperviseSwitch(ClientSim cs, double now)
        {
            if (_startedAt < 0)
                _startedAt = now;
            var sm = cs != null ? cs.ServerMatch : null;
            if (FullMatch && ServerConfirmed)
            {
                // fullchain: the arena's screens (rounds 1–4, champion, receipt) until the server's match is back in the
                // lobby (its one held round ends with the arena's champion); its round-1 placements are not shown
                if (sm != null && sm.Phase == MatchPhase.LobbyOpen && _joinedAt >= 0)
                {
                    Debug.Log("[onchain] whole match over: the server is back in the lobby; leaving the arena");
                    End();
                    return;
                }

                if (sm != null && sm.Phase == MatchPhase.Aborted && !_resultLogged)
                {
                    End();
                    return;
                }

                if (!_hasNewest && _joinedAt >= 0 && now - _joinedAt > SwitchTimeoutSeconds)
                {
                    Debug.LogWarning($"[onchain] whole match: no World from {Cfg.url} in {SwitchTimeoutSeconds} s; back to the game server");
                    End();
                }

                return;
            }

            if (sm != null && sm.Phase >= MatchPhase.Champion && sm.Phase != MatchPhase.Aborted)
            {
                if (!_handedBack)
                {
                    // the server's screens again (same champion); the chip / receipt stay on-chain (Rollup ✓, then
                    // Solana ✓ once the Match is committed back to Solana)
                    Debug.Log($"[onchain] switch done: server match {sm.Phase}, champion {sm.Champion}; handing back");
                    _handedBack = true;
                    cs?.FeedHandBack();
                }

                return;
            }

            if (sm != null && (sm.Phase == MatchPhase.LobbyOpen || sm.Phase == MatchPhase.Aborted))
            {
                End();
                return;
            }

            // failure path: joined (the arena started) but no World within the timeout; a pre-join waits for the lobby
            if (!_hasNewest && (_joinedAt >= 0 ? now - _joinedAt : MatchHex == null ? now - _startedAt : 0) > SwitchTimeoutSeconds)
            {
                Debug.LogWarning($"[onchain] switch failed: no World from {Cfg.url} in {SwitchTimeoutSeconds} s; back to the game server");
                End();
            }
        }

        public const float SwitchTimeoutSeconds = 8f;

        private float _solanaAt;
        private bool _solanaPolling;
        private int _solanaChecks;

        /// <summary>P3-M: after the Final, the receipt chip turns ⬢ Solana ✓ once the Match account is owned by the game
        /// program on Solana again (finalize_match committed + undelegated it).</summary>
        private void PollSolana()
        {
            if (!_resultLogged || _adapter.Committed || _adapter.Emulator || string.IsNullOrEmpty(_matchPda) || _solanaPolling || Time.unscaledTime < _solanaAt)
                return;
            _solanaAt = Time.unscaledTime + 4f;
            _solanaPolling = true;
            var url = Cfg.target == "local" ? "http://127.0.0.1:8899" : "https://api.devnet.solana.com";
            var body = "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"getAccountInfo\",\"params\":[\"" + _matchPda + "\",{\"encoding\":\"base64\",\"commitment\":\"confirmed\"}]}";
            var req = new UnityEngine.Networking.UnityWebRequest(url, "POST")
            {
                uploadHandler = new UnityEngine.Networking.UploadHandlerRaw(Encoding.UTF8.GetBytes(body)),
                downloadHandler = new UnityEngine.Networking.DownloadHandlerBuffer(),
            };
            req.SetRequestHeader("Content-Type", "application/json");
            req.SendWebRequest().completed += _ =>
            {
                _solanaPolling = false;
                var t = req.result == UnityEngine.Networking.UnityWebRequest.Result.Success ? req.downloadHandler.text : null;
                if (_solanaChecks++ < 3 || t == null)
                {
                    var oi = t?.IndexOf("\"owner\":", StringComparison.Ordinal) ?? -1;
                    Debug.Log($"[onchain] Solana check {_matchPda}: {(t == null ? "error " + req.error : oi >= 0 ? t.Substring(oi, Math.Min(56, t.Length - oi)) : "no account yet")}");
                }

                req.Dispose();
                if (t != null && t.Contains("\"owner\":\"" + ProgramId + "\""))
                {
                    _adapter.Committed = true;
                    Debug.Log($"[onchain] Solana ✓: Match {_matchPda} is back on Solana (committed)");
                }
            };
        }

        public const string ProgramId = "4yehffTS5zxw9vqHpmiAgxoqqUDBVgrCTyH5eyL4Dsk4";
        private string _matchPda;

        private void OnJoined(JoinInfo j)
        {
            _ownSlot = j.slot;
            ChainAdapters.Override = _adapter; // from the join on (a pre-join stays invisible until the Final starts)
            // P5: the switch's "no World" window starts at this join (a pre-join's early join result set _joinedAt at
            // roster lock, minutes before the server confirms the Final: the 8 s check then fired at once, WebGL hybrid)
            _joinedAt = ClientSim.Now;
            _feed.OwnSlot = j.slot;
            _adapter.Arena = j.arena;
            if (!string.IsNullOrEmpty(j.match) && j.match.Length >= 32 && j.match.Length <= 44 && Cfg.target != "emu")
            {
                _matchPda = j.match; // the rollup join reports the Match PDA (base58)
                var cluster = Cfg.target == "local" ? "custom&customUrl=http%3A%2F%2F127.0.0.1%3A8899" : "devnet";
                _adapter.AccountUrl = $"https://explorer.solana.com/address/{_matchPda}?cluster={cluster}";
                _adapter.RollupUrl = $"https://explorer.solana.com/address/{j.arena}?cluster=custom&customUrl=https%3A%2F%2Fdevnet-as.magicblock.app";
            }
            for (var i = 0; i < 12; i++)
            {
                _feed.Names[i] = null;
                _feed.Bots[i] = false;
            }

            foreach (var r in j.roster ?? Array.Empty<RosterEntry>())
                if (r.slot >= 0 && r.slot < 12)
                {
                    _feed.Bots[r.slot] = r.kind == "bot";
                    _feed.Names[r.slot] = !string.IsNullOrEmpty(r.name) ? r.name : r.kind == "bot" ? $"Bot {r.slot}" : $"Player {r.slot}";
                }

            if (_sceneRequested)
                return;
            _sceneRequested = true;
            if (FullMatch)
            {
                // fullchain: the World says which map (lobby, then each round's); FollowWorldMap loads it
                if (!WorldAccLayout.CoreMatches(j.coreVersion, _core.Version))
                {
                    CoreMismatch = true;
                    _status = $"arena core v{j.coreVersion & 0xFFFF} != client core v{_core.Version & 0xFFFF}: update the client";
                    Debug.LogError($"[onchain] {_status}");
                    return;
                }

                _status = $"joined {j.arena} slot {(j.slot < 12 ? j.slot.ToString() : "spectator")} (whole match)";
                Debug.Log($"[onchain] {_status}");
                return;
            }

            _mapKey = string.IsNullOrEmpty(j.map) ? "CrumbleShelf" : j.map;
            var asset = Resources.Load<TextAsset>("feellab/" + _mapKey);
            if (asset == null)
            {
                _status = $"no map blob for {_mapKey}";
                return;
            }

            _map = asset.bytes;
            if (!WorldAccLayout.CoreMatches(j.coreVersion, _core.Version))
            {
                // P4 0.1: another rush-core = another simulation; predicting it would desync every tick
                CoreMismatch = true;
                _status = $"arena core v{j.coreVersion & 0xFFFF} != client core v{_core.Version & 0xFFFF}: update the client";
                Debug.LogError($"[onchain] {_status}");
                return;
            }
            _status = $"joined {j.arena} slot {(j.slot < 12 ? j.slot.ToString() : "spectator")}";
            Debug.Log($"[onchain] {_status}, map {_mapKey}");
            var scene = "Map_" + _mapKey;
            if (SceneManager.GetActiveScene().name != scene)
                SceneManager.LoadScene(scene);
        }

        /// <summary>
        /// fullchain: at each map change of the World (lobby → round 1 … round 4): that map's blob for the prediction (a
        /// new core world on the next World) and its scene.
        /// </summary>
        private void FollowWorldMap(byte mapId)
        {
            if (mapId == _mapId)
                return;
            var key = MapPoolV1.KeyOf(mapId);
            var asset = Resources.Load<TextAsset>("feellab/" + key);
            if (asset == null)
            {
                _status = $"no map blob for {key}";
                Debug.LogWarning($"[onchain] {_status} (map id {mapId})");
                return;
            }

            _mapId = mapId;
            _mapKey = key;
            _map = asset.bytes;
            _pred?.Dispose(); // re-init on this map at the next World (AfterWorlds)
            _pred = null;
            _pending = 0;
            var scene = NetBootstrap.SceneForMap(mapId);
            Debug.Log($"[onchain] whole match: map {key} (id {mapId}) → {scene}");
            if (SceneManager.GetActiveScene().name != scene)
                SceneManager.LoadScene(scene);
        }

        /// <summary>fullchain: the scene name for a World map id (tests).</summary>
        public static string SceneForWorldMap(byte mapId) => NetBootstrap.SceneForMap(mapId);

        private int _dropsSeen;
        /// <summary>P4: a Chaos Drop appeared in the World (kind, trigger tick).</summary>
        public event Action<byte, uint> DropSeen;

        /// <summary>P4: the newest World's tick and RUSH tick (the economy HUD's drop bar / bet windows).</summary>
        public uint LastWorldTick, LastRushTick;

        /// <summary>P4 0.1: the arena's match runs another rush-core version; this client refuses it.</summary>
        public bool CoreMismatch { get; private set; }
        private uint _serial;

        private void OnWorldMsg(in WorldMsg m, ClientSim cs)
        {
            var lay = Cfg.world;
            if (m.Len < lay.offset + WorldView.Size)
                return;
            var tick = lay.Tick(m.Acc);
            var wl = lay.WorldLen(m.Acc, m.Len);
            var view = new WorldView(m.Acc, lay.offset, wl);
            if (!view.Valid)
            {
                _status = $"bad World ({wl} B)";
                return;
            }

            Updates++;
            _clock.OnWorld(view.Tick, m.RecvAt);
            var key = view.RushTick ^ (uint)view.HazardSeed;
            // P4 0.1 / 0.2: the core version + match serial in the arena header
            var core = lay.CoreVersion(m.Acc);
            if (!WorldAccLayout.CoreMatches(core, _core.Version))
            {
                if (!CoreMismatch)
                    Debug.LogError($"[onchain] arena core v{core & 0xFFFF} != client core v{_core.Version & 0xFFFF}: refusing the arena");
                CoreMismatch = true;
                _status = "arena runs another core: update the client";
                return;
            }
            var serial = lay.ArenaSeq(m.Acc);
            if (serial != 0 && _serial != 0 && serial < _serial)
                return; // a stale read of the previous match
            if (serial != 0 && _serial != 0 && serial > _serial)
            {
                _serial = serial;
                NewArena(cs); // a new match on this arena (exact, no tick heuristic)
            }
            else if (serial != 0)
                _serial = serial;
            else if (_hasNewest && view.Tick + 30 < _newestTick)
            {
                if (view.Tick >= 30 || _newestTick < 300)
                    return; // a stale read (a slow poll reply / the slower socket), not a restart: a new match restarts at tick 0
                NewArena(cs); // the arena restarted
            }
            if (_hasNewest && view.Tick <= _newestTick)
                return; // old / duplicate (a poll reply)
            if (FullMatch && !CoreMismatch)
                FollowWorldMap(view.MapKey);
            _feed.OnWorld(in view, m.RecvAt);
            // P4: the drop queue for the hazard views (Lid Frenzy lids, Sweeper Rush) and the economy HUD
            var vv = view;
            FallRush.Client.ChaosDropFx.Set(i => (vv.DropTick(i), vv.DropKind(i), vv.DropArg(i)), view.RoundStart, view.HazardSeed);
            for (var i = _dropsSeen; i < 8 && view.DropKind(i) != 0; i++)
            {
                // P4 feel: when this client first sees a drop vs when it resolves (the telegraph it actually got)
                _dropsSeen = i + 1;
                Debug.Log($"[onchain] drop seen {FallRush.Client.ChaosDropFx.Names[view.DropKind(i)]} at tick {view.Tick} trigger {view.DropTick(i)} telegraph {(int)view.DropTick(i) - (int)view.Tick} ticks ({((int)view.DropTick(i) - (int)view.Tick) / 30f:F2} s) recv {m.RecvAt:F3}");
                DropSeen?.Invoke(view.DropKind(i), view.DropTick(i));
            }
            if (view.DropKind(0) == 0)
                _dropsSeen = 0;
            LastWorldTick = view.Tick;
            LastRushTick = view.RushTick;
            if (cs != null)
            {
                cs.FeedSnapshot(view.Tick, new ReadOnlySpan<PlayerState>(_feed.Players, 0, _feed.PlayerCount), _ownSlot, m.RecvAt);
                foreach (var e in _feed.NewEvents)
                    cs.FeedRaceEvent(in e);
            }

            Buffer.BlockCopy(m.Acc, lay.offset, _newest, 0, wl);
            _newestLen = wl;
            _newestTick = view.Tick;
            _hasNewest = true;
            _applied = _ownSlot < 12 ? lay.Applied(m.Acc, _ownSlot) : 0;
            // inputs are latched in intro / countdown too (the rules neutralise them): measure there, so the lead has
            // settled before RUSH
            var timed = view.Phase == WorldView.PhaseIntro || view.Phase == WorldView.PhaseCountdown || view.Phase == WorldView.PhaseRush;
            // fullchain: a slot that is out / done for this round is not stepped (World v2), so its inputs are never
            // applied: that is not an expired session (production canary: a player out of round 1 saw "Session expired")
            var playing = _ownSlot < 12 && view.InRound(_ownSlot) && !view.Out(_ownSlot) && (view.RulesFlags(_ownSlot) & WorldView.SlotDone) == 0;
            if (!playing)
                _lateStreak = 0;
            if (_ownSlot < 12 && timed && playing && view.Phase == WorldView.PhaseRush && _sentTicks.Count > 0)
            {
                _inTicks++;
                if (_applied < view.Tick)
                    _inMissing++;
            }
            if (_ownSlot < 12 && timed && playing && _sentTicks.Contains(view.Tick))
            {
                if (_applied < view.Tick)
                {
                    _lateWindow++;
                    // harden #13: 2 s of our ticks never applied at the maximum lead is lateness (a player far from the
                    // ER validator), not proof of an expired key: log it, no "Session expired" banner (status 5 only)
                    if (++_lateStreak == 60 && _extraLead >= MaxExtraLead)
                        Debug.LogWarning($"[onchain] no input applied for {_lateStreak} ticks at the maximum lead +{_extraLead} (applied_tick {_applied}, tick {view.Tick})");
                }
                else
                {
                    _onTimeWindow++;
                    _lateStreak = 0;
                    _health.OnSentTick(_applied, view.Tick); // an input landed again: the key works
                }
            }
            if (key != _arenaKey && view.Phase != WorldView.PhaseSandbox)
                _arenaKey = key;
        }

        private uint _applied;
        private bool _clockNominal;
        private readonly OnChainReactiveFeed _rxFeed = new OnChainReactiveFeed();
        private bool _resultLogged;
        // P3-K: adaptive extra input lead (client-side delay tuning): +1 tick when our inputs arrive late (the arena's
        // applied_tick for that slot is behind a tick we sent), −1 after LeadHoldSeconds without any late input (floor +1 once late); ≤ MaxExtraLead.
        private readonly HashSet<uint> _sentTicks = new HashSet<uint>();
        private int _lateWindow, _onTimeWindow, _extraLead, _lateStreak, _aheadWindow;
        private double _leadAt, _lastLateAt = -1;
        public int ExtraLead => _extraLead;
        /// <summary>dizzy2: seconds without a late input before the extra lead steps down (was 10).</summary>
        public const double LeadHoldSeconds = 45.0;
        /// <summary>The program accepts stamps ≤ World.tick + 8; a batch ends 2 ticks after its first stamp (T+3+x+2 ≤ +8).</summary>
        /// <summary>The extra lead's cap: the batch's first tick (T + lead + extra) must stay inside the arena's window
        /// with 2 ticks of margin (window 8 → 3, as P3; window 12 → 7).</summary>
        public int MaxExtraLead => Math.Max(0, Cfg.inputWindow - Cfg.inputLead - LeadMargin); // window 13, T+5 → +4
        /// <summary>Input run 2: ticks kept free below the window edge for clock error (was 2: stamps reached the edge).</summary>
        public const int LeadMargin = 4;

        private void AdaptLead(double now)
        {
            if (now - _leadAt < 1.0)
                return;
            _leadAt = now;
#if UNITY_ANDROID
            if (PhoneAdaptLead(now))
                return;
#endif
            if (_aheadWindow > 0)
            {
                // input run 2: batches refused as too far ahead = our clock runs early: step the lead down, never up
                _extraLead = Math.Max(0, _extraLead - 1);
                _lastLateAt = now;
            }
            else if (_lateWindow > 0)
            {
                _lastLateAt = now;
                _extraLead = Math.Min(MaxExtraLead, _extraLead + 1);
            }
            // dizzy2 (2026-11-25, user: "sometimes jump not working"): a late batch is a tick the arena never sees —
            // the predicted jump is undone by the next World. Backing off after 10 s brought the lates (and the lost
            // jumps) straight back every 10 s. Hold the lead 45 s, and once lates were seen never go below +1. The
            // lead costs no input feel (own movement is predicted locally), only a slightly longer replay.
            else if (_extraLead > (_lastLateAt >= 0 ? 1 : 0) && _lastLateAt >= 0 && now - _lastLateAt > LeadHoldSeconds)
            {
                _extraLead--;
                _lastLateAt = now;
            }

            _lateWindow = _onTimeWindow = _aheadWindow = 0;
            if (_sentTicks.Count > 600)
                _sentTicks.Clear();
        }

        private void NewArena(ClientSim cs)
        {
            Debug.Log("[onchain] new arena: resetting the feed and the prediction");
            _feed.Reset();
            _resultLogged = false;
            _mapId = 255;
            _pred?.Dispose();
            _pred = null;
            _pending = 0;
            _hasNewest = false;
            _newestTick = 0;
            _clock.Reset();
            cs?.FeedReset();
        }

        private void AfterWorlds(ClientSim cs, double now)
        {
            // star run: the arena's reactive state (stars taken / dropped, crumble tiles, falling blocks) → the views
            if (_hasNewest)
                _rxFeed.Apply(_newest, 0, _newestTick, cs.Hazards?.Reactive);
            cs.FeedRaceState(in _feed.Race);
            if (_feed.HasRound && (!cs.Round.HasValue || !SameRound(cs.Round.Value, _feed.Round)))
                cs.FeedRound(in _feed.Round);
            // match state: on a phase change, else at 5 Hz (the HUD refreshes at 10 Hz)
            var m = _feed.Match;
            if (m != null && (m.Phase != _lastMatchPhase || Time.unscaledTime - _matchFedAt > 0.2f))
            {
                _lastMatchPhase = m.Phase;
                _matchFedAt = Time.unscaledTime;
                cs.FeedMatch(m);
            }

            if (m != null && m.Champion != 255 && !_resultLogged)
            {
                _resultLogged = true;
                var v = new WorldView(_newest, 0, _newestLen);
                var order = new StringBuilder();
                for (var k = 0; k < v.ResultCount; k++)
                    order.Append(k > 0 ? "," : "").Append(v.ResultOrder(k));
                Debug.Log($"[onchain] RESULT champion {m.Champion} order {order} own slot {_ownSlot} arena {_adapter.Arena} tick {_newestTick}");
            }

            // own prediction: rebase on the newest World
            var view = new WorldView(_newest, 0, _newestLen);
            if (_map == null)
                return;
            // floor run (2026-11-25): a spectator (or a player out of an earlier round) runs a prediction world too, with
            // no own slot, so every Rushling is drawn from rush-core at the present — on the floors (lids, goo platforms,
            // star pads) as they are drawn — instead of a straight line between sparse Worlds 0.2–0.6 s back, which cut
            // through raised floors (user report: bodies sunk into Lid Flip lids, Goo Tower, Star Fountain).
            var predSlot = _ownSlot < 12 && view.Active(_ownSlot) ? _ownSlot : -1;
            if (predSlot >= 0 && FullMatch)
            {
                var d = view.Director;
                if (d.Valid && d.Running && d.Round >= 1 && d.InRoster(_ownSlot) && !d.Alive(_ownSlot))
                    predSlot = -1; // fullchain: eliminated in an earlier round (still active in the World): spectate
            }
            if (predSlot < 0 && !Cfg.predictBots)
            {
                _pred?.Dispose();
                _pred = null;
                return;
            }
            if (_pred != null && _pred.Slot != predSlot)
            {
                _pred.Dispose();
                _pred = null;
            }
            if (_pred == null)
            {
                var bots = 0u;
                for (var s = 0; s < 12; s++)
                    if (view.IsBot(s))
                        bots |= 1u << s;
                _pred = new OnChainPrediction(_core, _map, view.Rate, view.ActiveMask, bots, predSlot, Cfg.smoothingMs, Cfg.snapMeters);
            }

            var present = _pred.HasState ? _pred.Present : (uint)Math.Max(_newestTick, Math.Floor(Target(now)));
            _pred.OnAuthoritative(_newest, 0, _newestLen, _newestTick, present, now, _applied);
        }

        private static bool SameRound(in RoundParams a, in RoundParams b) =>
            a.MapId == b.MapId && a.HazardSeed == b.HazardSeed && a.RoundStartTick == b.RoundStartTick && a.Variant == b.Variant && a.Modifier == b.Modifier;

        /// <summary>The predicted present: chain now + lead + batch − 1 (fractional).</summary>
        private double Target(double now) => _pred != null && _pred.Slot < 0
            ? _clock.ChainNow(now) + 1 // spectator world: no inputs to lead, stay just ahead of the chain
            : _clock.ChainNow(now) + Cfg.inputLead + _extraLead + Cfg.batchTicks - 1;

        /// <summary>
        /// Input run 4 (2026-11-25): ticks stepped (and sent) per frame. Was 8: a tab the browser throttles to ~1 fps
        /// (not in front, a slow phone) covered 8 of every 30 ticks, so the player sent a steady 3 batches/s and the arena
        /// had their input for 30 % of ticks (production match 5QRdHb…, measured from the account). 45 = 1.5 s at 30 Hz.
        /// </summary>
        public const int MaxCatchUpTicks = 45;

        private void AdvanceAndSend(ClientSim cs, double now)
        {
            if (_pred == null || !_pred.HasState || !_clock.HasData)
                return;
            var target = Target(now);
            var whole = (uint)Math.Max(0, Math.Floor(target));
            if (whole > _pred.Present + MaxCatchUpTicks || whole + 8 < _pred.Present)
            {
                // Far off (a stall, a tab in the background): jump; the next World rebases exactly.
                Resyncs++;
                FlushBatch();
                // input run: a browser stall used to skip these ticks with no input at all (the arena then repeated our
                // last command for 1–3 s). Ticks still ahead of the chain get the current command now.
                if (whole > _pred.Present && OwnPlaying)
                {
                    var chainNow = (uint)Math.Max(0, Math.Floor(_clock.ChainNow(now)));
                    var first = Math.Max(_pred.Present + 1, chainNow + 2);
                    if (whole >= first && whole - first < MaxCatchUpTicks)
                    {
                        var fill = new InputCmd();
                        cs?.InputSource?.Sample(ref fill);
                        fill.CamYaw &= 0xFF00;
                        _pred.StepTo(first - 1);
                        for (var t = first; t <= whole; t++)
                        {
                            fill.Tick = t;
                            _pred.SetInput(t, in fill);
                            Queue(t, in fill);
                            _sentTicks.Add(t);
                            ResyncFilled++;
                        }
                        FlushBatch();
                    }
                }
                _pred.StepTo(Math.Max(_pred.Present, whole));
                _frac = 0;
                return;
            }

            var playing = OwnPlaying;
            var steps = 0;
            while (_pred.Present < whole && steps++ < MaxCatchUpTicks)
            {
                var tick = _pred.Present + 1;
                var cmd = new InputCmd { Tick = tick };
                if (playing)
                    cs?.InputSource?.Sample(ref cmd);
                cmd.CamYaw &= 0xFF00; // the program stores cam yaw >> 8 (P2 §10): predict exactly what the arena applies
                _pred.SetInput(tick, in cmd);
                _pred.StepTo(tick);
                if (playing)
                {
                    Queue(tick, in cmd);
                    _sentTicks.Add(tick);
                }
            }

            _frac = _pred.Present < whole ? 0 : Math.Min(1.0, target - whole);
            if (_pred.Present > whole)
                _frac = 1.0; // ahead of the target: hold the newest tick
        }

        private void Queue(uint tick, in InputCmd c)
        {
            if (_pending > 0 && tick != _pendingFirst + (uint)_pending)
                FlushBatch(); // a gap: send what we have
            if (_pending == 0)
                _pendingFirst = tick;
            var o = 6 + _pending * 5;
            _batch[o] = (byte)c.MoveX;
            _batch[o + 1] = (byte)c.MoveY;
            _batch[o + 2] = c.Buttons;
            _batch[o + 3] = (byte)c.CamYaw;
            _batch[o + 4] = (byte)(c.CamYaw >> 8);
            _pending++;
            if (_pending >= Math.Max(1, Cfg.batchTicks))
                FlushBatch();
        }

        private void FlushBatch()
        {
            if (_pending == 0 || _ownSlot >= 12)
            {
                _pending = 0;
                return;
            }

            _batch[0] = (byte)_ownSlot;
            BitConverter.GetBytes(_pendingFirst).CopyTo(_batch, 1);
            _batch[5] = (byte)_pending;
            var len = 6 + _pending * 5;
            Track(_tx.SendInputs(_batch, len), _pendingFirst, _batch, len);
            Batches++;
            _pending = 0;
        }

        // ------------------------------------------------------------------ input run: delivery

        /// <summary>A sent batch, kept until its confirmation (resent if the arena refused it as out of window).</summary>
        private struct SentBatch
        {
            public uint Start;
            public byte[] Bytes;
            public int Len;
            public double HeldAt;
#if UNITY_ANDROID
            public int Resends; // A11 N2: how often this batch was already resent
#endif
        }

        private readonly Dictionary<uint, SentBatch> _inflight = new Dictionary<uint, SentBatch>();
        private readonly List<SentBatch> _held = new List<SentBatch>();
        public long BatchesResent, BatchesDroppedLate, ResyncFilled, RejectedAhead, RejectedBehind;

        private void Track(uint txid, uint start, byte[] batch, int len)
        {
            if (_inflight.Count > 256)
                _inflight.Clear(); // confirmations stopped coming (transport trouble): do not grow forever
            var copy = new byte[len];
            Buffer.BlockCopy(batch, 0, copy, 0, len);
            _inflight[txid] = new SentBatch { Start = start, Bytes = copy, Len = len };
#if UNITY_ANDROID
            _phoneLastTxId = txid;
#endif
        }

        /// <summary>
        /// Status 2 = out of window: the batch started beyond the arena's tick + window when it landed (a chain
        /// micro-stall while our clock ran on). Its ticks are usually still ahead of the chain: hold it and resend it
        /// once it fits (<see cref="ResendHeld"/>). Repeated refusals at a stamp the client thought fit mean the
        /// arena's window is narrower than ours (not widened): fall back to window 8 / T+3.
        /// </summary>
        private void OnBatchConfirm(in InputConfirm c, double now)
        {
            if (!_inflight.TryGetValue(c.TxId, out var b))
                return;
            _inflight.Remove(c.TxId);
#if UNITY_ANDROID
            if (c.Status == 1 || c.Status == 2 || c.Status == 3 || c.Status == 5)
            {
                if (b.Resends > 0)
                    PhoneResendRejects++;
                else
                    PhoneFirstRejects++;
            }
#endif
            if (c.Status != 2)
                return;
            // input run 2: judge ahead / behind against our chain clock (the newest World we saw lags the arena by its
            // delivery delay, so holding against it resent batches that were already too old: refused twice)
            var chainNow = _clock.ChainNow(now);
            if (b.Start > chainNow + 2)
            {
                RejectedAhead++;
                _aheadWindow++;
                b.HeldAt = now;
#if UNITY_ANDROID
                if (ChainConfig.PhoneInputFixes)
                {
                    // A11 N2: a batch is resent at most MaxResends times, then dropped (the arena already repeated
                    // our last command for those ticks): the refuse → hold → resend loop ends
                    if (b.Resends >= FallRushPhoneMaxResends)
                    {
                        BatchesDroppedLate++;
                        PhoneResendsDropped++;
                        return;
                    }
                    // A11 N3: an ahead refusal (reported by the relay) only counts toward a clock restart; the clock
                    // grants one only when the phone's own chain read agrees it runs ahead (OnChainClock.PhoneAheadRefusal)
                    var own = ChainConfig.PhoneChainTick?.Invoke(_tx);
                    _clock.PhoneAheadRefusal(now, own?.tick ?? double.NaN, own?.age ?? 0);
                }
#endif
                _held.Add(b);
            }
            else
            {
                RejectedBehind++;
                BatchesDroppedLate++;
            }
        }

#if UNITY_ANDROID
        // ---------- A11 N1 / N2 / N4: the phone's input rules (Mobile/Net/PhoneInputPolicy.cs documents them) ----------
        private const int FallRushPhoneMaxResends = 1; // = PhoneInputPolicy.MaxResends (the Mobile assembly is not referenced here)
        private uint _phoneLastTxId;
        private bool _phoneWindowRead;
        private int _phoneWantExtra;
        private readonly long[] _phoneStatus = new long[6];
        private long _phoneStatusOther;
        /// <summary>A11 N4: refusals split by first send vs resend, and batches dropped by the resend cap.</summary>
        public long PhoneFirstRejects, PhoneResendRejects, PhoneResendsDropped;

        /// <summary>A11 N1: on the phone the window is the arena's, read from its World account; until then the
        /// program default 8 (a launch arg -fallrushOnchainWindow in a development build keeps its value).</summary>
        private void PhoneInputStart()
        {
            if (!ChainConfig.PhoneInputFixes)
                return; // the A/B's "as is" arm: the web's rules (window 13 / T+5 assumed)
            _clock.PhoneSnapSeconds = 3.0; // A11 N3 (= PhoneInputPolicy.SnapSeconds)
            if (Cfg.target == "emu" || Cfg.windowSet)
                return;
            _phoneWantExtra = _extraLead; // the session's starting extra lead (+2), restored once the window is known
            PhoneSetWindow(8);
            Debug.Log($"[onchain] phone input: window 8 / lead T+{Cfg.inputLead} until the arena's input_lead is read");
        }

        private void PhoneInputWindowTick()
        {
            if (Cfg.target == "emu" || Cfg.windowSet || ChainConfig.PhoneInputWindow == null)
                return;
            var w = ChainConfig.PhoneInputWindow(_tx);
            if (w == null || (_phoneWindowRead && w.Value == Cfg.inputWindow))
                return;
            var was = Cfg.inputWindow;
            _phoneWindowRead = true;
            PhoneSetWindow(w.Value);
            if (_phoneWantExtra > 0)
            {
                _extraLead = Math.Min(Math.Max(_extraLead, _phoneWantExtra), PhoneMaxExtraLead);
                _phoneWantExtra = 0;
            }
            if (was != Cfg.inputWindow)
                Debug.Log($"[onchain] phone input: the arena's window is {Cfg.inputWindow} (was {was}): lead T+{Cfg.inputLead}, extra ≤ +{PhoneMaxExtraLead}");
        }

        private void PhoneSetWindow(int w)
        {
            Cfg.inputWindow = Math.Max(8, Math.Min(13, w));
            if (!Cfg.leadSet)
                Cfg.inputLead = Math.Min(5, Math.Max(1, Cfg.inputWindow - LeadMargin)); // = PhoneInputPolicy.LeadFor
            _extraLead = Math.Min(_extraLead, PhoneMaxExtraLead);
        }

        // ---------- rubber-band fix (2026-11-29, user: "the player goes forward and gets back, like teleporting") ----------
        // The phone's input path is phone → relay (VPS) → rollup, and its clock counts from the freshest World it saw
        // (credited ≤ 60 ms of delay). A batch's first tick leaves lead + extra ticks ahead of that clock, so with the
        // web's cap (window − lead − LeadMargin = +4: 9 ticks = 300 ms) any round trip (World delay + input delay) over
        // ~300 ms lands the batch after its ticks ran: the arena repeats the last command, the next World undoes the
        // predicted step, and the Rushling snaps back. A phone on mobile data is often past 300 ms. The arena's real
        // limit is start ≤ its tick + window at LANDING, so a slow link can lead by window + the link's own delay. The
        // phone may therefore lead PhoneLateHeadroom ticks further; ahead refusals (status 2) still step it down.
        private const int FallRushPhoneLateHeadroom = 7; // = PhoneInputPolicy.LateHeadroom

        private bool PhoneLeadFixActive => ChainConfig.PhoneInputFixes && Cfg.target != "emu" && !Cfg.windowSet;

        /// <summary>The phone's extra-lead cap: the web's plus <see cref="FallRushPhoneLateHeadroom"/> (window 13, T+5 → +11).</summary>
        public int PhoneMaxExtraLead => MaxExtraLead + (PhoneLeadFixActive ? FallRushPhoneLateHeadroom : 0);

        /// <summary>
        /// One second of the phone's lead control (pure): an ahead refusal steps down 1; late inputs step up 1, or 2 when
        /// at least a quarter of the sampled ticks were late (a slow link reached the right lead in ~4 s, not ~9 s of
        /// snapping back); never above <paramref name="cap"/>.
        /// </summary>
        public static int PhoneNextExtraLead(int extra, int cap, int late, int onTime, int ahead)
        {
            if (ahead > 0)
                return Math.Max(0, extra - 1);
            if (late > 0)
                return Math.Min(cap, extra + (late * 4 >= late + onTime ? 2 : 1));
            return extra;
        }

        /// <summary>AdaptLead on the phone (the web's rule with the phone's cap and ramp). False = the web's rule runs.</summary>
        private bool PhoneAdaptLead(double now)
        {
            if (!PhoneLeadFixActive)
                return false;
            if (_aheadWindow > 0 || _lateWindow > 0)
            {
                var was = _extraLead;
                _extraLead = PhoneNextExtraLead(_extraLead, PhoneMaxExtraLead, _lateWindow, _onTimeWindow, _aheadWindow);
                _lastLateAt = now;
                if (_extraLead != was)
                    Debug.Log($"[onchain] phone lead +{was} → +{_extraLead} (late {_lateWindow} on time {_onTimeWindow} ahead {_aheadWindow}, cap +{PhoneMaxExtraLead})");
            }
            else if (_extraLead > (_lastLateAt >= 0 ? 1 : 0) && _lastLateAt >= 0 && now - _lastLateAt > LeadHoldSeconds)
            {
                _extraLead--;
                _lastLateAt = now;
            }

            _lateWindow = _onTimeWindow = _aheadWindow = 0;
            if (_sentTicks.Count > 600)
                _sentTicks.Clear();
            return true;
        }

        private void PhoneCountStatus(byte status)
        {
            if (status < _phoneStatus.Length)
                _phoneStatus[status]++;
            else
                _phoneStatusOther++;
        }

#endif
        /// <summary>Resends held batches that fit the window now; drops those the chain has passed or older than 3 s.</summary>
        private void ResendHeld()
        {
            if (_held.Count == 0 || !_hasNewest)
                return;
            var now = ClientSim.Now;
            var chainNow = _clock.ChainNow(now);
            for (var i = _held.Count - 1; i >= 0; i--)
            {
                var b = _held[i];
                if (b.Start < chainNow + 2 || now - b.HeldAt > 2.0)
                {
                    BatchesDroppedLate++; // would land after its tick: the arena already repeated our last command
                    _held.RemoveAt(i);
                    continue;
                }
                if (b.Start > chainNow + Math.Max(1, Cfg.inputWindow - LeadMargin))
                    continue; // still beyond the window: the chain has not caught up yet
                _held.RemoveAt(i);
                Track(_tx.SendInputs(b.Bytes, b.Len), b.Start, b.Bytes, b.Len);
                BatchesResent++;
#if UNITY_ANDROID
                if (_inflight.TryGetValue(_phoneLastTxId, out var rb))
                {
                    rb.Resends = b.Resends + 1;
                    _inflight[_phoneLastTxId] = rb;
                }
#endif
            }
        }

        // input health: did our input reach the arena for the ticks of the Worlds we see (playing, intro → RUSH)?
        private long _inTicks, _inMissing, _inTicksMark, _inMissingMark;
        private double _inLogAt;

        /// <summary>Share of our sampled ticks whose input the arena applied (%), whole session.</summary>
        public float InputsAppliedPct => _inTicks > 0 ? 100f * (_inTicks - _inMissing) / _inTicks : 100f;

        private void InputHealthLog(double now)
        {
            if (now - _inLogAt < 10.0)
                return;
            _inLogAt = now;
            var n = _inTicks - _inTicksMark;
            var miss = _inMissing - _inMissingMark;
            _inTicksMark = _inTicks;
            _inMissingMark = _inMissing;
            if (n <= 0)
                return;
#if UNITY_ANDROID
            Debug.Log($"[onchain] phone input: window {Cfg.inputWindow} ({(_phoneWindowRead ? "read from the arena" : Cfg.windowSet ? "set by launch arg" : "not read yet")}) status ok {_phoneStatus[0]} late {_phoneStatus[1]} window {_phoneStatus[2]} slot {_phoneStatus[3]} status4 {_phoneStatus[4]} session {_phoneStatus[5]} other {_phoneStatusOther} · first-send rejects {PhoneFirstRejects} resend rejects {PhoneResendRejects} resend cap drops {PhoneResendsDropped} · clock refusals {_clock.PhoneAheadRefusals} resyncs {_clock.PhoneResyncs} (relay-only refusals ignored {_clock.PhoneRefusalsUnconfirmed}) · {ChainConfig.PhoneTxStats?.Invoke(_tx)} · fixes {(ChainConfig.PhoneInputFixes ? "on" : "off")}");
#endif
            Debug.Log($"[onchain] inputs applied {100f * (n - miss) / n:F0}% last 10 s ({miss}/{n} missing; session {InputsAppliedPct:F0}%) lead T+{Cfg.inputLead}+{_extraLead} window {Cfg.inputWindow} rejected {BatchesRejected} (ahead {RejectedAhead} behind {RejectedBehind}) resent {BatchesResent} droppedLate {BatchesDroppedLate} resyncs {Resyncs} filled {ResyncFilled} upd/s {UpdatesPerSec:F1}");
        }

        private void Stats(double now)
        {
            if (now - _statsAt < 1.0)
                return;
            var span = (float)(now - _statsAt);
            _statsAt = now;
            UpdatesPerSec = (Updates - _updatesMark) / span;
            BatchesPerSec = (Batches - _batchesMark) / span;
            _updatesMark = Updates;
            _batchesMark = Batches;
            var n = Math.Min(_confirmN, _confirmMs.Length);
            if (n > 0)
            {
                var a = new float[n];
                Array.Copy(_confirmMs, a, n);
                Array.Sort(a);
                ConfirmP50 = a[n / 2];
                ConfirmP95 = a[Math.Min(n - 1, (int)(n * 0.95f))];
            }
        }

        /// <summary>One line for logs / measurement scripts.</summary>
        public string StatsLine(double now)
        {
            var p = _pred;
            return $"[onchain] tick {_newestTick} upd/s {UpdatesPerSec:F1} batches/s {BatchesPerSec:F1} corr/5s {(p != null ? p.CorrectionsSince(now, 5) : 0)} corr {(p?.Corrections ?? 0)} match {(p?.Matches ?? 0)} late {(p?.LateInputs ?? 0)} replay {(p?.LastReplay ?? 0)}/{(p?.MaxReplay ?? 0)} rtt {_tx.RttMs:F0} confirm p50 {ConfirmP50:F0} p95 {ConfirmP95:F0} gaps {_tx.Gaps} polls {_tx.Polls} resync {Resyncs} lag {Lagged} rejected {BatchesRejected} unconfirmed {BatchesUnconfirmed} lead +{_extraLead} applied {InputsAppliedPct:F0}% window {Cfg.inputWindow} resent {BatchesResent} filled {ResyncFilled} {RemoteStats()}";
        }

        /// <summary>Smooth run: how the other players are drawn (playtest measurement).</summary>
        public string RemoteStats()
        {
            var r = ClientSim.Instance != null ? ClientSim.Instance.Remote : null;
            var p = _pred;
            if (r == null)
                return "remote -";
            return $"remote {r.Tuning.Name} delay {r.Delay * 1000f:F0} late95 {r.LatenessP95Ms:F0} extrap {r.ExtrapolatedFrames} frozen {r.FrozenFrames} lagEv {r.LagEvents} blends {r.Blends} bsnaps {r.BlendSnaps} predicted {RemotePredicted} slotCorr {(p?.SlotCorrections ?? 0)} slotSnaps {(p?.SlotSnaps ?? 0)}";
        }

        private readonly StringBuilder _sb = new StringBuilder(512);

        private void OnGUI()
        {
            var now = ClientSim.Now;
            if (_hasNewest && _clock.Lagging(now) && (_panel || FallRush.Client.DevMenu.Enabled)) // P7-UX2: the raw IMGUI label is a dev aid only
            {
                GUI.color = new Color(1f, 0.75f, 0.2f);
                GUI.Label(new Rect(Screen.width * 0.5f - 60, 70, 200, 24), "! LAGGING");
                GUI.color = Color.white;
            }

            // P7-UX: the raw status line is a dev / F3 aid only (players saw it as a caption under the HUD)
            if (!_hasNewest && (_panel || FallRush.Client.DevMenu.Enabled))
                GUI.Label(new Rect(16, Screen.height - 80, 900, 24), $"On-chain (preview): {_status}");
            if (SessionExpired)
            {
                GUI.color = new Color(1f, 0.75f, 0.2f);
                GUI.Label(new Rect(Screen.width * 0.5f - 220, 96, 440, 24), "Session expired: rejoin (your inputs are no longer accepted)");
                GUI.color = Color.white;
            }
            if (!_panel)
                return;
            var p = _pred;
            _sb.Clear();
            _sb.Append("<b>ON-CHAIN TICK HEALTH (F3)</b>  ").Append(Cfg.target).Append(" via ").Append(_tx.Name).Append('\n');
            _sb.Append("arena ").Append(_adapter.Arena).Append("  slot ").Append(_ownSlot < 12 ? _ownSlot.ToString() : "spectator").Append("  world tick ").Append(_newestTick)
                .Append("  age ").Append(_clock.AgeMs(now).ToString("F0")).Append(" ms").Append(_clock.Lagging(now) ? "  ! LAGGING" : "").Append('\n');
            _sb.Append("updates/s ").Append(UpdatesPerSec.ToString("F1")).Append("  input batches/s ").Append(BatchesPerSec.ToString("F1"))
                .Append("  gaps ").Append(_tx.Gaps).Append("  polls ").Append(_tx.Polls).Append("  reconnects ").Append(_tx.Reconnects).Append('\n');
            _sb.Append("RTT ").Append(float.IsNaN(_tx.RttMs) ? "-" : _tx.RttMs.ToString("F0")).Append(" ms  confirm p50 ").Append(ConfirmP50.ToString("F0")).Append(" / p95 ")
                .Append(ConfirmP95.ToString("F0")).Append(" ms  rejected ").Append(BatchesRejected).Append('\n');
            if (p != null)
            {
                _sb.Append("corrections/5s ").Append(p.CorrectionsSince(now, 5)).Append("  total ").Append(p.Corrections).Append("  match ").Append(p.Matches)
                    .Append("  late inputs ").Append(p.LateInputs).Append("  last ").Append((p.LastCorrectionM * 100f).ToString("F1")).Append(" cm  max ")
                    .Append((p.MaxCorrectionM * 100f).ToString("F1")).Append(" cm\n");
                _sb.Append("present ").Append(p.Present).Append(" (+").Append((long)p.Present - _newestTick).Append(")  replay ").Append(p.LastReplay).Append(" / max ")
                    .Append(p.MaxReplay).Append("  smoothing ").Append((p.RenderOffset.magnitude * 100f).ToString("F1")).Append(" cm  snaps ").Append(p.Snaps)
                    .Append("  resyncs ").Append(Resyncs).Append('\n');
            }

            var w = new WorldView(_newest, 0, _newestLen);
            _sb.Append("core 0x").Append(_core.Version.ToString("x")).Append("  World hash ").Append(_hasNewest ? Fnv(_newest, _newestLen).ToString("x16") : "-")
                .Append("  phase ").Append(_hasNewest ? w.Phase.ToString() : "-").Append("  lead T+").Append(Cfg.inputLead).Append(" +").Append(_extraLead).Append(" × ").Append(Cfg.batchTicks).Append('\n');
            _sb.Append("inputs applied ").Append(InputsAppliedPct.ToString("F0")).Append("%  window ").Append(Cfg.inputWindow).Append("  resent ").Append(BatchesResent)
                .Append("  dropped late ").Append(BatchesDroppedLate).Append("  resync filled ").Append(ResyncFilled).Append('\n');
            _sb.Append(RemoteStats()).Append('\n');
            GUI.Box(new Rect(Screen.width - 620, 120, 610, 188), GUIContent.none);
            GUI.Label(new Rect(Screen.width - 612, 124, 600, 183), _sb.ToString());
        }

        /// <summary>FNV-1a 64 over the canonical World bytes (= <c>rc_hash</c>).</summary>
        public static ulong Fnv(byte[] b, int len)
        {
            var h = 0xcbf29ce484222325UL;
            for (var i = 0; i < len; i++)
            {
                h ^= b[i];
                h *= 0x100000001b3UL;
            }

            return h;
        }
    }
}
