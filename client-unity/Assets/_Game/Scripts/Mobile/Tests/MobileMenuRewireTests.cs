using System;
using FallRush.Mobile;
using NUnit.Framework;
using UnityEngine;
using UnityEngine.UI;

namespace FallRush.Tests.Mobile
{
    /// <summary>
    /// A11 M1 (device check "classic CREATE / JOIN hidden"): the menu builds its hub (PLAY, Watch, the mode cards) in
    /// Start and keeps it inactive until the player taps TAP TO PLAY. The rewire runs only for a few seconds after a scene
    /// load, so it must see the inactive hub's buttons, or PLAY keeps the classic off-chain handler.
    /// </summary>
    public sealed class MobileMenuRewireTests
    {
        [Test]
        public void MenuButtonsIncludeTheInactiveHub()
        {
            var hub = new GameObject("Hub");
            var play = new GameObject("PLAY", typeof(RectTransform), typeof(Button));
            play.transform.SetParent(hub.transform, false);
            hub.SetActive(false); // as MenuScreen.Show(Page.Title) leaves it
            try
            {
                var found = Array.IndexOf(MobileDeepLinks.MenuButtons(), play.GetComponent<Button>()) >= 0;
                Assert.IsTrue(found, "the hub's PLAY button is inactive at boot and must still be rewired");
            }
            finally
            {
                UnityEngine.Object.DestroyImmediate(hub);
            }
        }
    }
}
