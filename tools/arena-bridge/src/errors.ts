// Program errors → the job errors of bridge-api §3 rule 4 (409 {"error": {"code", "name", "expected"?}}).
// 61xx: ArenaError (program-gated.md §7, v1.2 adds 6114–6116). 60xx: FallRushError (IDL), mapped by name, so the
// gateway sees `SessionInvalid`, `Unauthorized`, `SlotNotAlive`, `InvalidChampion` … instead of a bare code (G7).

export const ARENA_ERRORS: Record<number, string> = {
  6100: "GateOff", 6101: "WrongBeat", 6102: "NotAgentSeat", 6103: "SlotOut", 6104: "AlreadyCommitted", 6105: "CommitClosed",
  6106: "NoCommit", 6107: "BadRevealHash", 6108: "RevealNotOpen", 6109: "AlreadyRevealed", 6110: "GateNotReached",
  6111: "DecisionOpen", 6112: "MatchOver", 6113: "GateBadArg", 6114: "BadDropQueue", 6115: "BadClaim", 6116: "AlreadyClaimed",
};
export const FALLRUSH_ERRORS: string[] = [
  "Unauthorized", "Paused", "InvalidStatus", "InvalidRound", "InvalidSequence", "InvalidSlot", "SlotNotAlive", "TargetExceeded",
  "InvalidPlacement", "RoundNotResolved", "InvalidPlayerCount", "InvalidChampion", "PickWindowClosed", "DuplicatePick", "PicksFull",
  "InvalidVrfCallback", "AlreadyFinal", "InvalidRuleset", "InvalidMapPool", "Overflow", "InputOutOfWindow", "BadMap", "BadTask",
  "SlotTaken", "AlreadyJoined", "BadArenaState", "NothingToCommit", "SessionInvalid", "FaucetCooldown", "InsufficientChips",
  "MarketClosed", "MarketFull", "BetTooSmall", "MarketBusy", "InvalidDrop", "DropClosed", "DropCap", "DropCooldown",
  "ReceiptNotReady", "NothingToMint", "SealedPending", "BadReveal", "SealedState", "SealedFull", "SeasonState", "NotInSeason",
  "AlreadyRecorded", "BadCopies",
];
export const CODE_OF: Record<string, number> = Object.fromEntries([
  ...Object.entries(ARENA_ERRORS).map(([c, n]) => [n, Number(c)]),
  ...FALLRUSH_ERRORS.map((n, i) => [n, 6000 + i]),
]);

export function errorName(code: number): string {
  return ARENA_ERRORS[code] ?? (code >= 6000 && code < 6000 + FALLRUSH_ERRORS.length ? FALLRUSH_ERRORS[code - 6000] : `ProgramError${code}`);
}

/** A job refusal (409) or failure (404 / 503). */
export class JobError extends Error {
  status: number;
  body: { error: Record<string, unknown> };
  constructor(status: number, body: { error: Record<string, unknown> }) { super(String(body.error.name)); this.status = status; this.body = body; }
}
export const programError = (code: number, expected?: number) => {
  const e: Record<string, unknown> = { code, name: errorName(code) };
  if (expected !== undefined) e.expected = expected;
  return new JobError(409, { error: e });
};
export const named = (name: string, expected?: number) => programError(CODE_OF[name], expected);
export const unknownMatch = () => new JobError(404, { error: { name: "UnknownMatch" } });
export const transport = (message: string) => new JobError(503, { error: { name: "Transport", message } });
export const badRequest = (message: string) => new JobError(400, { error: { name: "BadRequest", message } });

/** Parsed transaction error: which instruction (index in the transaction) failed, and how. */
export interface TxFailure { index: number | null; custom: number | null; cuExceeded: boolean; blockhash: boolean; raw: unknown }

export function parseTxErr(err: unknown): TxFailure {
  const f: TxFailure = { index: null, custom: null, cuExceeded: false, blockhash: false, raw: err };
  if (err == null) return f;
  if (err === "BlockhashNotFound" || (typeof err === "string" && /Blockhash/.test(err))) { f.blockhash = true; return f; }
  const ie = (err as any).InstructionError;
  if (Array.isArray(ie)) {
    f.index = Number(ie[0]);
    const what = ie[1];
    if (what && typeof what === "object" && "Custom" in what) f.custom = Number(what.Custom);
    if (what === "ComputationalBudgetExceeded" || what === "ProgramFailedToComplete") f.cuExceeded = what === "ComputationalBudgetExceeded";
  }
  return f;
}
