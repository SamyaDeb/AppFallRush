#!/usr/bin/env bash
# Compiles the Arena spectator core (client-unity/Assets/_Game/Scripts/Arena/Core) and its EditMode tests outside Unity
# with the Roslyn compiler + .NET runtime bundled in the Unity install, and runs every [Test] with TestRunner.cs.
#   tools/arena-frames/cs/run-tests.sh [name-filter]
# Env: UNITY_RES (Unity.app/Contents/Resources), OUT (build dir; default $TMPDIR/arena-cs-build).
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../../.." && pwd)"
ARENA="$ROOT/client-unity/Assets/_Game/Scripts/Arena"
U="${UNITY_RES:-/Applications/Unity/Hub/Editor/6000.3.28f1/Unity.app/Contents/Resources}"
D="$U/Scripting/NetCoreRuntime"
R="$(ls -d "$D"/shared/Microsoft.NETCore.App/6.* | sort | tail -1)"
RV="$(basename "$R")"
NU="$U/PackageManager/BuiltInPackages/com.unity.ext.nunit/net40/unity-custom/nunit.framework.dll"
CSC="$U/Scripting/DotNetSdkRoslyn/csc.dll"
OUT="${OUT:-${TMPDIR:-/tmp}/arena-cs-build}"
mkdir -p "$OUT"

REFS=()
for a in System.Private.CoreLib System.Runtime System.Console System.Linq System.Collections System.Runtime.Extensions \
         System.Text.Encoding.Extensions System.Private.Uri System.Diagnostics.Process System.IO.FileSystem System.Threading netstandard mscorlib; do
  [ -f "$R/$a.dll" ] && REFS+=("-r:$R/$a.dll")
done

CORE=()
while IFS= read -r f; do CORE+=("$f"); done < <(find "$ARENA/Core" -name '*.cs' | sort)
TESTS=()
while IFS= read -r f; do TESTS+=("$f"); done < <(find "$ARENA/Tests/Editor" -name '*.cs' | sort)

echo "== core alone (no engine refs, warnings as errors)"
"$D/dotnet" "$CSC" -nologo -langversion:9 -nostdlib -warnaserror+ -nullable:disable -target:library "${REFS[@]}" -out:"$OUT/FallRush.Arena.Core.dll" "${CORE[@]}"
echo "   ok: $OUT/FallRush.Arena.Core.dll"

echo "== core + tests + runner"
"$D/dotnet" "$CSC" -nologo -langversion:9 -nostdlib -nowarn:1701,1702 "${REFS[@]}" -r:"$NU" -out:"$OUT/t.dll" "${CORE[@]}" "${TESTS[@]}" "$HERE/TestRunner.cs"
cp "$NU" "$OUT/"
printf '{"runtimeOptions":{"tfm":"net6.0","framework":{"name":"Microsoft.NETCore.App","version":"%s"}}}\n' "$RV" > "$OUT/t.runtimeconfig.json"

echo "== run"
cd "$ROOT"
ARENA_REPO_ROOT="$ROOT" "$D/dotnet" "$OUT/t.dll" "$@"
