using System;
using System.Runtime.InteropServices;
using FallRush.Arena.Views;
using NUnit.Framework;
using UnityEngine;

namespace FallRush.Arena.PlayTests
{
    /// <summary>
    /// D3: the live 3D crash (A6-spectator §7b). <c>Graphics.RenderMeshInstanced&lt;T&gt;</c> builds its instance layout
    /// with <c>Marshal.OffsetOf(T, name)</c> for <c>objectToWorld</c>, <c>prevObjectToWorld</c> and
    /// <c>renderingLayerMask</c>, catching the ArgumentException of a missing field. The spectator's WebGL player has
    /// exception support None, where a throw is fatal even when it is caught: the Final's lid grid (T = Matrix4x4) halted the
    /// instance the first time it drew. Every instanced draw in the spectator must use a T on which no lookup throws.
    /// (Batch: <c>-runTests -testPlatform EditMode -testFilter ArenaInstancingTests</c>.)
    /// </summary>
    public sealed class ArenaInstancingTests
    {
        private static readonly string[] LayoutFields = { "objectToWorld", "prevObjectToWorld", "renderingLayerMask" };

        [Test]
        public void LidInstanceType_HasEveryFieldUnitysInstanceLayoutLooksUp()
        {
            var t = ArenaLidGridView.InstanceType;
            Assert.AreNotEqual(typeof(Matrix4x4), t, "a bare Matrix4x4 makes the layout throw (fatal in the WebGL player)");
            foreach (var f in LayoutFields)
                Assert.DoesNotThrow(() => Marshal.OffsetOf(t, f), f);
            Assert.AreEqual(typeof(Matrix4x4), t.GetField("objectToWorld").FieldType);
            Assert.AreEqual(typeof(Matrix4x4), t.GetField("prevObjectToWorld").FieldType);
            Assert.AreEqual(typeof(uint), t.GetField("renderingLayerMask").FieldType);
        }

        /// <summary>The root cause, pinned: with Matrix4x4 (the pre-fix element type) the layout's lookups throw.</summary>
        [Test]
        public void Matrix4x4_AsInstanceType_ThrowsInTheLayoutLookups()
        {
            Assert.Throws<ArgumentException>(() => Marshal.OffsetOf(typeof(Matrix4x4), "prevObjectToWorld"));
            Assert.Throws<ArgumentException>(() => Marshal.OffsetOf(typeof(Matrix4x4), "renderingLayerMask"));
        }
    }
}
