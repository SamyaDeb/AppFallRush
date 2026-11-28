#!/usr/bin/env bash
# m0-android-webgl-identity.sh (A11 B3): proof that the mobile track leaves the WebGL build (and the Mac player)
# unchanged. Compares HEAD with its MERGE-BASE on the base branch (not the base tip) over everything WebGL compiles or
# ships from client-unity/:
#   1. shared C# (Assets/**/*.cs outside Scripts/Mobile/**): with the Android-only blocks removed
#      (#if UNITY_ANDROID / UNITY_ANDROID || UNITY_EDITOR / UNITY_ANDROID && !UNITY_EDITOR / UNITY_ANDROID && DEVELOPMENT_BUILD,
#      no #else allowed), every edited file equals the merge-base byte for byte; a new shared file compiles to nothing;
#   2. the Mobile assemblies (asmdef includePlatforms = Android + Editor, or Editor only) and Assets/Plugins/Android/**:
#      Android-only by construction (checked);
#   3. any other Assets/** change (scenes, prefabs, materials, ...): DIFF;
#   4. ProjectSettings/**: the WebGL projection (per-platform `Android:` entries, Android build-target blocks and the
#      mobile-only orientation / Android template keys removed) equals the merge-base; any other file there: DIFF;
#   5. Packages/** (manifest + lock): no diff at all;
#   6. Assets/StreamingAssets/**: no tracked diff AND no staged leftover on disk (mobile-chain/, m0vectors/) that a WebGL
#      build would ship (B4).
# Refuses a dirty tree (ALLOW_DIRTY=1 stamps the proof "+dirty" and it does not count). Writes docs/proof/a11/webgl-identity.txt.
#   bash scripts/m0-android-webgl-identity.sh [base]   (default base: arena)   exit 0 = identical
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
BASE="${1:-arena}"
OUT="$ROOT/docs/proof/a11/webgl-identity.txt"
cd "$ROOT"
mkdir -p "$(dirname "$OUT")"
python3 - "$BASE" "$OUT" "${ALLOW_DIRTY:-0}" <<'PY'
import difflib, json, os, re, subprocess, sys
base, out, allow_dirty = sys.argv[1], sys.argv[2], sys.argv[3] == "1"
GUARDS = {"#if UNITY_ANDROID", "#if UNITY_ANDROID || UNITY_EDITOR", "#if UNITY_ANDROID && !UNITY_EDITOR",
          "#if UNITY_ANDROID && DEVELOPMENT_BUILD"}
CU = "client-unity/"

def git(*a):
    return subprocess.run(["git", *a], capture_output=True, text=True, check=True).stdout

def strip(src):
    """Drop the Android-guarded blocks (nesting-aware). A guarded block may have one #else: its branch is what WebGL
    compiles, so it is kept (A11 G4: MenuScreen's M5 NRE fix). #elif in a guarded block is not allowed."""
    keep, depth, skip_at, else_at = [], 0, None, None
    for ln in src.split("\n"):
        t = ln.strip()
        if t.startswith("#if"):
            depth += 1
            if skip_at is None and else_at is None and t in GUARDS:
                skip_at = depth
                continue
        elif t.startswith("#elif"):
            if skip_at == depth or else_at == depth:
                raise SystemExit("guarded block with #elif: not allowed")
        elif t.startswith("#else"):
            if skip_at == depth:
                skip_at, else_at = None, depth
                continue
            if else_at == depth:
                raise SystemExit("guarded block with a second #else")
        elif t.startswith("#endif"):
            if skip_at == depth or else_at == depth:
                skip_at = else_at = None
                depth -= 1
                continue
            depth -= 1
        if skip_at is None:
            keep.append(ln)
    return "\n".join(keep)

dirty = subprocess.run(["git", "status", "--porcelain", "--", "client-unity", "scripts"], capture_output=True, text=True).stdout.strip()
if dirty and not allow_dirty:
    sys.exit("refused: dirty tree (commit first, or ALLOW_DIRTY=1 for a non-counting run):\n" + dirty)
mb = git("merge-base", base, "HEAD").strip()
head = git("rev-parse", "--short", "HEAD").strip()
rows, ok = [], True
def row(good, kind, path, msg):
    global ok
    ok &= good
    rows.append(f"{'OK  ' if good else 'DIFF'} {kind:<5} {path}: {msg}")

# 2. the Mobile asmdefs must not compile for WebGL
for asm in ("client-unity/Assets/_Game/Scripts/Mobile/FallRush.Mobile.asmdef",
            "client-unity/Assets/_Game/Scripts/Mobile/Editor/FallRush.Mobile.Editor.asmdef",
            "client-unity/Assets/_Game/Scripts/Mobile/Tests/FallRush.Tests.Mobile.asmdef"):
    inc = json.load(open(asm)).get("includePlatforms", [])
    row(bool(inc) and set(inc) <= {"Android", "Editor"}, "asm", asm, f"includePlatforms {inc}")

MOBILE_ONLY_KEYS = re.compile(r"^(android\w*|Android\w*|allowedAutorotateTo\w+|defaultScreenOrientation|useOSAutorotation|"
                              r"useCustomMainManifest|useCustomLauncherManifest|useCustomMainGradleTemplate|"
                              r"useCustomLauncherGradleManifest|useCustomBaseGradleTemplate|useCustomGradlePropertiesTemplate|"
                              r"useCustomGradleSettingsTemplate|useCustomProguardFile)$")

def webgl_view(text):
    """ProjectSettings.asset as a WebGL player reads it: Android-only keys, Android entries and blocks removed."""
    lines, outl, i = text.split("\n"), [], 0
    while i < len(lines):
        ln = lines[i]
        m = re.match(r"^  (\w+):(.*)$", ln)
        if m and MOBILE_ONLY_KEYS.match(m.group(1)):
            i += 1
            while i < len(lines) and lines[i].startswith("    "):
                i += 1
            continue
        if m and m.group(2).strip() in ("", "{}"):  # a per-platform map: drop its Android entry; {} == empty
            j, entries = i + 1, []
            while j < len(lines) and re.match(r"^    [A-Za-z]\w*: ", lines[j]):
                entries.append(lines[j].strip()); j += 1
            if entries or m.group(2).strip() == "{}":
                kept = [e for e in entries if not e.startswith("Android:")]
                outl.append(f"  {m.group(1)}: {{{', '.join(kept)}}}")
                i = j
                continue
        if re.match(r"^  - m_BuildTarget: Android\s*$", ln):  # an Android build-target list block
            i += 1
            while i < len(lines) and lines[i].startswith("    "):
                i += 1
            continue
        outl.append(ln); i += 1
    return "\n".join(outl)

# the working tree (= HEAD on a clean tree), plus untracked files: a dirty dry run must see uncommitted edits too
changed = [l.split("\t") for l in git("diff", "--name-status", mb, "--", "client-unity").splitlines()]
changed += [["A", p] for p in git("ls-files", "--others", "--exclude-standard", "--", "client-unity").splitlines()]
for status, path in ((s[0], s[-1]) for s in changed):
    rel = path[len(CU):]
    if rel.startswith("Assets/_Game/Scripts/Mobile/") or rel == "Assets/_Game/Scripts/Mobile.meta":
        continue  # Android + Editor assemblies (checked above)
    if rel.startswith("Assets/Plugins/Android/") or rel == "Assets/Plugins/Android.meta":
        continue  # Unity's Android-only plugin folder
    if rel.startswith("Assets/") and rel.endswith(".cs"):
        if status == "D":
            row(False, "del", path, "shared file deleted"); continue
        now = open(path, encoding="utf-8").read()
        if status == "A":
            body = re.sub(r"//.*|\s+", "", strip(now))
            good = re.sub(r"^(using[\w.]+;)*", "", body) == ""
            row(good, "new", path, "compiles to nothing outside Android/editor" if good else "has WebGL-visible code")
        else:
            # both sides projected: the base may already carry Android-only blocks (the mobile track merged into it)
            good = strip(now) == strip(git("show", f"{mb}:{path}"))
            row(good, "edit", path, "identical to the merge-base without the Android blocks" if good else "differs from the merge-base")
        continue
    if rel.startswith("Assets/") and rel.endswith(".meta") and status == "A":
        target = path[:-5]
        good = os.path.isdir(target) or (os.path.exists(target) and target.endswith(".cs"))
        row(good, "meta", path, "meta of a new shared folder / script checked here" if good else "meta of an asset WebGL would ship")
        continue
    if rel == "ProjectSettings/ProjectSettings.asset":
        was, now = webgl_view(git("show", f"{mb}:{path}")), webgl_view(open(path, encoding="utf-8").read())
        good = was == now
        detail = "WebGL projection = merge-base (only Android entries / mobile-only keys changed)"
        if not good:
            d = [l for l in difflib.unified_diff(was.split("\n"), now.split("\n"), lineterm="", n=0) if l[:1] in "+-" and l[:3] not in ("+++", "---")]
            detail = "WebGL-visible change: " + " | ".join(d[:6])
        row(good, "keys", path, detail)
        continue
    row(False, "other", path, f"{status}: not Android-only")

# 5. Packages: byte-identical
pk = git("diff", "--name-only", mb, "--", "client-unity/Packages").split()
row(not pk, "pkgs", "client-unity/Packages", "no diff" if not pk else "changed: " + ", ".join(pk))
# 6. StreamingAssets: tracked diffs fall under 'other' above; here: no staged leftover on disk (B4)
for leftover in ("client-unity/Assets/StreamingAssets/mobile-chain", "client-unity/Assets/StreamingAssets/m0vectors"):
    gone = not os.path.exists(leftover)
    row(gone, "disk", leftover, "absent" if gone else "PRESENT on disk: a WebGL build would ship it")

with open(out, "w") as f:
    f.write(f"# A11 B3: client-unity at HEAD {head}{' +dirty (does not count)' if dirty else ''} vs merge-base {mb[:7]} "
            f"(base '{base}'), as a WebGL player compiles / ships it\n")
    f.write("\n".join(rows) + f"\n# result: {'IDENTICAL' if ok else 'CHANGED'} ({len(rows)} checks)\n")
print(open(out).read(), end="")
sys.exit(0 if ok else 1)
PY
