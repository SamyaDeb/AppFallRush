#!/usr/bin/env node
// relay.mjs: the phone's relay (MD-04). It holds NO player keys: the phone builds and signs every transaction itself
// (Mobile/Chain/PhoneTx.cs, from the phone's own config) and this relay only forwards the signed bytes, orchestrates the
// join (the p2Join steps of packages/chain/src/rollup.ts) and streams the World account (wire-v0 0x90 frames).
//
// Wire protocol v2 (wire-v0 §4 + MD-04; review items S5, B1, N2, N4):
//   relay → phone  {"t":"nonce","v":2,"n":b58(32 B)}  first frame, fresh per connection
//   phone → relay  {"t":"hello","v":2,"wallet":b58,"session":b58,"sig":b58(64 B)}  Ed25519 by the SESSION key over
//                  0xFF ‖ "fallrush-arena/relay-hello/v2" ‖ 0x00 ‖ nonce(32) ‖ wallet(32) ‖ session(32)   (helloMessage)
//                  Nothing but ONE ping is accepted before a verified hello; no hello in 10 s, a bad one or a second one → close.
//   phone → relay  {"t":"join",name,slot,spectate,match,full} · {"t":"signed",id,tx:b64} | {"t":"signed",id,err}
//                  create_session rotation: {"t":"signed",id,tx,session:<new b58>,sessionSig:<b58 64 B>}, sessionSig = the
//                  NEW key over the hello layout (nonce of this connection, wallet, NEW session); k.session switches only
//                  after this connection's send of that create confirmed.
//                  0x05 [u32 txid][signed submit_input tx, slot = the joined slot] · {"t":"ping",c} (≤ 5/s) · {"t":"get"} (≤ 2/s)
//   bh is informational only: no check uses the relay's blockhash (the phone fetches its own).
//   relay → phone  {"t":"bh",er,base} (on hello, every 5 s) · {"t":"sign",id,kind:"create_session"} ·
//                  {"t":"sign",id,kind:"join_lobby",slot,er} · {"t":"session",state:"active"|"adopted",session,token,sig}
//                  {"t":"chain",ev} progress · {"t":"joined",...,spectator} · {"t":"err",code,why} · 0x83 · 0x90 World · pong
//   err.code: a string for relay reasons ("hello" "gated" "signed" "busy" "session" "join" "full" "timeout" "bad"
//             "replaced" (a newer connection joined with this session key or wallet) "idle" (no frame in 120 s))
//             or a number (a program custom error; why = errorText(code)).
//   0x83 status: 0 ok · 1 other · 2 out of window · 3 bad slot · 4 timeout · 5 session (chain-relay rules, unchanged)
//                · 254 refused, relay busy (a cap) · 255 refused (not forwarded: spectator / no session / bad tx).
// /status also reports waitingLobby (distinct wallets whose player join waits for a lobby): the A12 lobby host's demand
// signal (tools/keeper/host.ts, loopback). The relay itself opens nothing and still holds no keys.
// The relay never chooses what the phone signs beyond the slot and the blockhash, and it checks every signed reply
// against what it asked before forwarding. It refuses to start on a config that names the live program or fallrush.fun (all but app.fallrush.fun, FIN-07).
//
//   node --experimental-strip-types --no-warnings tools/mobile-relay/relay.mjs --config <json> [--port 8788] [--host 127.0.0.1]
//        [--airdrop-local]   (local stack only: airdrop 2 SOL to a phone wallet that has < 0.05 SOL)
//        [--trust-proxy]     (honour X-Forwarded-For, only from a loopback peer: the TLS proxy in front)
//        [--max-conns 200] [--max-conns-per-ip 4]   (the other caps: cfg.relayLimits, see DEFAULT_LIMITS)
import { createServer } from 'node:http';
import { readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { createPublicKey, verify as edVerify, randomBytes } from 'node:crypto';
import { isIP } from 'node:net';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { upgrade } from '../chain-emulator/src/ws.mjs';
import { loadBundle, viewToWorldAcc, accFrame, confirmFrame, DEFAULT_BUNDLE, OP } from '../p3/chain-relay.mjs';

const HERE = dirname(fileURLToPath(import.meta.url));
const ROOT = resolve(HERE, '../..');
const require = createRequire(join(ROOT, 'packages/chain/package.json'));
const { Connection, PublicKey, Keypair, SystemProgram, Transaction } = require('@solana/web3.js');
const P2 = await import(join(ROOT, 'packages/chain/src/p2.ts'));
const S = await import(join(ROOT, 'packages/chain/src/session.ts'));

export const LIVE_PROGRAM = '4yehffTS5zxw9vqHpmiAgxoqqUDBVgrCTyH5eyL4Dsk4';
export const OP_SIGNED_INPUT = 0x05;
export const WIRE_VERSION = 2;
export const HELLO_DOMAIN = 'fallrush-arena/relay-hello/v2';
export const ST_BUSY = 254, ST_REFUSED = 255;
/** IDL docs/arena/interfaces/fall_rush_arena.json (checked against it in relay.test.mjs) */
export const IX_SUBMIT_INPUT = Buffer.from([56, 184, 154, 91, 173, 63, 21, 138]); // submit_input(slot u8, start u32, batch [u8;12])
export const IX_JOIN_LOBBY = Buffer.from([127, 102, 119, 190, 215, 223, 212, 159]); // join_lobby(slot u8, cosmetic u8, wallet pubkey)
export const SUBMIT_INPUT_LEN = 8 + 1 + 4 + 12; // slot @8, start u32 LE @9, batch @13
export const JOIN_LOBBY_LEN = 8 + 1 + 1 + 32; // slot @8, cosmetic @9, wallet @10
/** Arena account (Arena build): gate_mode u8 at 1432 (docs/arena/interfaces/program-gated.md §2.1) */
export const GATE_MODE_OFFSET = 1432;
export const GATED = 1;
export const GATED_WHY = 'This arena is running an AI-agent match. You can watch it, but not join.';
const COMPUTE_BUDGET = 'ComputeBudget111111111111111111111111111111';
const MAP_NAMES = ['Lobby', 'Sandbox', 'BlockPartyDash', 'GooTower', 'StarScramble', 'CrumbleShelf'];
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/**
 * A11 G4: the devnet gas tank. A phone's device wallet (made on the phone, no wallet app) starts with 0 SOL, and
 * create_session_v2 needs the wallet to pay the session token's rent and the session key's top-up. With
 * --fund-from <payer.json> the relay sends a small, capped amount to a wallet below `below` lamports before it asks
 * for the create_session. Off by default. The payer is the operator's devnet key, not a player key (the relay still
 * holds no player key, MD-04). Caps: once per wallet, `perIp` wallets per IP per `windowMs`, `budget` lamports in all
 * per relay process. Devnet SOL only: the config guard already refuses the live program.
 */
export function makeGasTank({ lamports = 5_000_000, below = 4_000_000, budget = 250_000_000, perIp = 3, windowMs = 86_400_000, now = Date.now, send }) {
  let spent = 0;
  const funded = new Set(), byIp = new Map();
  const recent = (ip) => (byIp.get(ip) ?? []).filter((t) => now() - t < windowMs);
  const decide = (wallet, ip, balance) => {
    if (!(balance >= 0)) return { fund: false, why: 'balance unknown' };
    if (balance >= below) return { fund: false, why: 'has SOL' };
    if (funded.has(wallet)) return { fund: false, why: 'already funded once' };
    if (recent(ip).length >= perIp) return { fund: false, why: 'too many new wallets from this network today' };
    const amount = lamports - balance;
    if (spent + amount > budget) return { fund: false, why: 'the relay\'s devnet gas budget is used up' };
    return { fund: true, lamports: amount };
  };
  return {
    decide,
    async maybeFund(wallet, ip, balance) {
      const d = decide(wallet, ip, balance);
      if (!d.fund) return d;
      funded.add(wallet); byIp.set(ip, [...recent(ip), now()]); spent += d.lamports;
      try { return { ...d, sig: await send(wallet, d.lamports) }; } catch (e) {
        funded.delete(wallet); const l = recent(ip); l.pop(); byIp.set(ip, l); spent -= d.lamports;
        return { fund: false, why: 'send failed: ' + String(e?.message ?? e).slice(0, 120) };
      }
    },
    status: () => ({ spent, budget, wallets: funded.size }),
  };
}

export const DEFAULT_LIMITS = {
  maxConns: 200, maxConnsPerIp: 4, helloTimeoutMs: 10000, maxTextBytes: 4096, maxBinaryBytes: 1300,
  inputRatePerSec: 15, inputBurst: 30, maxPendingPerConn: 64, maxPendingGlobal: 4096,
  maxJoinsGlobal: 16, maxJoinsPerIp: 2, joinQueueMs: 30000, maxAsksPerConn: 32, askTimeoutMs: 30000,
  tokenRecheckMs: 30000, maxBatchRecords: 512,
  getRatePerSec: 2, getBurst: 4, pingRatePerSec: 5, pingBurst: 10, idleMs: 120000,
  dropWorldAboveBytes: 256 * 1024, closeAboveBytes: 1024 * 1024,
};

/** Backpressure on one connection: 'ok', 'drop' (skip this World / get frame) or 'close' (the peer stopped reading). */
export function backpressure(writableLength, L = DEFAULT_LIMITS) {
  if (writableLength > L.closeAboveBytes) return 'close';
  if (writableLength > L.dropWorldAboveBytes) return 'drop';
  return 'ok';
}

/** Expands an IPv6 address to 8 hextets (null when it isn't one). */
function v6hextets(ip) {
  let s = ip.split('%')[0];
  const v4 = s.match(/(\d+\.\d+\.\d+\.\d+)$/);
  if (v4) { const p = v4[1].split('.').map(Number); s = s.slice(0, -v4[1].length) + ((p[0] << 8) | p[1]).toString(16) + ':' + ((p[2] << 8) | p[3]).toString(16); }
  const halves = s.split('::');
  if (halves.length > 2) return null;
  const head = halves[0] ? halves[0].split(':') : [], tail = halves.length === 2 && halves[1] ? halves[1].split(':') : [];
  const fill = halves.length === 2 ? 8 - head.length - tail.length : 0;
  const all = [...head, ...new Array(Math.max(0, fill)).fill('0'), ...tail];
  return all.length === 8 ? all.map((h) => parseInt(h, 16)) : null;
}
/** The per-IP cap bucket: the IPv4 address, or the /64 of an IPv6 address. */
export function ipBucket(ip) {
  if (isIP(ip) !== 6) return ip;
  const h = v6hextets(ip);
  return h ? h.slice(0, 4).map((x) => x.toString(16)).join(':') + '::/64' : ip;
}

/** FIN-07: our own host, the one fallrush.fun name a config may carry: https:// or wss:// + exactly app.fallrush.fun
 * (no port, no user info, no deeper or longer host). The apex, www and every other subdomain stay refused. */
export const APP_URL_RE = /(?:https|wss):\/\/app\.fallrush\.fun(?![\w:@-]|\.\w)/gi;

/** MD-09 on the relay side: null when the config may be served, else why not. */
export function refuseConfig(raw) {
  if (raw.includes(LIVE_PROGRAM)) return 'config names the live Fall Rush program';
  if (/fallrush\.fun/i.test(raw.replace(APP_URL_RE, ''))) return 'config names a fallrush.fun endpoint (only https / wss://app.fallrush.fun is ours)';
  return null;
}

/** Wire status for a signature status (chain-relay confirmStatus rules). */
export function statusOf(err, errors = {}) {
  if (err == null) return 0;
  const m = JSON.stringify(err).match(/"Custom":(\d+)/);
  const code = m ? Number(m[1]) : null;
  if (code === (errors.inputOutOfWindow ?? 6020)) return 2;
  if (code === (errors.sessionInvalid ?? 6027)) return 5;
  if (code === 6000 || code === 6005) return 3;
  return 1;
}

/** Program custom errors (IDL 6000-6047, 6100-6113) in player language; null for a code without text. */
const ERROR_TEXT = {
  6000: "This seat isn't yours: the signing key doesn't match it.",
  6001: 'The game is paused right now. Try again in a moment.',
  6002: "That isn't allowed at this stage of the match.",
  6005: "That seat number isn't part of this match.",
  6006: "You're out of this round.",
  6020: 'Your move reached the arena too early or too late, so it was skipped.',
  6021: 'The arena map failed to load on chain.',
  6023: 'That seat was just taken by someone else.',
  6024: 'Your wallet already has a seat in this arena.',
  6025: "The arena isn't open for that right now. Wait for the next lobby.",
  6026: "The round result isn't ready yet.",
  6027: 'Your play session expired or was revoked. Reconnect to start a new one.',
  6028: 'You already claimed free chips in the last 24 hours.',
  6029: "You don't have enough RUSH chips.",
  6030: 'Betting is closed for this match.',
  6031: 'This match has reached its bet limit.',
  6032: 'The smallest bet is 1 RUSH.',
  6033: 'Betting opens once the previous match is paid out.',
  6100: "This arena isn't running an AI-agent match right now.",
  6101: 'That decision was for a different beat of the match.',
  6102: "That seat isn't an AI-agent seat, or it's already taken.",
  6103: 'That seat is out of the match.',
  6104: 'A decision is already locked in for this beat.',
  6105: 'The decision window for this beat has closed.',
  6106: 'No locked-in decision was found for this beat.',
  6107: "The revealed decision doesn't match the one that was locked in.",
  6108: "Decisions can't be revealed yet.",
  6109: 'This decision was already revealed.',
  6110: 'The previous beat is still playing.',
  6111: 'Waiting for the agents to reveal their decisions.',
  6112: 'The match is over.',
  6113: 'The arena rejected an AI-agent match setting.',
};
export function errorText(code) { return ERROR_TEXT[code] ?? null; }

/** Arena gate_mode (0 REALTIME, 1 GATED); 0 for an account without the gate tail (non-Arena build). */
export function gateModeOf(arenaBytes) {
  return arenaBytes && arenaBytes.length > GATE_MODE_OFFSET ? arenaBytes[GATE_MODE_OFFSET] : 0;
}

// ---- base58 / Ed25519 ---------------------------------------------------------------------------------------------
const B58 = '123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz';
export function bs58(bytes) {
  let n = 0n;
  for (const b of bytes) n = n * 256n + BigInt(b);
  let s = '';
  while (n > 0n) { s = B58[Number(n % 58n)] + s; n /= 58n; }
  for (const b of bytes) { if (b !== 0) break; s = '1' + s; }
  return s;
}
/** base58 → Buffer of exactly `len` bytes, else null. */
export function b58decode(s, len) {
  if (typeof s !== 'string' || !s.length || s.length > 128) return null;
  let n = 0n, zeros = 0;
  for (const ch of s) { const i = B58.indexOf(ch); if (i < 0) return null; n = n * 58n + BigInt(i); }
  while (zeros < s.length && s[zeros] === '1') zeros++;
  const body = [];
  while (n > 0n) { body.unshift(Number(n & 0xffn)); n >>= 8n; }
  const out = Buffer.from([...new Array(zeros).fill(0), ...body]);
  return out.length === len ? out : null;
}
const SPKI_ED25519 = Buffer.from('302a300506032b6570032100', 'hex');
export function edKey(pub32) { return createPublicKey({ key: Buffer.concat([SPKI_ED25519, Buffer.from(pub32)]), format: 'der', type: 'spki' }); }
function edOk(key, msg, sig) { try { return edVerify(null, msg, key, sig); } catch { return false; } }

/** The bytes the phone's session key signs in hello v2 (0xFF first: never parseable as a Solana message). */
export function helloMessage(nonce, wallet, session) {
  return Buffer.concat([Buffer.from([0xff]), Buffer.from(HELLO_DOMAIN, 'ascii'), Buffer.from([0]), Buffer.from(nonce), Buffer.from(wallet), Buffer.from(session)]);
}
/** Checks a hello frame against this connection's nonce. Returns {wallet, session, key} or a reason string. */
export function verifyHello(m, nonce) {
  if (!m || m.t !== 'hello') return 'not a hello';
  if (m.v !== WIRE_VERSION) return `hello v${m.v} not supported: this relay speaks v${WIRE_VERSION}`;
  const wallet = b58decode(m.wallet, 32), session = b58decode(m.session, 32), sig = b58decode(m.sig, 64);
  if (!wallet || !session) return 'hello needs wallet + session pubkeys';
  if (!sig) return 'hello needs a 64-byte sig';
  let key;
  try { key = edKey(session); } catch { return 'bad session key'; }
  if (!edOk(key, helloMessage(nonce, wallet, session), sig)) return 'hello signature does not verify';
  return { wallet: m.wallet, session: m.session, key };
}

// ---- legacy transaction parsing / checks --------------------------------------------------------------------------
function shortvec(b, at) {
  let v = 0;
  for (let i = 0; i < 3; i++) {
    if (at + i >= b.length) return null;
    const x = b[at + i];
    v |= (x & 0x7f) << (7 * i);
    if (!(x & 0x80)) return [v, at + i + 1];
  }
  return null;
}
/** Parses a legacy (non-versioned) wire transaction; a reason string when it is not one. */
export function parseTx(raw) {
  const b = Buffer.from(raw);
  if (b.length < 1 + 64 + 3 + 1 + 32 + 32 || b.length > 1232) return 'size';
  let r = shortvec(b, 0);
  if (!r) return 'signatures';
  let [nsig, at] = r;
  if (nsig < 1 || nsig > 8 || at + 64 * nsig > b.length) return 'signatures';
  const sigs = Array.from({ length: nsig }, (_, i) => b.subarray(at + 64 * i, at + 64 * i + 64));
  at += 64 * nsig;
  const message = b.subarray(at);
  if (b[at] & 0x80) return 'versioned tx';
  const header = { required: b[at], roSigned: b[at + 1], roUnsigned: b[at + 2] };
  if (header.required !== nsig) return 'signature count does not match the header';
  at += 3;
  if (!(r = shortvec(b, at))) return 'keys';
  let nkeys; [nkeys, at] = r;
  if (nkeys < nsig || nkeys > 64 || at + 32 * nkeys + 32 > b.length) return 'keys';
  const keys = Array.from({ length: nkeys }, (_, i) => b.subarray(at + 32 * i, at + 32 * i + 32));
  at += 32 * nkeys;
  const blockhash = b.subarray(at, at + 32);
  at += 32;
  if (!(r = shortvec(b, at))) return 'instructions';
  let nix; [nix, at] = r;
  if (nix < 1 || nix > 16) return 'instructions';
  const ixs = [];
  for (let i = 0; i < nix; i++) {
    if (at >= b.length) return 'instructions';
    const prog = b[at++];
    if (!(r = shortvec(b, at))) return 'instructions';
    let na; [na, at] = r;
    if (at + na > b.length) return 'instructions';
    const accounts = Array.from(b.subarray(at, at + na));
    at += na;
    if (!(r = shortvec(b, at))) return 'instructions';
    let nd; [nd, at] = r;
    if (at + nd > b.length) return 'instructions';
    const data = b.subarray(at, at + nd);
    at += nd;
    if (prog >= nkeys || accounts.some((x) => x >= nkeys)) return 'instruction key index';
    ixs.push({ program: keys[prog], accounts: accounts.map((x) => keys[x]), data });
  }
  if (at !== b.length) return 'trailing bytes';
  return { nsig, sigs, message, header, keys, blockhash, ixs };
}
const pkBuf = (x) => (x instanceof PublicKey ? x.toBuffer() : typeof x === 'string' ? new PublicKey(x).toBuffer() : Buffer.from(x));
const eq = (a, b) => Buffer.from(a).equals(pkBuf(b));
const CB = new PublicKey(COMPUTE_BUDGET).toBuffer();
/** The instructions of `tx` other than one leading ComputeBudget SetComputeUnitLimit(units), allowed only when the
 *  config sets computeUnitLimit (the phone's PhoneTx adds exactly that). Null (reason in why[0]) on any other CB ix. */
function mainIxs(tx, units, why) {
  const out = [];
  for (const ix of tx.ixs) {
    if (Buffer.from(ix.program).equals(CB)) {
      if (units == null || out.length || ix.data.length !== 5 || ix.data[0] !== 2 || ix.data.readUInt32LE(1) !== units) { why.push('unexpected ComputeBudget instruction'); return null; }
      continue;
    }
    out.push(ix);
  }
  return out;
}

/** A 0x05 frame: exactly 1 signature (this phone's session key, which pays), legacy, verifying over the message, one
 *  submit_input instruction to the configured program with the IDL data length (plus SetComputeUnitLimit first, only
 *  when the config sets computeUnitLimit). Returns {start, slot, sig} when fine, else the reason (nothing else is
 *  forwarded to the ER). */
export function checkInputTx(raw, sessionB58, prog, opts = {}) {
  const tx = parseTx(raw);
  if (typeof tx === 'string') return tx;
  if (tx.nsig !== 1) return 'signatures';
  if (!eq(tx.keys[0], sessionB58)) return 'fee payer is not the session key';
  const why = [];
  const ixs = mainIxs(tx, opts.computeUnitLimit ?? null, why);
  if (!ixs) return why[0];
  if (ixs.length !== 1) return 'exactly one instruction expected';
  const ix = ixs[0];
  if (!eq(ix.program, prog)) return 'does not call the program';
  if (ix.data.length !== SUBMIT_INPUT_LEN || !ix.data.subarray(0, 8).equals(IX_SUBMIT_INPUT)) return 'not a submit_input instruction';
  if (!edOk(opts.sessionKey ?? edKey(pkBuf(sessionB58)), tx.message, tx.sigs[0])) return 'signature does not verify';
  return { start: ix.data.readUInt32LE(9), slot: ix.data[8], sig: bs58(tx.sigs[0]) };
}

/** The phone's signed join_lobby reply: legacy, paid + signed (1 signature, verifying) by the session key, one
 *  join_lobby to the configured program for the slot the relay asked and this wallet. Null when fine, else why. */
export function checkJoinTx(raw, { session, wallet, prog, slot, computeUnitLimit = null }) {
  const tx = parseTx(raw);
  if (typeof tx === 'string') return tx;
  if (tx.nsig !== 1) return 'signatures';
  if (!eq(tx.keys[0], session)) return 'fee payer is not the session key';
  const why = [];
  const ixs = mainIxs(tx, computeUnitLimit, why);
  if (!ixs) return why[0];
  if (ixs.length !== 1) return 'exactly one instruction expected';
  const ix = ixs[0];
  if (!eq(ix.program, prog)) return 'does not call the program';
  if (ix.data.length !== JOIN_LOBBY_LEN || !ix.data.subarray(0, 8).equals(IX_JOIN_LOBBY)) return 'not a join_lobby instruction';
  if (ix.data[8] !== slot) return `join_lobby is for slot ${ix.data[8]}, the relay asked for ${slot}`;
  if (!eq(ix.data.subarray(10, 42), wallet)) return 'join_lobby names another wallet';
  if (!ix.accounts.length || !eq(ix.accounts[0], session)) return 'join_lobby player is not the session key';
  if (!edOk(edKey(pkBuf(session)), tx.message, tx.sigs[0])) return 'signature does not verify';
  return null;
}

/** The phone's signed create_session reply: one create_session_v2 (session.ts layout: token, session_signer, fee_payer,
 *  authority, target_program, system) to the session program, no other instruction; signer = `session`, authority =
 *  this wallet, target = the configured program, token = its PDA; the session signer's signature verifies (and the
 *  wallet's, when the tx carries a non-zero one). Null when fine, else why. */
export function checkCreateTx(raw, { sessionProgram, prog, wallet, session }) {
  const tx = parseTx(raw);
  if (typeof tx === 'string') return tx;
  const why = [];
  const ixs = mainIxs(tx, null, why);
  if (!ixs) return why[0];
  if (ixs.length !== 1) return 'exactly one instruction expected';
  const ix = ixs[0];
  if (!eq(ix.program, sessionProgram)) return 'does not call the session program';
  if (ix.data.length < 8 || !ix.data.subarray(0, 8).equals(Buffer.from(S.IX_CREATE_SESSION_V2))) return 'not a create_session_v2 instruction';
  if (ix.accounts.length < 6) return 'create_session_v2 accounts';
  const [token, signer, , authority, target] = ix.accounts;
  if (!eq(signer, session)) return 'session signer is not the announced session key';
  if (!eq(authority, wallet)) return 'authority is not this wallet';
  if (!eq(target, prog)) return 'target program is not the configured program';
  const pda = S.sessionTokenV2Pda(new PublicKey(pkBuf(sessionProgram)), new PublicKey(pkBuf(prog)), new PublicKey(pkBuf(session)), new PublicKey(pkBuf(wallet)));
  if (!eq(token, pda)) return 'session token is not the PDA of this session + wallet';
  const sigOf = (pk) => { const i = tx.keys.findIndex((k) => eq(k, pk)); return i >= 0 && i < tx.nsig ? tx.sigs[i] : null; };
  const ss = sigOf(session);
  if (!ss || !edOk(edKey(pkBuf(session)), tx.message, ss)) return 'session signature missing or does not verify';
  const ws = sigOf(wallet);
  if (ws && ws.some((x) => x !== 0) && !edOk(edKey(pkBuf(wallet)), tx.message, ws)) return 'wallet signature does not verify';
  return null;
}

/** Client IP: the socket peer; X-Forwarded-For (its right-most entry, the one our proxy appended) only with trustProxy
 *  and only from a loopback peer. */
export function clientIp(req, trustProxy = false) {
  const norm = (a) => String(a ?? '').replace(/^::ffff:/, '');
  const peer = norm(req.socket?.remoteAddress);
  const loop = peer === '::1' || peer.startsWith('127.');
  const xff = req.headers?.['x-forwarded-for'];
  if (trustProxy && loop && typeof xff === 'string') {
    const last = norm(xff.split(',').pop().trim());
    if (isIP(last)) return last;
  }
  return peer;
}

// ---- N2 / N4 accounting -------------------------------------------------------------------------------------------
export const COUNTERS = ['unique', 'resent', 'identicalResend', 'ok', 'ahead', 'behind', 'session', 'badSlot', 'otherErr', 'timeout', 'refused', 'busy'];
const HLO = -16, HHI = 16;
const newStats = () => ({ ...Object.fromEntries(COUNTERS.map((n) => [n, 0])), hist: { ok: new Array(HHI - HLO + 3).fill(0), oow: new Array(HHI - HLO + 3).fill(0) } });
const histAdd = (arr, d) => { arr[d < HLO ? 0 : d > HHI ? arr.length - 1 : d - HLO + 1]++; };
/** Histogram as {label: n} for the non-empty buckets ("under" < -16, "-16" … "16", "over" > 16). */
export function histView(arr) {
  const o = {};
  arr.forEach((n, i) => { if (n) o[i === 0 ? 'under' : i === arr.length - 1 ? 'over' : String(i - 1 + HLO)] = n; });
  return o;
}
const statsView = (s) => ({ ...Object.fromEntries(COUNTERS.map((n) => [n, s[n]])), hist: { ok: histView(s.hist.ok), outOfWindow: histView(s.hist.oow) } });

class Refuse extends Error { constructor(code, why) { super(why); this.code = code; } }

/** er / base: injectable Connection-like objects (getLatestBlockhash, getAccountInfo, getSignatureStatuses,
 *  sendRawTransaction, getBalance, requestAirdrop); default: web3.js Connections from cfg.rollup. `now` (ms) is used
 *  for session-token validity only. */
export async function startMobileRelay({ cfg, chain, er = null, base = null, port = 8788, host = '127.0.0.1', log = console.log, airdropLocal = false, gas = null, limits = {}, trustProxy = false, now = Date.now }) {
  const r = cfg.rollup, c = r.p2;
  const L = { ...DEFAULT_LIMITS, ...(cfg.relayLimits ?? {}), ...limits };
  er ??= new Connection(r.erHttp, { commitment: r.commitment ?? 'processed', wsEndpoint: r.erWs ?? undefined });
  base ??= new Connection(r.baseHttp, { commitment: 'confirmed' });
  const prog = new PublicKey(cfg.addresses.program);
  const arena = cfg.addresses.arena ? new PublicKey(cfg.addresses.arena) : PublicKey.findProgramAddressSync([Buffer.from('arena'), Buffer.from([c.arenaId])], prog)[0];
  const world = cfg.addresses.world ? new PublicKey(cfg.addresses.world) : PublicKey.findProgramAddressSync([Buffer.from('world'), arena.toBytes()], prog)[0];
  const sessionProgram = new PublicKey(cfg.session.programId);
  const cuLimit = r.computeUnitLimit ?? null;
  const conns = new Set();
  const ipConns = new Map(), ipJoins = new Map();
  let joinsActive = 0;
  let erBh = null, baseBh = null, seq = 0, askIds = 0;
  const pending = new Map(); // sig → { c, txids, at, start, rec }
  const G = newStats();
  const send = (k, o) => k.ws.sendText(JSON.stringify(o));
  const fail = (k, code, why) => send(k, { t: 'err', code, why });
  const refreshBh = async () => {
    try { erBh = (await er.getLatestBlockhash(r.commitment ?? 'processed')).blockhash; } catch (e) { log(`[mrelay] er blockhash: ${e.message}`); }
    try { baseBh = (await base.getLatestBlockhash('confirmed')).blockhash; } catch (e) { log(`[mrelay] base blockhash: ${e.message}`); }
    for (const k of conns) if (k.hello) send(k, { t: 'bh', er: erBh, base: baseBh });
  };
  await refreshBh();
  const timers = [setInterval(refreshBh, 5000)];
  chain.subscribe('$world');

  const ev = (k, stage, extra = {}) => { send(k, { t: 'chain', ev: { type: 'join', stage, ...extra } }); log(`[mrelay] ${k.id} ${stage} ${JSON.stringify(extra)}`); };
  const readEr = async (pk) => { try { const a = await er.getAccountInfo(pk, r.commitment ?? 'processed'); return a ? new Uint8Array(a.data) : null; } catch { return null; } };
  // the Arena account is shared by every waiting phone: one read per ~150 ms at most (fresh = bypass the cache)
  let arenaCache = { at: 0, p: null };
  const readArena = (fresh = false) => {
    if (fresh || !arenaCache.p || Date.now() - arenaCache.at > 150) arenaCache = { at: Date.now(), p: readEr(arena) };
    return arenaCache.p;
  };
  const ask = (k, o) => {
    if (k.closed) return Promise.resolve({ err: 'connection closed' });
    if (k.askCount >= L.maxAsksPerConn) throw new Refuse('busy', 'Too many signing requests on this connection. Reconnect to try again.');
    if (k.asks.size) throw new Refuse('busy', 'a signing request is already open');
    k.askCount++;
    return new Promise((res) => {
      const id = ++askIds; // unique across connections: a late reply from an old socket cannot answer a new ask
      const timer = setTimeout(() => { if (k.asks.delete(id)) res({ err: `phone did not sign in ${Math.round(L.askTimeoutMs / 1000)} s` }); }, L.askTimeoutMs);
      k.asks.set(id, (v) => { clearTimeout(timer); res(v); });
      send(k, { t: 'sign', id, ...o });
    });
  };
  const confirm = async (conn, sig, ms, need = null) => {
    const t0 = Date.now();
    while (Date.now() - t0 < ms) {
      const s = (await conn.getSignatureStatuses([sig])).value[0];
      if (s && s.err) return { ok: false, err: s.err };
      if (s && s.confirmationStatus && (!need || s.confirmationStatus === need || s.confirmationStatus === 'finalized')) return { ok: true };
      await sleep(300);
    }
    return { ok: false, err: 'timeout' };
  };
  const sendSigned = async (conn, raw, retryMs) => {
    const t0 = Date.now();
    for (;;) {
      try { return await conn.sendRawTransaction(raw, { skipPreflight: false, maxRetries: 3 }); } catch (e) {
        if (!/pending|cloner|AccountNotFound|Blockhash/i.test(String(e.message)) || Date.now() - t0 > retryMs) throw e;
        await sleep(400);
      }
    }
  };
  // join permits (global and per IP) cover only the relay's own chain work (token reads, sending + confirming the
  // phone's signed txs); never a wait on the phone (an ask) or on the lobby
  const permit = async (k) => {
    const t0 = Date.now();
    while (joinsActive >= L.maxJoinsGlobal || (ipJoins.get(k.ip) ?? 0) >= L.maxJoinsPerIp) {
      if (k.closed) throw new Refuse('busy', 'closed');
      if (Date.now() - t0 > L.joinQueueMs) throw new Refuse('busy', 'The relay is busy. Try again in a few seconds.');
      await sleep(100);
    }
    joinsActive++; ipJoins.set(k.ip, (ipJoins.get(k.ip) ?? 0) + 1);
    let done = false;
    return () => { if (done) return; done = true; joinsActive--; const n = (ipJoins.get(k.ip) ?? 1) - 1; if (n > 0) ipJoins.set(k.ip, n); else ipJoins.delete(k.ip); };
  };
  const withPermit = async (k, fn) => { const rel = await permit(k); try { return await fn(); } finally { rel(); } };

  // one joined player connection per session key and per wallet: a newer join replaces the older connection
  const sessionOwner = new Map(), walletOwner = new Map();
  const replace = (o) => { log(`[mrelay] ${o.id} replaced by a newer connection`); fail(o, 'replaced', 'This account joined from another connection, so this one was closed.'); o.ws.close(1008, 'replaced'); };
  const claimKey = (map, key, k) => { const o = map.get(key); if (o && o !== k && !o.closed) replace(o); map.set(key, k); };
  const claim = (k) => { claimKey(sessionOwner, k.session, k); claimKey(walletOwner, k.wallet, k); };
  const release = (k) => { if (sessionOwner.get(k.session) === k) sessionOwner.delete(k.session); if (walletOwner.get(k.wallet) === k) walletOwner.delete(k.wallet); };
  const owns = (k) => sessionOwner.get(k.session) === k && walletOwner.get(k.wallet) === k;
  const switchSession = (k, next, nextKey) => {
    log(`[mrelay] ${k.id} session rotated ${k.session} → ${next}`);
    if (sessionOwner.get(k.session) === k) sessionOwner.delete(k.session);
    k.session = next; k.sessionKey = edKey(nextKey); k.tok = null;
    claimKey(sessionOwner, next, k);
  };

  const tokenOf = async (k) => {
    const token = S.sessionTokenV2Pda(sessionProgram, prog, new PublicKey(k.session), new PublicKey(k.wallet));
    let acc;
    try { acc = await base.getAccountInfo(token, 'confirmed'); } catch { return { token, exists: false, t: null, error: true }; }
    return { token, exists: !!acc, t: acc ? S.decodeSessionTokenV2(new Uint8Array(acc.data)) : null };
  };
  const valid = (k, t, margin) => t && t.sessionSigner.equals(new PublicKey(k.session)) && t.authority.equals(new PublicKey(k.wallet)) && t.targetProgram.equals(prog) && !S.isExpired(t, Math.floor(now() / 1000) + margin);
  const setTok = (k, t) => { k.tok = { validUntil: Number(t.validUntil), checkedAt: now() }; };
  /** 0x05 gate: a token established by a join on this connection, unexpired; re-read at most every tokenRecheckMs
   *  (in the background: inputs keep flowing on the cached validity meanwhile). */
  const inputSessionWhy = (k) => {
    const t = k.tok;
    if (!t) return 'no session token on this connection';
    if (now() / 1000 >= t.validUntil) return 'session expired';
    if (now() - t.checkedAt > L.tokenRecheckMs && !k.tokReading) {
      k.tokReading = true;
      const session = k.session;
      tokenOf(k).then((cur) => {
        if (k.session !== session) return;
        if (cur.error) { if (k.tok) k.tok.checkedAt = now(); return; } // RPC trouble: keep the cached validity
        if (valid(k, cur.t, 0)) setTok(k, cur.t); else { k.tok = null; log(`[mrelay] ${k.id} session token gone or invalid`); }
      }).finally(() => { k.tokReading = false; });
    }
    return null;
  };

  /** rollup.ts ensureSession: reuse a token with > 15 min left (0 when the wallet already holds a slot: its signer owns
   *  the slot's InputBuf); else ask the phone for a create (rotation, i.e. a new session key, is the phone's decision:
   *  it reads the token PDA over its own RPC), check it, send it; a token that landed although unconfirmed is adopted. */
  async function ensureSession(k, seated) {
    const wallet = new PublicKey(k.wallet);
    let cur = await withPermit(k, () => tokenOf(k));
    if (valid(k, cur.t, seated ? 0 : 900)) { setTok(k, cur.t); ev(k, 'session', { state: 'reused', token: cur.token.toBase58(), keep: seated }); return; }
    if (airdropLocal) {
      await withPermit(k, async () => {
        const bal = await base.getBalance(wallet).catch(() => 0);
        if (bal < 5e7) { const s = await base.requestAirdrop(wallet, 2e9); await confirm(base, s, 30000); ev(k, 'airdrop', { lamports: 2e9 }); }
      });
    }
    if (gas) {
      await withPermit(k, async () => {
        const bal = await base.getBalance(wallet).catch(() => -1);
        const g = await gas.maybeFund(k.wallet, k.ip, bal);
        if (g.sig) { await confirm(base, g.sig, 30000); ev(k, 'gas', { lamports: g.lamports }); }
        else if (g.why !== 'has SOL') ev(k, 'gas', { skipped: g.why });
      });
    }
    const landed = async (state, sig) => {
      for (let i = 0; i < 5 && !valid(k, cur.t, 0); i++) { await sleep(400); cur = await tokenOf(k); }
      if (valid(k, cur.t, 0)) setTok(k, cur.t);
      ev(k, 'session', { state, token: cur.token.toBase58(), sig });
      send(k, { t: 'session', state, session: k.session, token: cur.token.toBase58(), sig: sig ?? null });
    };
    for (let attempt = 0; attempt < 3; attempt++) {
      ev(k, 'session', { state: 'creating' });
      const a = await ask(k, { kind: 'create_session' }); // no permit held while the phone signs
      if (a.err) { ev(k, 'session', { state: 'failed', why: a.err }); throw new Refuse('session', 'phone did not sign the session: ' + a.err); }
      const raw = typeof a.tx === 'string' ? Buffer.from(a.tx, 'base64') : Buffer.alloc(0);
      const next = typeof a.session === 'string' && a.session ? a.session : k.session;
      const nextKey = b58decode(next, 32);
      if (!nextKey) throw new Refuse('signed', 'create_session: bad session key');
      const why = checkCreateTx(raw, { sessionProgram, prog, wallet, session: nextKey });
      if (why) { log(`[mrelay] ${k.id} create_session refused: ${why}`); throw new Refuse('signed', 'create_session: ' + why); }
      const rotating = next !== k.session;
      if (rotating) {
        // A6: the new key must also prove itself over this connection's nonce (hello layout with the NEW session)
        const ss = b58decode(a.sessionSig, 64);
        if (!ss || !edOk(edKey(nextKey), helloMessage(k.nonce, b58decode(k.wallet, 32), nextKey), ss)) {
          log(`[mrelay] ${k.id} create_session refused: rotation without a valid sessionSig`);
          throw new Refuse('signed', "create_session: the new session key did not sign this connection's nonce (sessionSig)");
        }
      }
      let sig = null, res = { ok: false, err: 'not sent' };
      try {
        await withPermit(k, async () => { sig = await sendSigned(base, raw, 5000); res = await confirm(base, sig, 60000, 'confirmed'); });
      } catch (e) { if (e instanceof Refuse) throw e; res = { ok: false, err: e.message }; }
      // A6: k.session switches to the new key only after THIS connection's send of the create confirmed
      if (res.ok) { if (rotating) switchSession(k, next, nextKey); cur = await tokenOf(k); await landed('active', sig); return; }
      ev(k, 'session', { state: 'error', why: typeof res.err === 'string' ? res.err : JSON.stringify(res.err) });
      // adopt only a token for the CURRENT session key (proven by hello, or by a confirmed create of ours)
      cur = await tokenOf(k);
      if (valid(k, cur.t, 300)) { await landed('adopted', sig); return; }
      await refreshBh();
    }
    throw new Refuse('session', 'session could not be created');
  }

  async function join(k, m) {
    const me = new PublicKey(k.wallet);
    // a new join starts from nothing: no World stream, no seat, no token until this join establishes them again
    k.joined = false; k.slot = null; k.tok = null;
    k.spectator = !!m.spectate;
    if (k.spectator) release(k); else claim(k);
    const explicit = Number.isInteger(m.slot) && m.slot >= 0;
    if (explicit && m.slot >= P2.N_SLOTS) throw new Refuse('bad', `slot must be 0..${P2.N_SLOTS - 1}`);
    let wantMatch = null;
    if (typeof m.match === 'string' && m.match) {
      if (!/^[0-9a-f]{32}$/i.test(m.match)) throw new Refuse('bad', 'match must be 16 bytes (32 hex)');
      wantMatch = PublicKey.findProgramAddressSync([Buffer.from('match'), Buffer.from(m.match, 'hex')], prog)[0];
      ev(k, 'waitingMatch', { match: wantMatch.toBase58() });
    }
    const ours = (x) => !x.matchAccount.equals(PublicKey.default) && (!wantMatch || x.matchAccount.equals(wantMatch));
    const preRaw = await readArena(true);
    // B1: a gated (AI-agent) arena is watch-only for phones; refused before any wallet prompt
    if (!m.spectate && gateModeOf(preRaw) === GATED) throw new Refuse('gated', GATED_WHY);
    const pre = preRaw ? P2.decodeArena(preRaw, c) : null;
    const seated = !!pre && pre.wallets.some((w) => w.equals(me)) && (pre.status === c.arenaStatus.lobby || pre.status === c.arenaStatus.running);
    // a spectator signs nothing: no session, no wallet prompt (M2 Watch)
    if (!m.spectate) await ensureSession(k, seated);
    const t0 = Date.now();
    let a = null, slot = null, announced = false;
    // A12 lobby host: a player waiting here is the demand signal (/status waitingLobby); cleared on every exit
    if (!m.spectate) k.waitingLobby = true;
    try {
      for (;;) {
        if (k.closed) return;
        const d = await readArena();
        a = d ? P2.decodeArena(d, c) : null;
        if (a) {
          const live = ours(a);
          const mine = a.wallets.findIndex((w) => w.equals(me));
          if (!m.spectate && mine >= 0 && live && (a.status === c.arenaStatus.lobby || a.status === c.arenaStatus.running)) { slot = mine; ev(k, 'alreadyJoined', { slot }); break; }
          if (a.status === c.arenaStatus.lobby && live) break;
          if ((m.spectate || m.full) && a.status === c.arenaStatus.running && live) { slot = 255; ev(k, 'missedLobby', {}); break; }
          if (!announced) { announced = true; ev(k, 'waitingLobby', { arenaStatus: a.status }); }
        }
        if (Date.now() - t0 > (c.lobbyTimeoutMs ?? 900000)) throw new Refuse('timeout', 'lobby did not open');
        await sleep(c.watchMs ?? 250);
      }
    } finally { k.waitingLobby = false; }
    const matchPk = a.matchAccount;
    ev(k, 'lobbyOpen', { match: matchPk.toBase58(), humanMask: a.humanMask });
    const readMatch = async () => { const d = await readEr(matchPk); return d ? P2.decodeMatch(d, c) : null; };
    if (m.spectate) slot = 255;
    let finalists = null;
    if (slot === null) {
      {
        for (let attempt = 0; slot === null; attempt++) {
          let want = explicit ? m.slot : null;
          if (want === null) {
            if (!finalists) {
              let mm = await readMatch();
              while (!mm || mm.roundTargets[0] === 0) {
                if (k.closed) return;
                if (Date.now() - t0 > (c.lobbyTimeoutMs ?? 900000)) throw new Refuse('timeout', 'match not readable');
                await sleep(c.watchMs ?? 250); mm = await readMatch();
              }
              finalists = await P2.syntheticFinalists(mm.matchId, mm.playerCount, mm.roundTargets);
              ev(k, 'finalists', { finalists });
            }
            want = P2.pickSlot(finalists, a.humanMask);
            if (want === null) throw new Refuse('full', 'The arena is full. You can watch this match.');
          }
          // B1: re-checked right before every join_lobby ask (set_gate can flip the arena between matches)
          if (gateModeOf(await readArena(true)) === GATED) throw new Refuse('gated', GATED_WHY);
          const s = await ask(k, { kind: 'join_lobby', slot: want, er: erBh });
          if (s.err) throw new Refuse('join', 'phone refused join_lobby: ' + s.err);
          const raw = typeof s.tx === 'string' ? Buffer.from(s.tx, 'base64') : Buffer.alloc(0);
          const why = checkJoinTx(raw, { session: k.session, wallet: k.wallet, prog, slot: want, computeUnitLimit: cuLimit });
          if (why) { log(`[mrelay] ${k.id} join_lobby refused: ${why}`); throw new Refuse('signed', 'join_lobby: ' + why); }
          let res;
          try {
            res = await withPermit(k, async () => { const sig = await sendSigned(er, raw, c.joinRetryMs ?? 10000); const x = await confirm(er, sig, 15000); x.sig = sig; return x; });
          } catch (e) { if (e instanceof Refuse) throw e; res = { ok: false, err: e.message }; }
          if (res.ok) { slot = want; ev(k, 'lobbyJoined', { slot, sig: res.sig }); break; }
          const d = await readArena(true);
          a = d ? P2.decodeArena(d, c) : a;
          const mine = a ? a.wallets.findIndex((w) => w.equals(me)) : -1;
          if (mine >= 0) { slot = mine; break; }
          const code = P2.customCode(res.err);
          if (code === (c.errors?.slotTaken ?? 6023)) {
            // B1: never walk into the free seats of a gated lobby
            if (gateModeOf(d) === GATED) throw new Refuse('gated', GATED_WHY);
            if (!explicit && attempt < 12) { ev(k, 'slotTaken', { slot: want }); continue; }
          }
          if (code != null) throw new Refuse(code, errorText(code) ?? `join_lobby failed (program error ${code})`);
          throw new Refuse('join', 'join_lobby failed: ' + JSON.stringify(res.err));
        }
      }
    }
    for (;;) {
      if (k.closed) return;
      if (a && a.status === c.arenaStatus.running) break;
      if (a && a.status !== c.arenaStatus.lobby) throw new Refuse('join', 'arena left the lobby without starting');
      if (Date.now() - t0 > (c.startTimeoutMs ?? 900000)) throw new Refuse('timeout', 'start timeout');
      await sleep(c.watchMs ?? 250);
      const d = await readArena();
      a = d ? P2.decodeArena(d, c) : a;
    }
    const mm = await readMatch();
    let fin;
    if (m.full) fin = mm ? Array.from({ length: mm.playerCount }, (_, i) => i) : [];
    else {
      fin = mm ? mm.slotStates.map((st, i) => (st === c.slotState.alive ? i : -1)).filter((i) => i >= 0) : [];
      if (!fin.length && finalists) fin = finalists;
      if (slot !== 255 && fin.length && !fin.includes(slot)) { ev(k, 'notFinalist', { slot }); slot = 255; }
    }
    const roster = fin.map((s) => ({ slot: s, kind: (a.humanMask >> s) & 1 ? 'human' : 'bot', name: s === slot ? m.name : undefined }));
    let coreVersion = 0, worldMap;
    const b64 = chain.latestWorldBase64();
    if (b64) { const v = Buffer.from(b64, 'base64'); coreVersion = v.readUInt32LE(4); if (v.length > 64 + 7) worldMap = MAP_NAMES[v[64 + 7]]; }
    const map = m.full ? (worldMap ?? 'Lobby') : (r.join?.map ?? 'CrumbleShelf');
    k.joined = true;
    k.slot = slot;
    send(k, { t: 'joined', ok: true, slot, spectator: k.spectator, arena: arena.toBase58(), map, rate: r.join?.rate ?? 30, coreVersion, roster, world: world.toBase58(), match: matchPk.toBase58() });
    log(`[mrelay] ${k.id} joined slot ${slot}${k.spectator ? ' (spectator)' : ''} match ${matchPk.toBase58()} (${Math.round((Date.now() - t0) / 1000)} s)`);
  }

  // ---- signed inputs → ER (fire and forget) + confirmation polling → 0x83, with per-batch accounting (N2 / N4)
  const bump = (k, n) => { G[n]++; if (k) k.stats[n]++; };
  const confirmTo = (k, txids, code) => { if (conns.has(k)) for (const t of txids) k.ws.sendBinary(confirmFrame(t, code, chain.latestTick())); };
  const settle = (sig, p, code) => {
    pending.delete(sig);
    p.c.pending--;
    const tick = chain.latestTick();
    const d = p.start - tick;
    const name = code === 0 ? 'ok' : code === 2 ? (p.start > tick ? 'ahead' : 'behind') : code === 5 ? 'session' : code === 3 ? 'badSlot' : code === 4 ? 'timeout' : 'otherErr';
    bump(p.c, name);
    if (code === 0) { histAdd(G.hist.ok, d); histAdd(p.c.stats.hist.ok, d); }
    if (code === 2) { histAdd(G.hist.oow, d); histAdd(p.c.stats.hist.oow, d); }
    p.rec.sigs.set(sig, code);
    confirmTo(p.c, p.txids, code);
  };
  timers.push(setInterval(async () => {
    if (!pending.size) return;
    const t = Date.now();
    for (const [sig, p] of pending) if (t - p.at > (r.confirmTimeoutMs ?? 5000) + 2000) settle(sig, p, 4); // RPC trouble
    const sigs = [...pending.keys()].slice(0, 256);
    if (!sigs.length) return;
    let st;
    try { st = (await er.getSignatureStatuses(sigs)).value; } catch { return; }
    sigs.forEach((sig, i) => {
      const p = pending.get(sig);
      if (!p) return;
      const s = st[i];
      let code = null;
      if (s && (s.err || s.confirmationStatus)) code = statusOf(s.err, c.errors);
      else if (Date.now() - p.at > (r.confirmTimeoutMs ?? 5000)) code = 4;
      if (code !== null) settle(sig, p, code);
    });
  }, r.confirmPollMs ?? 50));

  const refuseInput = (k, txid, why, status = ST_REFUSED) => {
    bump(k, status === ST_BUSY ? 'busy' : 'refused');
    k.ws.sendBinary(confirmFrame(txid, status, chain.latestTick()));
    if (!k.badLogged) { k.badLogged = true; log(`[mrelay] ${k.id} input refused (${status}): ${why} (logged once per connection)`); }
  };
  function onInput(k, b) {
    const txid = b.readUInt32LE(1);
    const raw = b.subarray(5);
    // token bucket (the cheapest check first)
    const t = Date.now();
    k.bucket = Math.min(L.inputBurst, k.bucket + ((t - k.bucketAt) / 1000) * L.inputRatePerSec);
    k.bucketAt = t;
    if (k.bucket < 1) return refuseInput(k, txid, 'input rate', ST_BUSY);
    k.bucket -= 1;
    if (k.spectator) return refuseInput(k, txid, 'spectator');
    if (!k.joined || !Number.isInteger(k.slot) || k.slot < 0 || k.slot >= P2.N_SLOTS) return refuseInput(k, txid, 'not joined to a seat');
    if (!owns(k)) return refuseInput(k, txid, 'another connection holds this session / wallet');
    const sw = inputSessionWhy(k);
    if (sw) return refuseInput(k, txid, sw);
    const chk = checkInputTx(raw, k.session, prog, { sessionKey: k.sessionKey, computeUnitLimit: cuLimit });
    if (typeof chk === 'string') return refuseInput(k, txid, chk);
    if (chk.slot !== k.slot) return refuseInput(k, txid, `submit_input for slot ${chk.slot}, joined slot ${k.slot}`);
    const { start, sig } = chk;
    let rec = k.batches.get(start);
    const seen = rec ? rec.sigs.has(sig) : false;
    if (seen) {
      // N2: a byte-identical resend (same blockhash; Ed25519 is deterministic) can never land a second time
      bump(k, 'identicalResend');
      const p = pending.get(sig);
      if (p) { p.txids.push(txid); return; } // answered together with the original
      const code = rec.sigs.get(sig);
      if (code !== 4) return confirmTo(k, [txid], code); // the chain's answer for these bytes is already known
      // a timed-out tx may simply have been dropped: forwarding the same bytes again is legitimate
    }
    if (k.pending >= L.maxPendingPerConn || pending.size >= L.maxPendingGlobal) return refuseInput(k, txid, 'pending cap', ST_BUSY);
    if (!seen) {
      if (!rec) {
        rec = { sigs: new Map() };
        k.batches.set(start, rec);
        if (k.batches.size > L.maxBatchRecords) k.batches.delete(k.batches.keys().next().value);
        bump(k, 'unique');
      } else bump(k, 'resent');
    }
    rec.sigs.set(sig, null);
    pending.set(sig, { c: k, txids: [txid], at: Date.now(), start, rec });
    k.pending++;
    er.sendRawTransaction(raw, { skipPreflight: true, maxRetries: 0 }).catch(() => { /* the status poll reports it */ });
  }

  let lastTick = -1, lastAt = Date.now();
  const short = (s) => COUNTERS.filter((n) => s[n]).map((n) => `${n}=${s[n]}`).join(' ');
  timers.push(setInterval(() => {
    const t = chain.latestTick(), tn = Date.now();
    const tps = lastTick >= 0 && t > lastTick ? ((t - lastTick) * 1000 / (tn - lastAt)).toFixed(1) : '-';
    lastTick = t; lastAt = tn;
    if (conns.size) log(`[mrelay] tick ${t} chain ${tps} ticks/s clients ${conns.size} pending ${pending.size} inputs [${short(G)}] ok(start-tick) ${JSON.stringify(histView(G.hist.ok))} 6020(start-tick) ${JSON.stringify(histView(G.hist.oow))}`);
  }, 10000));

  const worldBuf = new Uint8Array(1 << 18);
  timers.push(setInterval(() => {
    const n = chain.drainWorlds(worldBuf, 64);
    const dv = new DataView(worldBuf.buffer);
    for (let at = 0; at < n;) {
      const len = dv.getUint32(at, true);
      const view = worldBuf.subarray(at + 16, at + 16 + len);
      at += 16 + len;
      const frame = accFrame(OP.NOTIFY, ++seq, viewToWorldAcc(view));
      for (const k of conns) if (k.joined) sendWorld(k, frame);
    }
    try { JSON.parse(chain.drainEvents()); } catch { /* the bundle's own events: not forwarded */ }
  }, 10));

  // backpressure: World / get frames are dropped for a connection whose socket has > 256 KB queued; > 1 MB closes it
  let worldDropped = 0;
  function sendWorld(k, frame) {
    const bp = backpressure(k.ws.socket?.writableLength ?? 0, L);
    if (bp === 'close') { log(`[mrelay] ${k.id} closed: not reading (${k.ws.socket.writableLength} B queued)`); k.ws.socket.destroy(); return; }
    if (bp === 'drop') { worldDropped++; k.worldDropped = (k.worldDropped ?? 0) + 1; return; }
    k.ws.sendBinary(frame);
  }
  const takeToken = (k, name, rate, burst) => {
    const t = Date.now(), b = k[name] ?? { n: burst, at: t };
    b.n = Math.min(burst, b.n + ((t - b.at) / 1000) * rate); b.at = t; k[name] = b;
    if (b.n < 1) return false;
    b.n -= 1; return true;
  };
  // idle: a hello'd connection that sent nothing for idleMs is closed (the phone pings every second)
  timers.push(setInterval(() => {
    const t = Date.now();
    for (const k of conns) if (k.hello && t - k.lastFrameAt > L.idleMs) { log(`[mrelay] ${k.id} idle`); fail(k, 'idle', 'no frames from the phone'); k.ws.close(1001, 'idle'); }
  }, Math.max(20, Math.min(5000, L.idleMs / 4))));

  let ids = 0;
  /** A12 lobby host demand signal: distinct wallets whose player join is waiting for a lobby right now (spectators and
   *  closed connections never count). Read by tools/keeper/host.ts over loopback; the relay itself opens nothing. */
  const waitingLobby = () => new Set([...conns].filter((k) => k.waitingLobby && !k.closed && !k.spectator).map((k) => k.wallet)).size;
  // /status: counters only (no keys, no IPs)
  const statusJson = () => ({
    v: WIRE_VERSION, clients: conns.size, pending: pending.size, joinsActive, waitingLobby: waitingLobby(), worldDropped, erBh: !!erBh, keys: 'none (MD-04: the phone signs)', gas: gas ? gas.status() : null,
    inputs: statsView(G),
    conns: [...conns].map((k) => ({ id: k.id, hello: k.hello, joined: k.joined, spectator: k.spectator, slot: k.slot ?? null, pending: k.pending, worldDropped: k.worldDropped ?? 0, inputs: statsView(k.stats) })),
  });
  const http = createServer((req, res) => {
    if (req.url === '/status') { res.writeHead(200, { 'content-type': 'application/json' }); res.end(JSON.stringify(statusJson())); return; }
    res.writeHead(404); res.end();
  });
  http.on('upgrade', (req, sock, head) => {
    const ip = ipBucket(clientIp(req, trustProxy)); // per-IP caps: IPv4 address or IPv6 /64
    if (conns.size >= L.maxConns || (ipConns.get(ip) ?? 0) >= L.maxConnsPerIp) {
      sock.end('HTTP/1.1 503 Service Unavailable\r\nConnection: close\r\nContent-Length: 0\r\n\r\n');
      return;
    }
    const ws = upgrade(req, sock, head);
    if (!ws) return;
    const nonce = randomBytes(32);
    const k = { ws, ip, nonce, lastFrameAt: Date.now(), prePings: 0, id: 'p' + ++ids, hello: false, joined: false, spectator: false, closed: false, asks: new Map(), askCount: 0,
      bucket: L.inputBurst, bucketAt: Date.now(), pending: 0, batches: new Map(), stats: newStats(), tok: null };
    conns.add(k);
    ipConns.set(ip, (ipConns.get(ip) ?? 0) + 1);
    log(`[mrelay] ${k.id} connected`);
    const helloTimer = setTimeout(() => { if (!k.hello && !k.closed) { fail(k, 'hello', 'no hello in time'); ws.close(1008, 'hello timeout'); } }, L.helloTimeoutMs);
    const refuseHello = (why) => { log(`[mrelay] ${k.id} hello refused: ${why}`); fail(k, 'hello', why); ws.close(1008, 'hello'); };
    send(k, { t: 'nonce', v: WIRE_VERSION, n: bs58(nonce) });
    ws.on('text', (s) => {
      if (Buffer.byteLength(s) > L.maxTextBytes) return ws.close(1009, 'text frame too big');
      k.lastFrameAt = Date.now();
      let m;
      try { m = JSON.parse(s); } catch { return; }
      if (!m || typeof m !== 'object') return;
      if (m.t === 'ping') {
        if (!k.hello && ++k.prePings > 1) return refuseHello('hello first'); // one ping before hello, no more
        if (!takeToken(k, 'pingBucket', L.pingRatePerSec, L.pingBurst)) return; // over 5/s: no pong
        let rtt = null; try { rtt = JSON.parse(chain.stats()).rttMs ?? null; } catch {}
        return send(k, { t: 'pong', c: m.c, er: rtt });
      }
      if (m.t === 'hello') {
        if (k.hello) return refuseHello('second hello on this connection');
        const h = verifyHello(m, nonce);
        if (typeof h === 'string') return refuseHello(h);
        clearTimeout(helloTimer);
        k.hello = true; k.wallet = h.wallet; k.session = h.session; k.sessionKey = h.key;
        log(`[mrelay] ${k.id} hello v2 wallet ${h.wallet} session ${h.session}`);
        return send(k, { t: 'bh', er: erBh, base: baseBh });
      }
      if (!k.hello) return refuseHello('hello first');
      if (m.t === 'join') {
        if (k.joining) return; // one join per connection at a time (a reconnect resends it)
        k.joining = true;
        join(k, m).catch((e) => { if (!k.closed) fail(k, e instanceof Refuse ? e.code : 'join', e.message); }).finally(() => { k.joining = false; });
        return;
      }
      if (m.t === 'signed') { const f = k.asks.get(m.id); if (f) { k.asks.delete(m.id); f(m.err ? { err: String(m.err) } : { tx: m.tx, session: m.session, sessionSig: m.sessionSig }); } return; }
      if (m.t === 'get' && k.joined) {
        if (!takeToken(k, 'getBucket', L.getRatePerSec, L.getBurst)) return; // over 2/s: ignored
        const b64 = chain.latestWorldBase64();
        if (b64) sendWorld(k, accFrame(OP.POLL, seq, viewToWorldAcc(Buffer.from(b64, 'base64'))));
      }
    });
    ws.on('binary', (b) => {
      if (b.length > L.maxBinaryBytes) return ws.close(1009, 'binary frame too big');
      k.lastFrameAt = Date.now();
      if (!k.hello) return refuseHello('hello first');
      if (b.length < 5 || b[0] !== OP_SIGNED_INPUT) return;
      onInput(k, b);
    });
    ws.on('close', () => {
      k.closed = true; clearTimeout(helloTimer);
      if (k.hello) release(k);
      if (conns.delete(k)) { const n = (ipConns.get(ip) ?? 1) - 1; if (n > 0) ipConns.set(ip, n); else ipConns.delete(ip); }
      for (const [, f] of k.asks) f({ err: 'connection closed' });
      k.asks.clear();
      log(`[mrelay] ${k.id} closed`);
    });
  });
  await new Promise((res) => http.listen(port, host, res));
  return {
    port: http.address().port, status: statusJson, _conns: conns, // _conns: test hook
    close: () => { timers.forEach(clearInterval); for (const k of conns) k.ws.close(); http.close(); },
  };
}

/** The gas tank's payer file: `--fund-from <file>`, else `ARENA_RELAY_FUND_FROM` (the VPS container sets it from
 * compose.env; empty = off). Null = no gas tank. */
export function fundFromOf(argv, env = {}) {
  const i = argv.indexOf('--fund-from');
  const v = (i >= 0 ? argv[i + 1] : env.ARENA_RELAY_FUND_FROM)?.trim();
  return v ? v : null;
}

async function main() {
  const a = process.argv.slice(2);
  const opt = (f, d) => { const i = a.indexOf(f); return i >= 0 ? a[i + 1] : d; };
  const fundFrom = fundFromOf(a, process.env);
  const cfgPath = opt('--config');
  if (!cfgPath) { console.error('relay.mjs --config <json> [--port 8788] [--host 127.0.0.1] [--airdrop-local | --fund-from <payer.json> [--fund-lamports N] [--fund-budget-sol S]] [--trust-proxy] [--max-conns N] [--max-conns-per-ip N]'); process.exit(2); }
  const raw = readFileSync(cfgPath, 'utf8');
  const why = refuseConfig(raw);
  if (why) { console.error(`[mrelay] refused: ${why}`); process.exit(3); }
  const cfg = JSON.parse(raw);
  const airdropLocal = a.includes('--airdrop-local');
  if (airdropLocal && !/^http:\/\/(localhost|127\.0\.0\.1)/.test(cfg.rollup.baseHttp)) { console.error('[mrelay] --airdrop-local needs a local base RPC'); process.exit(2); }
  let gas = null;
  if (fundFrom) {
    if (airdropLocal) { console.error('[mrelay] --fund-from and --airdrop-local are exclusive'); process.exit(2); }
    const payer = Keypair.fromSecretKey(Uint8Array.from(JSON.parse(readFileSync(fundFrom, 'utf8')))); // never logged
    const baseConn = new Connection(cfg.rollup.baseHttp, { commitment: 'confirmed' });
    const lamports = Number(opt("--fund-lamports", 6_000_000));
    const budget = Math.round(Number(opt('--fund-budget-sol', 0.25)) * 1e9);
    if (!(lamports > 0 && lamports <= 20_000_000) || !(budget > 0)) { console.error('[mrelay] --fund-lamports must be 1..20000000, --fund-budget-sol > 0'); process.exit(2); }
    gas = makeGasTank({ lamports, below: Math.floor(lamports * 0.8), budget, send: async (to, n) => {
      const tx = new Transaction().add(SystemProgram.transfer({ fromPubkey: payer.publicKey, toPubkey: new PublicKey(to), lamports: n }));
      tx.feePayer = payer.publicKey; tx.recentBlockhash = (await baseConn.getLatestBlockhash('confirmed')).blockhash; tx.sign(payer);
      return baseConn.sendRawTransaction(tx.serialize());
    } });
    console.log(`[mrelay] gas tank on: ${lamports} lamports per new wallet below ${Math.floor(lamports * 0.8)}, budget ${budget} lamports, payer ${payer.publicKey.toBase58()}`);
  }
  const limits = {};
  if (opt('--max-conns')) limits.maxConns = Number(opt('--max-conns'));
  if (opt('--max-conns-per-ip')) limits.maxConnsPerIp = Number(opt('--max-conns-per-ip'));
  // the bundle runs as a read-only World observer: an in-memory key it never funds or uses to sign
  const mem = new Map();
  globalThis.localStorage = { getItem: (k) => (mem.has(k) ? mem.get(k) : null), setItem: (k, v) => mem.set(k, String(v)), removeItem: (k) => mem.delete(k) };
  const chain = loadBundle(opt('--bundle', DEFAULT_BUNDLE));
  const init = JSON.parse(await chain.init(JSON.stringify(cfg)));
  if (!init.ok) { console.error(`[mrelay] bundle init failed: ${init.error}`); process.exit(1); }
  const relay = await startMobileRelay({ cfg, chain, port: Number(opt('--port', 8788)), host: opt('--host', '127.0.0.1'), airdropLocal, gas, limits, trustProxy: a.includes('--trust-proxy') });
  console.log(`[mrelay] ${cfg.name}: listening ws://${opt('--host', '127.0.0.1')}:${relay.port}/ (wire v${WIRE_VERSION}, no player keys; program ${cfg.addresses.program})`);
  const stop = () => { relay.close(); chain.stop(); process.exit(0); };
  process.on('SIGINT', stop);
  process.on('SIGTERM', stop);
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? '').href) main();
