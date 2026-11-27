#!/usr/bin/env bash
# Arena W3: the arena build's IDL (feature `arena`) → programs/target/idl/fall_rush_arena.json, plus the committed
# copy docs/arena/interfaces/fall_rush_arena.json. Anchor's IDL builder takes one `#[error_code]` enum, so the gated
# errors (`ArenaError`, 6100+, programs/fall_rush/src/gate.rs) are appended here from the source.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
bash "$ROOT/scripts/heavy-lock.sh" w3-idl -- bash -c "cd '$ROOT/programs' && mkdir -p target/idl && CARGO_BUILD_JOBS=2 anchor idl build -p fall_rush -o target/idl/fall_rush_arena.json -- --features arena"
python3 - "$ROOT" <<'PY'
import json, re, sys
root = sys.argv[1]
p = f"{root}/programs/target/idl/fall_rush_arena.json"
d = json.load(open(p))
src = open(f"{root}/programs/fall_rush/src/gate.rs").read()
body = src[src.index("arena_errors! {"):]
body = body[:body.index("\n}")]
pairs = re.findall(r'#\[msg\("([^"]*)"\)\]\s*(\w+),', body)
have = {e["code"] for e in d.get("errors", [])}
for i, (msg, name) in enumerate(pairs):
    code = 6100 + i
    assert code not in have, code
    snake = re.sub(r"(?<!^)(?=[A-Z])", "_", name).lower()
    d.setdefault("errors", []).append({"code": code, "name": snake, "msg": msg})
assert d["address"] == "7KUtUjMqAB2dy5e15DDdcSPkXCtSNuxX7d3Ef6aGgwv4", d["address"]
json.dump(d, open(p, "w"), indent=2)
open(p, "a").write("\n")
print(f"IDL {d['address']}: {len(d['instructions'])} instructions, {len(d.get('events', []))} events, {len(d['errors'])} errors ({len(pairs)} gated)")
PY
cp "$ROOT/programs/target/idl/fall_rush_arena.json" "$ROOT/docs/arena/interfaces/fall_rush_arena.json"
