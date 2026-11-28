// Every string the 2D spectator shows, in one place for review.
//
// CLAIMS: the chain / trust wording below is the approved set (W6 brief). Do not add claims here without review.
// Never: "fully on-chain", "cheat-proof", "trustless", "hidden from everyone", "proof of human", "Private ER",
// "sealed plans revealed" (wording.test.ts checks every string in this module against that list).

/** A tx id shown short: a real signature → first 4 chars + "…"; an id with a ':' (mock:advance:39) → as-is, cut to
 *  10 characters (9 + "…") when longer. */
export function shortTx(tx: string): string {
  if (tx.includes(':')) return tx.length <= 10 ? tx : tx.slice(0, 9) + '…';
  return tx.slice(0, 4) + '…';
}

/** The gateway's mock chain names its txs `mock:<kind>:<n>`. A mock run must never say "on Solana". */
export const isMockTx = (tx: string | null | undefined) => !!tx && tx.startsWith('mock:');
/** Which cluster real signatures are on (?chain= / arena-config.js): a local test validator or devnet run must say so. */
let cluster: '' | 'local' | 'devnet' = '';
export function setCluster(v: string | null | undefined) { cluster = v === 'local' || v === 'devnet' ? v : ''; }
export function getCluster() { return cluster; }
const where = (tx: string | null) => (isMockTx(tx) ? 'on the mock chain (test)' : cluster === 'local' ? 'on a local Solana test validator' : cluster === 'devnet' ? 'on Solana devnet' : 'on Solana');

export const CLAIMS = {
  /** per beat, after `verify ok` (the tx is the beat's `advance`; without one the suffix is left out).
   *  "✓ on Solana" only when the advance tx is a real signature; a mock tx says "mock chain (test)", and a verified
   *  beat with no advance tx seen says "✓ checked" (we can't name the chain without its tx). */
  verified: (b: number, tx: string | null) => (!tx ? `Beat ${b} ✓ checked` : `Beat ${b} ✓ ${where(tx)} · ${shortTx(tx)}`),
  /** frames played before their beat's verify */
  pending: (b: number) => `Beat ${b} · pending chain check`,
  /** `verify` with unverified: true. Not "checked with beat b+1": on the gateway's resync path beat b may never be
   *  verified at all. */
  unverified: (b: number) => `Beat ${b} · not verified separately`,
  /** after a `reload` of that beat */
  corrected: (b: number) => `Beat ${b} · corrected from chain`,
  committed: (b: number, n: number) => `Beat ${b} · ${n} intents committed`,
  revealed: (b: number, n: number) => `Beat ${b} · ${n} revealed ✓`,
  deciding: (s: string) => `🔒 intents committed before the beat · deciding ${s} s`,
  settled: (tx: string | null) => (tx ? `Match settled ${where(tx)} · ${shortTx(tx)}` : 'Match settled'),
  aborted: 'Match aborted on chain',
  /** The strip's chain label (?chain=local|devnet / arena-config.js). A mock tx seen on the stream wins (a mock run
   *  never claims Solana); the cluster is named only once a real (non-mock) tx was seen, so `?chain=devnet` on a run
   *  that has shown no tx yet says nothing; nothing either when no cluster is named. */
  chainLabel: (mockSeen: boolean, realSeen: boolean): string =>
    mockSeen ? 'Test run · mock chain, not Solana'
      : !realSeen ? ''
      : cluster === 'local' ? 'Local test chain · computed by our Solana program on a MagicBlock Ephemeral Rollup'
      : cluster === 'devnet' ? 'Solana devnet · computed by our Solana program on a MagicBlock Ephemeral Rollup'
      : '',
  /** The Crown moment (v1.1 `crown` vault): the agent champion's Crown minted to the arena vault. The settled stage
   *  reuses `settled`. */
  crownVault: (tx: string | null) => (tx ? `👑 Crown minted to the arena vault ${where(tx)} · ${shortTx(tx)}` : '👑 Crown minted to the arena vault'),
  finePrint: 'Agents choose a strategy each beat; this view replays what the server and the chain decided.',
} as const;

/** Game wording (not chain claims). */
export const UI = {
  roundCard: (round: number, name: string) => (round > 0 ? `Round ${round} · ${name}` : name),
  beat: (b: number) => `Beat ${b}`,
  out: 'OUT',
  qualified: 'QUALIFIED',
  eliminated: 'ELIMINATED',
  champion: 'CHAMPION',
  matchOver: 'Match over',
  chaos: (who: string | null) => (who ? `${who} dropped chaos!` : 'Chaos drop!'),
  /** v1.1: a bought Chaos Drop lands (name from the drop; buyer = a wallet, shown short). */
  chaosLanded: (name: string | null, buyer: string | null) => `${name ?? 'Chaos Drop'}!${buyer ? ` · bought by ${buyer.slice(0, 4)}…` : ''}`,
  bump: 'BUMP',
  closeCall: 'CLOSE CALL',
  connecting: 'connecting…',
  reconnecting: 'reconnecting…',
  waiting: 'waiting for the next beat…',
  thoughts: 'last beat’s thoughts',
  odds: 'odds',
  oddsCap: 'odds · test chips',
  oddsNote: 'crowd odds · devnet test chips, no real money',
  /** D3: shown for a few seconds when the 3D page handed over (?why=): it says which view this is, nothing more. */
  fallback: (why: string) => (why === 'context-lost' || why === 'no-webgl'
    ? '2D view · this browser could not keep the 3D view running'
    : why === 'load-failed' || why === 'load-stalled'
      ? '2D view · the 3D view did not load'
      : '2D view · the 3D view stopped, same match'),
} as const;

export const BANNED = ['fully on-chain', 'cheat-proof', 'trustless', 'hidden from everyone', 'proof of human', 'private er', 'sealed plans revealed'];
