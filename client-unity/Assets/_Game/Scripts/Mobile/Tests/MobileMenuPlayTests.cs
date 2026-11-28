using FallRush.Client;
using FallRush.Mobile;
using NUnit.Framework;
using UnityEngine;
using UnityEngine.UI;

namespace FallRush.Tests.Mobile
{
    /// <summary>A11 M1 review (fin/g-mobile): on Android the rewired PLAY never falls back to the menu's off-chain
    /// handler, and the classic CREATE / JOIN cards are hidden whether or not a PLAY label was matched.</summary>
    public sealed class MobileMenuPlayTests
    {
        [TestCase("CREATE")]
        [TestCase("JOIN")]
        [TestCase("")]
        [TestCase(null)]
        public void OnlyPlayStartsAndNothingFallsBackOffChain(string label) =>
            Assert.AreEqual(MobilePlay.PlayRoute.Refused, MobilePlay.Route(label));

        [Test]
        public void PlayStartsTheOnChainMatch() => Assert.AreEqual(MobilePlay.PlayRoute.OnChain, MobilePlay.Route("PLAY"));

        /// <summary>Stands in for MenuScreen: HideClassicRooms reads the private <c>_modeCards</c> by reflection.</summary>
        private sealed class FakeMenu : MonoBehaviour
        {
#pragma warning disable 414
            private UiKit.Card[] _modeCards;
#pragma warning restore 414
            public void Set(UiKit.Card[] c) => _modeCards = c;
        }

        [Test]
        public void ClassicRoomsHiddenWithoutAPlayLabel()
        {
            var root = new GameObject("Menu");
            try
            {
                var cards = new UiKit.Card[3];
                var slots = new GameObject[3];
                for (var i = 0; i < 3; i++)
                {
                    slots[i] = new GameObject("Slot" + i, typeof(RectTransform));
                    slots[i].transform.SetParent(root.transform, false);
                    var card = new GameObject("Card" + i, typeof(RectTransform));
                    card.transform.SetParent(slots[i].transform, false);
                    cards[i] = new UiKit.Card { Root = (RectTransform)card.transform };
                }

                var menu = root.AddComponent<FakeMenu>();
                menu.Set(cards);
                // the PLAY label is "CREATE" right now (the player picked a mode): no PLAY match in this pass
                var b = new GameObject("Play", typeof(RectTransform), typeof(Button));
                b.transform.SetParent(root.transform, false);

                Assert.AreEqual(2, MobileDeepLinks.Rewire(menu, new[] { b.GetComponent<Button>() }));
                Assert.IsTrue(slots[0].activeSelf, "QUICK MATCH stays");
                Assert.IsFalse(slots[1].activeSelf, "CREATE ROOM hidden");
                Assert.IsFalse(slots[2].activeSelf, "JOIN ROOM hidden");
            }
            finally
            {
                Object.DestroyImmediate(root);
            }
        }
    }
}
