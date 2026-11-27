#!/usr/bin/env bash
# Phase 2: every v1.2 P-fix test is a real negative test. For each fix, undo it in gate.rs / sim.rs (one textual
# mutation), build the arena .so, run the fix's test and require it to FAIL; then restore the source and rebuild.
#   bash scripts/p2-mutants.sh            → docs/proof/a3/p2/mutants.txt (P2_OUT overrides the directory)
# Mutates the working tree in place (restored by a trap, `git diff --quiet` checked at the end). Heavy: takes the lock
# (unless P2_LOCKED=1, i.e. already under p2-suites.sh).
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
OUT="${P2_OUT:-$ROOT/docs/proof/a3/p2}/mutants.txt"
mkdir -p "$(dirname "$OUT")"
REV="$(git -C "$ROOT" rev-parse --short HEAD)$(git -C "$ROOT" diff --quiet HEAD -- programs crates || echo +dirty)"
LOCK=(bash /Users/samya/Downloads/fall-rush-arena/scripts/heavy-lock.sh p2-mutants --)
[ "${P2_LOCKED:-0}" = 1 ] && LOCK=()
${LOCK[@]+"${LOCK[@]}"} python3 - "$ROOT" "$OUT" "$REV" <<'PY'
import subprocess, sys, os, datetime
root, out, rev = sys.argv[1:4]
G = os.path.join(root, "programs/fall_rush/src/gate.rs")
S = os.path.join(root, "programs/fall_rush/src/sim.rs")
# (id, file, old, new, test): `old` must occur exactly once
M = [
 ("P1", G, "                None => return (tick_code::BAD_ACCOUNTS, None, false),\n            }\n        }\n    }\n    let ms = map_slot(&w);",
           "                None => {}\n            }\n        }\n    }\n    let ms = map_slot(&w);", "v12_drops_need_the_drop_queue_and_a_writable_match"),
 ("P2", G, "    keq!(rem[MAP_SLOTS + N].key(), crate::econ::pda(&[crate::econ::DROPQ_SEED, ainfo.key.as_ref()]).0, ArenaError::BadDropQueue);\n", "",
           "v12_drops_need_the_drop_queue_and_a_writable_match"),
 ("P3", G, "accs[2].is_writable && accs[3].is_writable)", "accs[2].is_writable)", "v12_drops_need_the_drop_queue_and_a_writable_match"),
 ("P4", G, "            g.beat_deadline_slot = g.beat_deadline_slot.max(now.saturating_add(g.window_slots as u64));\n", "", "v12_deadline_runs_from_the_gate"),
 ("P5", G, "ok_or(error!(ArenaError::GateBadArg))?;\n        *r = bytemuck::Zeroable::zeroed();\n", "ok_or(error!(ArenaError::GateBadArg))?;\n        let _ = r;\n",
           "v12_no_old_intent_record_in_a_new_match"),
 ("P6", G, "    require!(g.over == over::RUNNING, ArenaError::MatchOver);\n    require!((slot as usize) < N", "    require!((slot as usize) < N", "v12_nothing_after_abort_match"),
 ("P6b", G, "Some(g) if g.gate_mode == mode::GATED => with_gate_mut(arena, |g| g.over = over::ABORTED),", "Some(g) if g.gate_mode == mode::GATED => Ok(()),", "v12_abort_in_one_transaction"),
 ("P1b", G, ".filter(|d| drop_queue_of(d, &accs[0], &arena))", ".filter(|_| true)", "v12_crank_refuses_a_wrong_drop_queue"),
 ("P3b", G, "    if !evlog_of(&accs[2], &accs[0]) {\n        return (tick_code::BAD_ACCOUNTS, None, false);\n    }\n", "", "v12_crank_needs_the_arenas_own_event_log"),
 ("P3c", S, "accs[3].is_writable) || !crate::gate::evlog_of(&accs[2], &accs[0])", "true) || !crate::gate::evlog_of(&accs[2], &accs[0])", "v12_crank_needs_the_arenas_own_event_log"),
 ("P3d", S, "|| !crate::gate::evlog_of(&accs[2], &accs[0]) {", "{", "v12_crank_needs_the_arenas_own_event_log"),
 ("P6c", G, "        require!(g.over == over::RUNNING, ArenaError::MatchOver);\n        require!(beat == g.beat, ArenaError::WrongBeat);\n        let wa = ctx.accounts.world.load()?;", "        require!(beat == g.beat, ArenaError::WrongBeat);\n        let wa = ctx.accounts.world.load()?;", "v12_nothing_after_abort_match"),
 ("P7", G, "    require!(gate_mode == mode::GATED || g0.agent_mask == 0, ArenaError::GateBadArg);\n", "", "v12_no_realtime_switch_with_agents_seated"),
 ("P8", G, "        require!(g.gate_mode != mode::GATED, ArenaError::GateBadArg);\n        require!((slot as usize) >= N", "        require!((slot as usize) >= N",
           "v12_humans_never_in_a_gated_match"),
]
V = os.path.join(root, "programs/fall_rush/src/vault.rs")
if os.path.exists(V):   # cp/e-settle: W3c checks (review L3)
    M += [
     ("W1", V, "        require!(xflags(r) & xflag::CLAIMED == 0, ArenaError::AlreadyClaimed);\n", "", "w3c_claim_introspection_rules"),
     ("W2", V, "    require!(sig_ix == 0xFFFF && pk_ix == 0xFFFF && msg_ix == 0xFFFF, ArenaError::BadClaim);\n", "", "w3c_claim_introspection_rules"),
     ("W3", V, "data.len() >= 16 && data[0] == 1,", "data.len() >= 16,", "w3c_claim_introspection_rules"),
     ("W4", V, "sysvar_ix(&d, cur - 1)", "sysvar_ix(&d, 0)", "w3c_claim_introspection_rules"),
     ("W5", V, " && id16(r, c) != [0u8; 16] {", " {", "w3c_no_stranded_crown"),
     ("W6", V, "        require!(m.receipt.flags & rflag::WRITTEN != 0, FallRushError::ReceiptNotReady);\n    }\n    Ok(())", "    }\n    Ok(())", "w3c_gated_finalize_needs_the_receipt"),
     ("W7", os.path.join(root, "programs/fall_rush/src/gate.rs"), "        crate::vault::require_econ(&ainfo, a.id, ctx.remaining_accounts)?;\n", "", "w3c_gated_start_needs_the_econ_accounts"),
     ("W8", V, "    require!(!(none && *wallet != Pubkey::default()), ArenaError::GateBadArg);\n", "", "w3c_no_stranded_crown"),
     ("C1", os.path.join(root, "programs/fall_rush/src/econ.rs"), "        mkind::CHAMPION => { #[cfg(feature = \"arena\")] require!(!f.gated_lock, FallRushError::MarketClosed);", "        mkind::CHAMPION => {", "cp07_champion_locked_while_reveals_or_rush"),
     ("C2", os.path.join(root, "programs/fall_rush/src/gate.rs"), "(w.round_phase == rush_core::rules::phase::RUSH || g.reveal_mask != 0)", "(w.round_phase == rush_core::rules::phase::RUSH)", "cp07_champion_locked_while_reveals_or_rush"),
     ("C3", os.path.join(root, "programs/fall_rush/src/gate.rs"), "                cut = next.min(dq.count);", "                cut = dq.count;", "v12_drops_need_the_drop_queue_and_a_writable_match"),
     ("C4", os.path.join(root, "programs/fall_rush/src/gate.rs"), "            require!(g.over == over::RUNNING, FallRushError::DropClosed);", "", "cp07_drop_refused_when_it_cannot_land"),
     ("C5", os.path.join(root, "programs/fall_rush/src/p6.rs"), "#[cfg(feature = \"arena\")] gated_lock: false }; // CP-07 locks bets only", "#[cfg(feature = \"arena\")] gated_lock: crate::gate::champion_locked(arena_i, &w) }; // CP-07 locks bets only", "cp07_lock_does_not_close_the_sealed_escrow"),
     ("W9", V, "    if asset.lamports() > 0 && asset.data_len() == 0 && asset.owner == &anchor_lang::solana_program::system_program::ID {", "    if false {", "w3c_prefunded_crown_pda_does_not_block"),
    ]
env = dict(os.environ, CARGO_BUILD_JOBS="2")
def build():
    r = subprocess.run(["cargo", "build-sbf", "--manifest-path", "fall_rush/Cargo.toml", "--features", "arena", "--sbf-out-dir", "target/arena"],
                       cwd=os.path.join(root, "programs"), env=env, capture_output=True, text=True)
    if r.returncode != 0:
        return False, r.stderr[-1500:]
    os.makedirs(os.path.join(root, "programs/target/deploy"), exist_ok=True)
    subprocess.run(["cp", "target/arena/fall_rush.so", "target/deploy/fall_rush_arena.so"], cwd=os.path.join(root, "programs"), check=True)
    return True, ""
def test(name):
    r = subprocess.run(["cargo", "test", "--offline", "--release", "-p", "rush-core-sbf-check", "--test", "gated", "--", "--test-threads", "1", "--exact", name],
                       cwd=os.path.join(root, "crates"), env=env, capture_output=True, text=True)
    lines = [l for l in (r.stdout + r.stderr).splitlines() if "panicked" in l or l.startswith("test result") or "assertion" in l]
    return r.returncode == 0, " | ".join(lines)[:400]
lines = [f"# P2 mutation check {datetime.datetime.utcnow():%Y-%m-%dT%H:%M:%SZ} @ {rev}: each fix undone alone, its test must FAIL"]
ok_all = True
orig = {}
try:
    for pid, f, old, new, name in M:
        src = open(f).read()
        orig.setdefault(f, src)
        assert src.count(old) == 1, f"{pid}: mutation anchor not found exactly once"
        open(f, "w").write(src.replace(old, new))
        built, err = build()
        if not built:
            res = f"{pid} build failed (mutant does not compile): {err!r}"; ok_all = False
        else:
            passed, why = test(name)
            res = f"{pid} undone → {name}: {'PASSED (FAIL: the test does not catch it)' if passed else 'FAILED as required'}  [{why}]"
            ok_all &= not passed
        open(f, "w").write(orig[f])
        print(res, flush=True); lines.append(res)
finally:
    for f, s in orig.items():
        open(f, "w").write(s)
    build()
lines.append("RESULT: every fix is caught by its test" if ok_all else "RESULT: FAIL (see above)")
open(out, "w").write("\n".join(lines) + "\n")
print(lines[-1])
sys.exit(0 if ok_all else 1)
PY
git -C "$ROOT" diff --quiet HEAD -- programs/fall_rush/src || { echo "p2-mutants: source not restored!"; exit 1; }
