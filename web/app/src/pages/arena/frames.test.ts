// frames.md v1.1 is additive: the parser reads every line of the gateway's v1.1 fixture
// (services/arena-gateway/schema/examples/frames-v1.1.jsonl, written by the gateway's frames_v11 test) without an
// `invalid`, and the v1 fields of v1 messages keep their meaning.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { parseMessage, worldPlayers, b64bytes } from './frames.ts';
import { Playback, txSeen } from './playback.ts';

const fixture = fileURLToPath(new URL('../../../../../services/arena-gateway/schema/examples/frames-v1.1.jsonl', import.meta.url));
const lines = () => readFileSync(fixture, 'utf8').split('\n').filter((l) => l.trim()).map((l) => JSON.parse(l));

test('v1.1 fixture: no line is invalid; v1 messages keep their v1 fields', () => {
  const ls = lines();
  assert.ok(ls.length >= 12);
  for (const l of ls) {
    const m = parseMessage(l);
    assert.notEqual(m.t, 'invalid', JSON.stringify(m));
  }
  const snap = parseMessage(ls.find((l) => l.t === 'snapshot'));
  assert.equal(snap.t, 'snapshot');
  if (snap.t === 'snapshot') assert.equal(snap.v, 1);
  const rs = parseMessage(ls.find((l) => l.t === 'event' && l.kind === 'round_start'));
  assert.ok(rs.t === 'event' && rs.kind === 'round_start' && rs.map_key === 3);
  const mk = parseMessage(ls.find((l) => l.t === 'market'));
  assert.ok(mk.t === 'market' && Object.values(mk.odds).every((x) => typeof x === 'number') && Object.keys(mk.odds).length > 0);
  // round_start / beat world_bytes are canonical World bytes (the 2D board reads players from them)
  const wb = ls.find((l) => l.t === 'beat').world_bytes;
  assert.ok(worldPlayers(b64bytes(wb)));
});

test('v1.1 fixture: the playback engine ingests every line', () => {
  const pb = new Playback();
  let i = 0;
  for (const l of lines()) pb.ingest(parseMessage(l), i++ * 10);
});

// ---------------------------------------------------------------- v1.1 in the 2D spectator
import { CLAIMS, UI, setCluster } from './wording.ts';
import type { Msg, PRow } from './frames.ts';

test('v1.1 parse: radio → say, chaos purchase, crown, market fields, beat / round_start world_bytes, lid / index', () => {
  assert.deepEqual(parseMessage({ t: 'radio', beat: 7, slot: 1, from: 'house-nell', text: 'hi' }), { t: 'say', slot: 1, id: 'house-nell', text: 'hi' });
  const c = parseMessage({ t: 'chaos', beat: 4, index: 0, drop: 'lid_frenzy', kind_id: 1, name: 'Lid Frenzy', buyer: 'Buy1xyz', tick: 151 });
  assert.deepEqual(c, { t: 'chaos', index: 0, name: 'Lid Frenzy', drop: 'lid_frenzy', buyer: 'Buy1xyz', tick: 151, beat: 4 });
  const cr = parseMessage({ t: 'crown', stage: 'vault', champion: 1, id: 'house-nell', name: 'Nervous Nell', asset: 'A', vault: 'V', tx: 'mint1' });
  assert.ok(cr.t === 'crown' && cr.stage === 'vault' && cr.champion === 1 && cr.tx === 'mint1' && cr.asset === 'A');
  const mk = parseMessage({ t: 'market', k: 0, market: 'champion', status: 'paid', pool: '5', odds: { a: 2 }, winners: ['a', 3] });
  assert.ok(mk.t === 'market' && mk.k === 0 && mk.status === 'paid' && mk.pool === '5' && mk.winners.join() === 'a');
  const v1 = parseMessage({ t: 'market', odds: { a: 2 } });
  assert.ok(v1.t === 'market' && v1.k === null && v1.winners.length === 0, 'a v1 market still parses');
  const ev = parseMessage({ t: 'event', tick: 9, kind: 'near_miss', a: 2, lid: 40 });
  assert.ok(ev.t === 'event' && ev.lid === 40 && ev.world_bytes === null);
  const b = parseMessage({ t: 'beat', beat: 3, phase: 'decide', deadline_s: 5, thoughts: [], tick: 90, world_bytes: 'AA==' });
  assert.ok(b.t === 'beat' && b.tick === 90 && b.world_bytes === 'AA==');
});

const frame = (beat: number, tick: number, p: PRow[] = [[0, tick * 100, 0, 0, 0, 1, 33]]): Msg => ({ t: 'frame', beat, tick, pending: false, p, lids: null });
const run = (pb: Playback, from: number, to: number, step = 1000 / 60) => { for (let t = from; t <= to + 1e-9; t += step) pb.advance(t); };

test('v1.1 fixture in the playback: Champion odds, the held World from beat / round_start, the vault Crown, a purchase', () => {
  const pb = new Playback();
  let i = 0;
  for (const l of lines()) pb.ingest(parseMessage(l), i++ * 10);
  assert.deepEqual(pb.odds, { 'house-bolt': 1.666, 'house-nell': 2.5 }, 'the last Champion market message');
  assert.equal(pb.markets.get(0)?.status, 'paid');
  assert.ok(pb.held && (pb.held.from === 'beat' || pb.held.from === 'round_start'), `held from ${pb.held?.from}`);
  assert.equal(pb.crown?.stage, 'vault');
  assert.equal(pb.crown?.champion, 0);
  assert.equal(pb.purchases.get(0)?.buyer, 'Buyer1111111111111111111111111111111111111');
});

test('v1.1 odds: Champion first, FinalWinner when Champion has none; a v1 odds-only market still sets them', () => {
  const pb = new Playback();
  pb.ingest(parseMessage({ t: 'market', k: 1, market: 'final_winner', status: 'open', pool: '2', odds: { x: 2 } }), 0);
  assert.deepEqual(pb.odds, { x: 2 });
  pb.ingest(parseMessage({ t: 'market', k: 0, market: 'champion', status: 'open', pool: '4', odds: { y: 1.5 } }), 0);
  assert.deepEqual(pb.odds, { y: 1.5 });
  pb.ingest(parseMessage({ t: 'market', k: 2, market: 'qualify_1', status: 'open', pool: '9', odds: { z: 9 } }), 0);
  assert.deepEqual(pb.odds, { y: 1.5 }, 'Qualify markets never drive the bar');
  pb.ingest(parseMessage({ t: 'market', odds: { v: 3 } }), 0);
  assert.deepEqual(pb.odds, { v: 3 });
});

test('v1.1 chaos banner: the landing event names the drop and its buyer (by purchase index)', () => {
  const pb = new Playback();
  pb.ingest(parseMessage({ t: 'snapshot', v: 1, world: 'w', match: null, format: 'league', rounds: 'final_only', round: 4, round_name: '', mode: 'final', map_key: 3, beat: 1, tick: 0, seats: [], world_bytes: null }), 0);
  pb.ingest(parseMessage({ t: 'chaos', beat: 1, index: 0, drop: 'wind_gust', kind_id: 3, name: 'Wind Gust', buyer: 'Wa11etXYZ', tick: 5 }), 0);
  for (let t = 1; t <= 40; t++) pb.ingest(frame(1, t), 0);
  pb.ingest(parseMessage({ t: 'event', tick: 20, kind: 'chaos', a: 255, drop: 'wind_gust', name: 'Wind Gust', index: 0, at: 43 }), 0);
  run(pb, 0, 2000);
  assert.ok(pb.chaos, 'fired');
  assert.equal(pb.chaos!.a, null, 'a: 255 = no actor');
  assert.equal(UI.chaosLanded(pb.chaos!.name, pb.chaos!.buyer), 'Wind Gust! · bought by Wa11…');
});

test('v1.1 wording: the chain label is honest per cluster; a mock run never claims Solana', () => {
  setCluster('local');
  assert.equal(CLAIMS.chainLabel(false, true), 'Local test chain · computed by our Solana program on a MagicBlock Ephemeral Rollup');
  assert.equal(CLAIMS.chainLabel(true, true), 'Test run · mock chain, not Solana');
  setCluster('devnet');
  assert.equal(CLAIMS.chainLabel(false, true), 'Solana devnet · computed by our Solana program on a MagicBlock Ephemeral Rollup');
  // review 7: ?chain=devnet names nothing until a real tx was seen (a mock run never reads "Solana devnet")
  assert.equal(CLAIMS.chainLabel(false, false), '');
  assert.equal(CLAIMS.crownVault('5KxAbc'), '👑 Crown minted to the arena vault on Solana devnet · 5KxA…');
  setCluster(null);
  assert.equal(CLAIMS.chainLabel(false, true), '', 'no cluster named: no label');
  assert.equal(CLAIMS.crownVault('mock:x:1'), '👑 Crown minted to the arena vault on the mock chain (test) · mock:x:1');
  for (const s of [CLAIMS.chainLabel(false, true), UI.oddsCap, UI.oddsNote]) assert.ok(!/fully on-chain|trustless/i.test(s));
});

test('review 7: txSeen tells a mock tx from a real one (settle, crown, advance)', () => {
  const pb = new Playback();
  assert.equal(txSeen(pb, false), false);
  assert.equal(txSeen(pb, true), false);
  pb.ingest(parseMessage({ t: 'chain', kind: 'advance', beat: 1, tx: 'mock:advance:1' }), 0);
  assert.equal(txSeen(pb, true), true);
  assert.equal(txSeen(pb, false), false, 'a mock tx is not a real one: ?chain=devnet stays silent');
  pb.ingest(parseMessage({ t: 'crown', stage: 'settled', tx: '5KxReal' }), 0);
  assert.equal(txSeen(pb, false), true);
});

test('review 1: a market_book line is a Market for v1.1 (kept by k), never the v1.0 odds', () => {
  const pb = new Playback();
  pb.ingest(parseMessage({ t: 'market', k: 0, market: 'champion', status: 'open', pool: '4', odds: { y: 1.5 } }), 0);
  pb.ingest(parseMessage({ t: 'market_book', k: 2, market: 'qualify_1', status: 'open', pool: '9', odds: { z: 9 } }), 0);
  assert.deepEqual(pb.odds, { y: 1.5 });
  assert.equal(pb.markets.get(2)?.market, 'qualify_1');
});
