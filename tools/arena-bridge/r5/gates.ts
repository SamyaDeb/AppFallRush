// R5 gate verdict (docs/arena/19-REMAINING-PLAN.md Phase B gate), pure so test/r5-harness.test.ts can pin it. The driver
// writes the verdict into summary.json and exits with it: a run passes only when every check of every match passes.
//
// Per match: finished and Completed on chain; display = chain at every gate (every replay beat compared and equal,
// every verify frame ok, no reload); P0 = 0; settled back on Solana; the 5 markets settled (econ bridge); a kill (if
// any) restarted the bridge, and a mid-beat kill hit a partial commit mask; with a house claim key, the Crown gate.
// Per run: at least one Chaos Drop landed (econ bridge); with a house claim key at least one Crown gate evaluated.

export interface CrownGateIn {
  claimPub: string | null;
  championKind: string | null;
  /** decodeReceipt: flags, xflags, vault (the ArenaVault PDA the receipt names, or null) */
  receipt: { flags: number; xflags?: number; vault?: string | null } | null;
  /** the ArenaVault PDA ["vault", arena] computed by the harness */
  vaultPda: string | null;
  /** the Crown asset's owner (null: no asset) */
  crownOwner: string | null;
}
export interface CrownGate { evaluated: boolean; ok: boolean | null; why?: string }

/** FIN-01: a house champion with the house claim key owes its Crown to the ArenaVault. Not evaluated without a claim
 * key or for a non-house champion. Never passes on missing data (no null === null). */
export function crownGate(g: CrownGateIn): CrownGate {
  if (!g.claimPub) return { evaluated: false, ok: null, why: "no house claim key" };
  if (!g.receipt) return { evaluated: true, ok: false, why: "no settle on Solana" };
  if (g.championKind !== "HOUSE") return { evaluated: false, ok: null, why: `champion is ${g.championKind ?? "unknown"}` };
  const why = !((g.receipt.xflags ?? 0) & 1) ? "receipt without VAULT"
    : g.receipt.flags & 16 ? "receipt NO_CROWN"
    : !g.vaultPda ? "no ArenaVault PDA"
    : !g.crownOwner ? "no Crown asset"
    : g.crownOwner !== g.vaultPda ? "Crown owner is not the ArenaVault PDA"
    : g.receipt.vault !== g.vaultPda ? "the receipt's vault is not this arena's ArenaVault PDA"
    : "";
  return why ? { evaluated: true, ok: false, why } : { evaluated: true, ok: true };
}

export interface Check { name: string; ok: boolean; why?: string }
const chk = (name: string, ok: boolean, why?: string): Check => (ok ? { name, ok } : { name, ok, why });

export function matchChecks(x: any, o: { econ: string; kill: string; claimPub: string | null }): Check[] {
  const out: Check[] = [];
  out.push(chk("finished", x.outcome === "finished" && x.chainStatus === "completed", `outcome ${x.outcome}, chain ${x.chainStatus}`));
  const p = x.preview;
  out.push(chk("display_eq_chain", !!p && p.compared > 0 && p.compared === p.replayBeats && p.equal === p.compared && !p.missingChain?.length && !p.verifyBad?.length && !p.reloads, p ? `equal ${p.equal}/${p.compared} of ${p.replayBeats}, missing ${p.missingChain?.length}, verifyBad ${p.verifyBad?.length}, reloads ${p.reloads}` : "no comparison"));
  out.push(chk("p0_zero", x.p0?.total === 0, `P0 ${x.p0?.total}`));
  out.push(chk("settled_on_solana", !!x.settle && String(x.settle.owner ?? "").startsWith("program"), x.settle ? `owner ${x.settle.owner}` : "no settle"));
  if (o.econ === "bridge") {
    const mk: any[] = x.econ?.markets ?? [];
    const mine = mk.filter((m) => m.match);
    out.push(chk("markets_settled", mine.length === 5 && mine.every((m) => m.status >= 2), `${mine.filter((m) => m.status >= 2).length}/5 settled of ${mine.length} bound`));
  }
  if (o.kill !== "none") {
    const k = x.kill;
    out.push(chk("kill_resumed", !!k && k.beat != null && k.restartOk === true && (o.kill !== "mid-beat" || k.partialSeen === true), k ? `beat ${k.beat}, restartOk ${k.restartOk}, partialSeen ${k.partialSeen}` : "no kill"));
  }
  if (o.claimPub) {
    const g: CrownGate | undefined = x.settle?.crownGate;
    if (!x.settle) out.push(chk("crown_gate", false, "no settle on Solana"));
    else if (g?.evaluated) out.push(chk("crown_gate", g.ok === true, g.why));
  }
  return out;
}

export function runVerdict(results: any[], o: { econ: string; kill: string; claimPub: string | null }) {
  const perMatch = results.map((x) => ({ match: x.match, checks: matchChecks(x, o) }));
  const run: Check[] = [chk("matches", results.length > 0, "no match ran")];
  if (o.econ === "bridge") run.push(chk("drop_landed", results.some((x) => !!x.econ?.drop), "no Chaos Drop landed"));
  const crowns = results.map((x) => x.settle?.crownGate as CrownGate | undefined);
  const evaluated = crowns.filter((g) => g?.evaluated).length + results.filter((x) => !x.settle).length;
  const crownOk = !o.claimPub ? null : evaluated > 0 && perMatch.every((m) => m.checks.every((c) => c.name !== "crown_gate" || c.ok));
  if (o.claimPub) run.push(chk("crown_gate_evaluated", evaluated > 0, "a house claim key but no house champion's Crown was evaluated"));
  const failed = [...run.filter((c) => !c.ok).map((c) => `run:${c.name}`), ...perMatch.flatMap((m) => m.checks.filter((c) => !c.ok).map((c) => `m${m.match}:${c.name}`))];
  return { pass: failed.length === 0, failed, run, perMatch, crownGate: { evaluated, ok: crownOk } };
}
