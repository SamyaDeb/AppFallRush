using System.Collections;
using System.Threading.Tasks;
using FallRush.Mobile.Chain;
using FallRush.Mobile.Net;
using FallRush.OnChain;
using UnityEngine;

namespace FallRush.Mobile
{
    /// <summary>M3 scripted test (development builds only, S2): <c>-fallrushCrowdTest</c>. Once an on-chain match is
    /// running, the phone sets up betting (one approval: the dev wallet on the local stack), takes the faucet, bets 1 RUSH
    /// on Champion and on Final winner (slot of the first open outcome), then buys a Wind Gust in the Final's rush. Every
    /// step logs <c>[mcrowd] test …</c> (scripts read them).</summary>
    public sealed class MobileCrowdTest : MonoBehaviour
    {
        public const string Arg = "-fallrushCrowdTest";

#if UNITY_ANDROID && DEVELOPMENT_BUILD
        [RuntimeInitializeOnLoadMethod(RuntimeInitializeLoadType.AfterSceneLoad)]
        private static void Hook()
        {
            if (!MobileDebug.Has(Arg))
                return;
            var go = new GameObject("MobileCrowdTest");
            DontDestroyOnLoad(go);
            go.AddComponent<MobileCrowdTest>().StartCoroutine(go.GetComponent<MobileCrowdTest>().Run());
        }
#endif

        private static IEnumerator Await(Task t)
        {
            yield return new WaitUntil(() => t.IsCompleted);
        }

        private IEnumerator Run()
        {
            yield return new WaitUntil(() => OnChainSession.Instance != null);
            yield return new WaitForSecondsRealtime(20f); // the play session (and its token) first
            var open = PhoneCrowd.Open();
            yield return Await(open);
            if (open.Result.error != null)
            {
                Debug.Log("[mcrowd] test open FAIL " + open.Result.error);
                yield break;
            }
            var c = open.Result.crowd;
            var ready = c.EnsureReady();
            yield return Await(ready);
            Debug.Log("[mcrowd] test setup " + (ready.Result == null ? "OK" : "FAIL " + ready.Result));
            if (ready.Result != null)
                yield break;
            var f = c.Faucet();
            yield return Await(f);
            var bal = c.Balance();
            yield return Await(bal);
            Debug.Log($"[mcrowd] test faucet {(f.Result == null ? "OK" : "FAIL " + f.Result)} balance {bal.Result}");
            for (var k = 0; k <= 1; k++)
            {
                var placed = false;
                for (var tries = 0; tries < 120 && !placed; tries++)
                {
                    var m = c.Market(k);
                    yield return Await(m);
                    var cur = c.MatchAccount();
                    yield return Await(cur);
                    if (PhoneCrowd.MarketOpenFor(m.Result, cur.Result))
                    {
                        for (var s = 0; s < 12 && !placed; s++)
                        {
                            var ma = c.MatchAccount();
                            yield return Await(ma);
                            var b = c.PlaceBet(k, s, PhoneEcon.OneRush, ma.Result);
                            yield return Await(b);
                            if (b.Result == null)
                            {
                                var after = c.Market(k);
                                yield return Await(after);
                                Debug.Log($"[mcrowd] test bet m{k} slot {s} OK pool {after.Result?.Pool} stake {after.Result?.Stake[s]}");
                                placed = true;
                            }
                        }
                    }
                    if (!placed)
                        yield return new WaitForSecondsRealtime(2f);
                }
                if (!placed)
                    Debug.Log($"[mcrowd] test bet m{k} FAIL never open with a live outcome");
            }

            for (var tries = 0; tries < 300; tries++)
            {
                var rp = c.RoundPhase();
                yield return Await(rp);
                if (PhoneCrowd.DropsOnSale(rp.Result.round, rp.Result.phase))
                {
                    yield return new WaitForSecondsRealtime(3f);
                    var d = c.BuyDrop(3);
                    yield return Await(d);
                    var q = c.Drops();
                    yield return Await(q);
                    Debug.Log($"[mcrowd] test drop {(d.Result == null ? "OK" : "FAIL " + d.Result)} queue count {q.Result?.Count}");
                    yield break;
                }
                yield return new WaitForSecondsRealtime(1f);
            }
            Debug.Log("[mcrowd] test drop FAIL the Final's rush never came");
        }
    }
}
