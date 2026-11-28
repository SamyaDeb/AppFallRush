// node --experimental-strip-types --no-warnings --test tools/mobile-relay/relay.test.mjs   (from the repo root)
import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { spawnSync } from 'node:child_process';
import { createPrivateKey, sign } from 'node:crypto';
import { createRequire } from 'node:module';
import {
  refuseConfig, statusOf, checkInputTx, checkJoinTx, checkCreateTx, verifyHello, helloMessage, errorText, gateModeOf,
  clientIp, startMobileRelay, bs58, backpressure, ipBucket, DEFAULT_LIMITS, b58decode, LIVE_PROGRAM, IX_SUBMIT_INPUT, IX_JOIN_LOBBY, SUBMIT_INPUT_LEN, JOIN_LOBBY_LEN,
  GATE_MODE_OFFSET, GATED_WHY, ST_BUSY, ST_REFUSED, makeGasTank, fundFromOf,
} from './relay.mjs';
const { PublicKey, Keypair, Transaction, TransactionInstruction, ComputeBudgetProgram } = createRequire(new URL('../../packages/chain/package.json', import.meta.url))('@solana/web3.js');
const S = await import(new URL('../../packages/chain/src/session.ts', import.meta.url).href);

const F = JSON.parse(readFileSync('client-unity/Assets/_Game/Scripts/Mobile/Tests/Fixtures/phone_tx_v1.json', 'utf8'));
const H = JSON.parse(readFileSync('tools/mobile-relay/fixtures/hello_v2.json', 'utf8'));
const IDL = JSON.parse(readFileSync('docs/arena/interfaces/fall_rush_arena.json', 'utf8'));
const CFG_RAW = readFileSync('client-unity/Assets/_Game/Scripts/Mobile/Config/chain-local-arena.json', 'utf8');
const PROG = new PublicKey('7KUtUjMqAB2dy5e15DDdcSPkXCtSNuxX7d3Ef6aGgwv4');
const SESSION_PROGRAM = new PublicKey('KeyspM2ssCJbqUhQ4k7sveSiY4WjnYsrXkC8oDbwde5');
const WALLET = F.keys.wallet.pubkey, SESSION = F.keys.session.pubkey;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const priv = (seedHex) => createPrivateKey({ key: Buffer.concat([Buffer.from('302e020100300506032b657004220420', 'hex'), Buffer.from(seedHex, 'hex')]), format: 'der', type: 'pkcs8' });
const hexBuf = (h) => Buffer.from(h, 'hex');
/** Re-signs a wire tx after mutating its message (signer seeds in signature order). */
function resign(wire, seeds, mutate = () => {}) {
  const w = Buffer.from(wire);
  const n = w[0];
  const msg = Buffer.from(w.subarray(1 + 64 * n));
  mutate(msg);
  return Buffer.concat([Buffer.from([n]), ...seeds.map((s) => sign(null, msg, priv(s))), msg]);
}
const newBlockhash = (msg, b) => { msg.fill(b, 4 + 32 * msg[3], 4 + 32 * msg[3] + 32); };
/** The fixture submit_input tx #i re-signed for `slot` (the relay forwards only inputs for the joined slot). */
const inputTx = (i, slot = 7) => resign(hexBuf(F.submitInput[i].wire), [F.keys.session.seed], (msg) => { msg[msg.indexOf(IX_SUBMIT_INPUT) + 8] = slot; });
const joinTxForSlot = (slot) => resign(hexBuf(F.joinLobby[0].wire), [F.keys.session.seed], (msg) => { msg[msg.indexOf(IX_JOIN_LOBBY) + 8] = slot; });

// ---- pure functions -----------------------------------------------------------------------------------------------
test('MD-09: the relay refuses configs naming the live program or fallrush.fun', () => {
  assert.match(refuseConfig(readFileSync('client-unity/Assets/StreamingAssets/chain/local.json', 'utf8')), /live Fall Rush program/);
  assert.match(refuseConfig('{"rollup":{"erHttp":"https://er.fallrush.fun"}}'), /fallrush\.fun/);
  assert.match(refuseConfig('{"rollup":{"erHttp":"https://ER.FALLRUSH.FUN"}}'), /fallrush\.fun/);
  assert.equal(refuseConfig(CFG_RAW), null);
});

test('FIN-07: exactly https / wss://app.fallrush.fun passes refuseConfig; every other fallrush.fun host is refused', () => {
  for (const ok of ['wss://app.fallrush.fun/relay', 'https://app.fallrush.fun', 'https://APP.FallRush.Fun/v1', 'wss://app.fallrush.fun']) {
    assert.equal(refuseConfig(`{"relay":"${ok}"}`), null, ok);
  }
  for (const bad of ['https://fallrush.fun', 'https://www.fallrush.fun', 'wss://x.app.fallrush.fun/relay', 'https://er.fallrush.fun',
    'http://app.fallrush.fun', 'ws://app.fallrush.fun/relay', 'wss://app.fallrush.fun:8443/relay', 'https://app.fallrush.fun.evil.example',
    'https://u@app.fallrush.fun', 'app.fallrush.fun', 'wss://app.fallrush.fun/relay https://gs1.fallrush.fun']) {
    assert.match(refuseConfig(`{"relay":"${bad}"}`) ?? '', /fallrush\.fun/, bad);
  }
  assert.equal(LIVE_PROGRAM, '4yehffTS5zxw9vqHpmiAgxoqqUDBVgrCTyH5eyL4Dsk4');
});

test('MD-09: the CLI exits 3 on a live config before touching the network', () => {
  const r = spawnSync(process.execPath, ['--experimental-strip-types', '--no-warnings', 'tools/mobile-relay/relay.mjs', '--config', 'client-unity/Assets/StreamingAssets/chain/devnet.json'], { encoding: 'utf8' });
  assert.equal(r.status, 3);
  assert.match(r.stderr, /refused/);
});

test('signature status → wire-v0 confirm status (chain-relay rules, unchanged)', () => {
  assert.equal(statusOf(null), 0);
  assert.equal(statusOf({ InstructionError: [0, { Custom: 6020 }] }), 2);
  assert.equal(statusOf({ InstructionError: [0, { Custom: 6027 }] }), 5);
  assert.equal(statusOf({ InstructionError: [0, { Custom: 6005 }] }), 3);
  assert.equal(statusOf({ InstructionError: [0, { Custom: 6099 }] }), 1);
  assert.deepEqual([ST_BUSY, ST_REFUSED], [254, 255]);
});

test('IDL: submit_input / join_lobby discriminators and arg lengths match the relay and the phone config', () => {
  const ix = (n) => IDL.instructions.find((x) => x.name === n);
  assert.deepEqual([...IX_SUBMIT_INPUT], ix('submit_input').discriminator);
  assert.deepEqual([...IX_JOIN_LOBBY], ix('join_lobby').discriminator);
  assert.deepEqual(ix('submit_input').args.map((a) => a.name), ['slot', 'start', 'batch']);
  assert.deepEqual(ix('submit_input').args[2].type, { array: ['u8', 12] });
  assert.equal(SUBMIT_INPUT_LEN, 8 + 1 + 4 + 12);
  assert.deepEqual(ix('join_lobby').args.map((a) => [a.name, a.type]), [['slot', 'u8'], ['cosmetic', 'u8'], ['wallet', 'pubkey']]);
  assert.equal(JOIN_LOBBY_LEN, 8 + 1 + 1 + 32);
  const cfg = JSON.parse(CFG_RAW);
  assert.equal(cfg.rollup.submitInput.discriminator, IX_SUBMIT_INPUT.toString('hex'));
  assert.equal(cfg.rollup.p2.joinLobby.discriminator, IX_JOIN_LOBBY.toString('hex'));
});

test('0x05 check: the fixture submit_input txs pass and decode their start tick / slot', () => {
  const want = [[1, 0], [4242, 3], [0xfffffff0, 11]];
  F.submitInput.forEach((c, i) => {
    const raw = hexBuf(c.wire);
    const r = checkInputTx(raw, SESSION, PROG);
    assert.equal(typeof r, 'object', String(r));
    assert.deepEqual([r.start, r.slot], want[i]);
    assert.equal(r.sig, bs58(raw.subarray(1, 65)));
    assert.match(checkInputTx(raw, WALLET, PROG), /fee payer/);
    assert.match(checkInputTx(raw, SESSION, new PublicKey(LIVE_PROGRAM)), /program/);
  });
  assert.match(checkInputTx(Buffer.alloc(10), SESSION, PROG), /size/);
});

test('0x05 check: a tampered signature, a wrong discriminator, a second instruction or a ComputeBudget ix are refused', () => {
  const raw = hexBuf(F.submitInput[0].wire);
  const t = Buffer.from(raw); t[10] ^= 1;
  assert.match(checkInputTx(t, SESSION, PROG), /signature does not verify/);
  const m = Buffer.from(raw); m[m.length - 1] ^= 1; // message byte changed, old signature kept
  assert.match(checkInputTx(m, SESSION, PROG), /signature does not verify/);
  const disc = resign(raw, [F.keys.session.seed], (msg) => { msg[msg.indexOf(IX_SUBMIT_INPUT)] ^= 1; });
  assert.match(checkInputTx(disc, SESSION, PROG), /not a submit_input/);
  const kp = Keypair.fromSeed(hexBuf(F.keys.session.seed));
  const data = Buffer.concat([IX_SUBMIT_INPUT, Buffer.from([0, 5, 0, 0, 0]), Buffer.alloc(12)]);
  const ix = () => new TransactionInstruction({ programId: PROG, keys: [{ pubkey: kp.publicKey, isSigner: true, isWritable: false }], data });
  const build = (...ixs) => { const tx = new Transaction({ feePayer: kp.publicKey, recentBlockhash: F.erBlockhash }); tx.add(...ixs); tx.sign(kp); return tx.serialize(); };
  assert.equal(checkInputTx(build(ix()), SESSION, PROG).start, 5);
  assert.match(checkInputTx(build(ix(), ix()), SESSION, PROG), /exactly one instruction/);
  const cu = ComputeBudgetProgram.setComputeUnitLimit({ units: 40000 });
  assert.match(checkInputTx(build(cu, ix()), SESSION, PROG), /ComputeBudget/);
  assert.equal(checkInputTx(build(cu, ix()), SESSION, PROG, { computeUnitLimit: 40000 }).start, 5);
  assert.match(checkInputTx(build(cu, ix()), SESSION, PROG, { computeUnitLimit: 50000 }), /ComputeBudget/);
  const short = new TransactionInstruction({ programId: PROG, keys: [{ pubkey: kp.publicKey, isSigner: true, isWritable: false }], data: data.subarray(0, 24) });
  assert.match(checkInputTx(build(short), SESSION, PROG), /not a submit_input/);
});

test('hello v2: the fixture bytes match helloMessage, verify, and use the phone_tx_v1 keys', () => {
  assert.equal(H.session.pubkey, SESSION);
  assert.equal(H.wallet.pubkey, WALLET);
  const nonce = hexBuf(H.nonce.hex);
  assert.deepEqual(b58decode(H.nonce.b58, 32), nonce);
  const msg = helloMessage(nonce, b58decode(WALLET, 32), b58decode(SESSION, 32));
  assert.equal(msg.toString('hex'), H.message);
  assert.equal(msg[0], 0xff);
  assert.equal(msg.length, 1 + 'fallrush-arena/relay-hello/v2'.length + 1 + 96);
  assert.equal(bs58(hexBuf(H.sig.hex)), H.sig.b58);
  const ok = verifyHello(H.hello, nonce);
  assert.equal(typeof ok, 'object', String(ok));
  assert.equal(ok.session, SESSION);
  assert.match(verifyHello(H.hello, Buffer.alloc(32, 1)), /does not verify/);
  assert.match(verifyHello({ ...H.hello, v: 1 }, nonce), /v1 not supported/);
  assert.match(verifyHello({ ...H.hello, sig: undefined }, nonce), /64-byte sig/);
  assert.match(verifyHello({ ...H.hello, wallet: F.arena }, nonce), /does not verify/); // the wallet is bound by the signature
});

test('signed replies: join_lobby slot / program / wallet / signature; create_session authority / signer / target', () => {
  const j7 = hexBuf(F.joinLobby[1].wire);
  const o = { session: SESSION, wallet: WALLET, prog: PROG, slot: 7 };
  assert.equal(checkJoinTx(j7, o), null);
  assert.match(checkJoinTx(j7, { ...o, slot: 0 }), /slot 7, the relay asked for 0/);
  assert.match(checkJoinTx(j7, { ...o, wallet: F.arena }), /another wallet/);
  const wrongProg = resign(j7, [F.keys.session.seed], (msg) => { new PublicKey(LIVE_PROGRAM).toBuffer().copy(msg, msg.indexOf(PROG.toBuffer())); });
  assert.match(checkJoinTx(wrongProg, o), /does not call the program/);
  const t = Buffer.from(j7); t[5] ^= 1;
  assert.match(checkJoinTx(t, o), /signature does not verify/);
  assert.match(checkJoinTx(hexBuf(F.submitInput[0].wire), o), /not a join_lobby/);

  const cr = hexBuf(F.createSession[0].wire);
  const co = { sessionProgram: SESSION_PROGRAM, prog: PROG, wallet: WALLET, session: SESSION };
  for (const c of F.createSession) assert.equal(checkCreateTx(hexBuf(c.wire), co), null);
  assert.match(checkCreateTx(cr, { ...co, wallet: F.arena }), /authority is not this wallet/);
  assert.match(checkCreateTx(cr, { ...co, session: F.arena }), /session signer/);
  assert.match(checkCreateTx(cr, { ...co, prog: new PublicKey(LIVE_PROGRAM) }), /target program/);
  assert.match(checkCreateTx(cr, { ...co, sessionProgram: PROG }), /session program/);
  const ts = Buffer.from(cr); ts[1 + 64 + 3] ^= 1; // the session signer's signature (2nd)
  assert.match(checkCreateTx(ts, co), /session signature/);
  const tw = Buffer.from(cr); tw[3] ^= 1; // the wallet's signature (1st, fee payer)
  assert.match(checkCreateTx(tw, co), /wallet signature/);
  const unsignedWallet = Buffer.from(cr); unsignedWallet.fill(0, 1, 65); // not carried: the session signature still counts
  assert.equal(checkCreateTx(unsignedWallet, co), null);
});

test('B1: gateModeOf reads Arena offset 1432; errorText covers the player-facing program errors', () => {
  const a = Buffer.alloc(1624);
  assert.equal(GATE_MODE_OFFSET, 1432);
  assert.equal(gateModeOf(a), 0);
  a[1432] = 1;
  assert.equal(gateModeOf(a), 1);
  assert.equal(gateModeOf(Buffer.alloc(1432)), 0); // no gate tail (non-Arena build)
  assert.equal(gateModeOf(null), 0);
  for (const c of [6020, 6023, 6024, 6025, 6026, 6027, 6029, 6030]) assert.ok(errorText(c), `text for ${c}`);
  for (let c = 6100; c <= 6113; c++) {
    assert.ok(errorText(c), `text for ${c}`);
    assert.ok(IDL.errors.some((e) => e.code === c), `${c} in the IDL`);
  }
  assert.equal(errorText(4242), null);
  assert.match(GATED_WHY, /AI-agent match/);
});

test('caps: client IP is the socket peer; X-Forwarded-For only with --trust-proxy from loopback', () => {
  const req = (peer, xff) => ({ socket: { remoteAddress: peer }, headers: xff ? { 'x-forwarded-for': xff } : {} });
  assert.equal(clientIp(req('::ffff:10.0.0.5', '1.2.3.4'), true), '10.0.0.5');
  assert.equal(clientIp(req('127.0.0.1', '1.2.3.4'), false), '127.0.0.1');
  assert.equal(clientIp(req('127.0.0.1', '9.9.9.9, 1.2.3.4'), true), '1.2.3.4');
  assert.equal(clientIp(req('::1', 'junk'), true), '::1');
});

// ---- the relay over a socket, with a fake ER / base / chain bundle ------------------------------------------------
const MATCH = new PublicKey(Buffer.alloc(32, 9));
function makeEnv(o = {}) {
  const env = {
    tick: 10, nowMs: Date.now(), gate: o.gate ?? 0, status: o.status ?? 1, humanMask: 0, wallets: new Array(12).fill(null),
    token: null, erStatus: new Map(), erSent: [], baseSent: [], onJoin: null,
    inputStatus: () => ({ confirmationStatus: 'processed', err: null }),
  };
  env.setToken = (session = SESSION, wallet = WALLET, sec = 3600) => {
    env.token = S.encodeSessionTokenV2({ authority: new PublicKey(wallet), targetProgram: PROG, sessionSigner: new PublicKey(session), feePayer: new PublicKey(wallet), validUntil: BigInt(Math.floor(env.nowMs / 1000) + sec) });
  };
  if (o.token !== false) env.setToken();
  env.arenaBytes = () => {
    const d = Buffer.alloc(1624);
    MATCH.toBuffer().copy(d, 40);
    d[1409] = env.status;
    d.writeUInt16LE(env.humanMask, 1412);
    env.wallets.forEach((w, i) => { if (w) new PublicKey(w).toBuffer().copy(d, 616 + 32 * i); });
    d[GATE_MODE_OFFSET] = env.gate;
    return d;
  };
  const mb = Buffer.alloc(300);
  mb.fill(5, 10, 26); mb[128] = 12; mb.set([12, 12, 12, 1], 130);
  for (let i = 0; i < 12; i++) mb[214 + 4 * i] = 1;
  const arenaPk = new PublicKey(F.arena);
  const okSt = { confirmationStatus: 'processed', err: null };
  env.er = {
    getLatestBlockhash: async () => ({ blockhash: F.erBlockhash }),
    getAccountInfo: async (pk) => (pk.equals(arenaPk) ? { data: env.arenaBytes() } : pk.equals(MATCH) ? { data: mb } : null),
    getSignatureStatuses: async (sigs) => ({ value: sigs.map((s) => env.erStatus.get(s) ?? null) }),
    sendRawTransaction: async (raw) => {
      const b = Buffer.from(raw), sig = bs58(b.subarray(1, 65));
      env.erSent.push(b);
      const j = b.indexOf(IX_JOIN_LOBBY), s = b.indexOf(IX_SUBMIT_INPUT);
      if (j >= 0) {
        const slot = b[j + 8];
        if (env.onJoin) env.erStatus.set(sig, env.onJoin(slot));
        else { env.wallets[slot] = WALLET; env.status = 2; env.erStatus.set(sig, okSt); }
      } else if (s >= 0) env.erStatus.set(sig, env.inputStatus(b.readUInt32LE(s + 9)));
      return sig;
    },
  };
  env.base = {
    getLatestBlockhash: async () => ({ blockhash: F.baseBlockhash }),
    getAccountInfo: async () => (env.token ? { data: env.token } : null),
    getSignatureStatuses: async () => ({ value: [env.baseStatus ?? { confirmationStatus: 'confirmed', err: null }] }),
    sendRawTransaction: async (raw) => { env.baseSent.push(Buffer.from(raw)); if (env.onBaseSend) env.onBaseSend(raw); else env.setToken(); return bs58(Buffer.from(raw).subarray(1, 65)); },
    getBalance: async () => 1e9,
    requestAirdrop: async () => 'x',
  };
  env.worlds = [];
  env.view = () => { const v = Buffer.alloc(64 + 8); v.writeUInt16LE(8, 14); return v; };
  env.chain = {
    subscribe() {}, latestTick: () => env.tick, latestWorldBase64: () => (env.worldB64 ? env.view().toString('base64') : null), drainEvents: () => '[]', stats: () => '{}',
    drainWorlds: (buf) => {
      let at = 0;
      for (const v of env.worlds.splice(0)) { new DataView(buf.buffer).setUint32(at, v.length, true); buf.set(v, at + 16); at += 16 + v.length; }
      return at;
    },
  };
  return env;
}
async function withRelay(env, limits, fn) {
  const logs = [];
  const cfg = JSON.parse(CFG_RAW);
  cfg.rollup.p2.watchMs = 20;
  const relay = await startMobileRelay({ cfg, chain: env.chain, er: env.er, base: env.base, port: 0, log: (s) => logs.push(s), limits, now: () => env.nowMs });
  const url = `ws://127.0.0.1:${relay.port}/`;
  const opened = [];
  try { await fn({ relay, logs, url, open: async () => { const c = await client(url); opened.push(c); return c; } }); } finally {
    for (const c of opened) try { c.ws.close(); } catch {}
    relay.close();
  }
}
function client(url) {
  return new Promise((res, rej) => {
    const ws = new WebSocket(url);
    ws.binaryType = 'arraybuffer';
    const cl = { ws, msgs: [], closed: false, opened: false, hooks: [] };
    ws.onmessage = (e) => { const m = typeof e.data === 'string' ? JSON.parse(e.data) : Buffer.from(e.data); for (const h of cl.hooks) h(m); cl.msgs.push(m); };
    ws.onclose = () => { cl.closed = true; if (!cl.opened) rej(new Error('refused')); };
    ws.onerror = () => { if (!cl.opened) rej(new Error('refused')); };
    ws.onopen = () => { cl.opened = true; res(cl); };
  });
}
const show = (m) => (Buffer.isBuffer(m) ? `bin ${m[0].toString(16)} st ${m[5]}` : JSON.stringify(m));
async function waitFor(cl, pred, ms = 5000) {
  const t0 = Date.now();
  for (;;) {
    const i = cl.msgs.findIndex(pred);
    if (i >= 0) return cl.msgs.splice(i, 1)[0];
    if (Date.now() - t0 > ms) throw new Error('timeout; got ' + cl.msgs.map(show).join(' | '));
    await sleep(10);
  }
}
const isT = (t) => (m) => !Buffer.isBuffer(m) && m.t === t;
const confirmOf = (txid) => (m) => Buffer.isBuffer(m) && m[0] === 0x83 && m.readUInt32LE(1) === txid;
const waitClosed = async (cl, ms = 3000) => { const t0 = Date.now(); while (!cl.closed) { if (Date.now() - t0 > ms) throw new Error('not closed'); await sleep(10); } };
async function hello(cl, o = {}) {
  const nf = await waitFor(cl, isT('nonce'));
  assert.equal(nf.v, 2);
  const nonce = o.nonce ?? b58decode(nf.n, 32);
  const wallet = o.wallet ?? WALLET, session = o.session ?? SESSION;
  const sig = sign(null, helloMessage(nonce, b58decode(wallet, 32), b58decode(session, 32)), priv(o.seed ?? F.keys.session.seed));
  if (o.tamper) sig[0] ^= 1;
  cl.ws.send(JSON.stringify({ t: 'hello', v: o.v ?? 2, wallet, session, sig: bs58(sig) }));
  return nonce;
}
const signer = (cl, fn) => cl.hooks.push((m) => { if (!Buffer.isBuffer(m) && m.t === 'sign') { const r = fn(m); cl.ws.send(JSON.stringify({ t: 'signed', id: m.id, ...r })); } });
const input = (txid, raw) => { const h = Buffer.alloc(5); h[0] = 0x05; h.writeUInt32LE(txid, 1); return Buffer.concat([h, raw]); };
const b64 = (b) => Buffer.from(b).toString('base64');
const join7 = () => ({ tx: b64(hexBuf(F.joinLobby[1].wire)) });

test('hello v2 over the socket: good, bad sig, wrong nonce, v1, nothing before hello, second hello, timeout', async () => {
  const env = makeEnv();
  await withRelay(env, { helloTimeoutMs: 300 }, async ({ open }) => {
    const a = await open();
    await hello(a);
    await waitFor(a, isT('bh'));
    a.ws.send(JSON.stringify({ t: 'ping', c: 1 }));
    await waitFor(a, isT('pong'));
    const b = await open();
    await hello(b, { tamper: true });
    assert.equal((await waitFor(b, isT('err'))).code, 'hello');
    await waitClosed(b);
    const c = await open();
    await hello(c, { nonce: Buffer.alloc(32, 7) }); // signed over another nonce (a replayed hello)
    assert.match((await waitFor(c, isT('err'))).why, /does not verify/);
    await waitClosed(c);
    const d = await open();
    await hello(d, { v: 1 });
    const e1 = await waitFor(d, isT('err'));
    assert.equal(e1.code, 'hello');
    assert.match(e1.why, /v1 not supported/);
    await waitClosed(d);
    const e = await open();
    await waitFor(e, isT('nonce'));
    e.ws.send(JSON.stringify({ t: 'ping', c: 2 }));
    await waitFor(e, isT('pong')); // ping is fine before hello
    e.ws.send(JSON.stringify({ t: 'join', name: 'x' }));
    assert.deepEqual(await waitFor(e, isT('err')), { t: 'err', code: 'hello', why: 'hello first' });
    await waitClosed(e);
    const f = await open();
    await waitFor(f, isT('nonce'));
    assert.equal((await waitFor(f, isT('err'), 2000)).why, 'no hello in time');
    await waitClosed(f);
    a.ws.send(JSON.stringify(H.hello)); // second hello on a verified connection
    assert.match((await waitFor(a, isT('err'))).why, /second hello/);
    await waitClosed(a);
    const n1 = await waitFor(await open(), isT('nonce')), n2 = await waitFor(await open(), isT('nonce'));
    assert.notEqual(n1.n, n2.n); // fresh per connection
    assert.equal(b58decode(n1.n, 32).length, 32);
  });
});

test('spectators get joined + spectator:true, and their 0x05 frames are refused (255, logged once)', async () => {
  const env = makeEnv({ status: 2, gate: 1 }); // running and gated: watching a gated arena is fine
  await withRelay(env, {}, async ({ open, logs }) => {
    const a = await open();
    await hello(a);
    a.ws.send(JSON.stringify({ t: 'join', spectate: true, name: 'w' }));
    const j = await waitFor(a, isT('joined'));
    assert.deepEqual([j.slot, j.spectator], [255, true]);
    a.ws.send(input(1, hexBuf(F.submitInput[0].wire)));
    a.ws.send(input(2, hexBuf(F.submitInput[0].wire)));
    assert.equal((await waitFor(a, confirmOf(1)))[5], 255);
    assert.equal((await waitFor(a, confirmOf(2)))[5], 255);
    assert.equal(logs.filter((l) => /input refused.*spectator/.test(l)).length, 1);
    assert.equal(env.erSent.length, 0);
  });
});

test('players: session token before 0x05, verified inputs, batch accounting (unique / resent / identical), expiry', async () => {
  const env = makeEnv();
  const oow = { confirmationStatus: 'processed', err: { InstructionError: [0, { Custom: 6020 }] } };
  env.inputStatus = (start) => (start === 0xfffffff0 ? oow : { confirmationStatus: 'processed', err: null });
  await withRelay(env, {}, async ({ open, relay }) => {
    const a = await open();
    await hello(a);
    await waitFor(a, isT('bh'));
    a.ws.send(input(9, hexBuf(F.submitInput[0].wire))); // before any join: no session token on this connection
    assert.equal((await waitFor(a, confirmOf(9)))[5], 255);
    signer(a, (m) => { assert.equal(m.kind, 'join_lobby'); assert.equal(m.slot, 7); return join7(); });
    a.ws.send(JSON.stringify({ t: 'join', slot: 7, name: 'p' }));
    const j = await waitFor(a, isT('joined'));
    assert.deepEqual([j.slot, j.spectator], [7, false]);
    a.ws.send(input(8, hexBuf(F.submitInput[0].wire))); // slot 0 tx on a slot 7 seat
    assert.equal((await waitFor(a, confirmOf(8)))[5], 255);
    const raw0 = inputTx(0);
    a.ws.send(input(1, raw0));
    assert.equal((await waitFor(a, confirmOf(1)))[5], 0);
    a.ws.send(input(2, raw0)); // byte-identical: answered from the known result, not forwarded again
    assert.equal((await waitFor(a, confirmOf(2)))[5], 0);
    const again = resign(raw0, [F.keys.session.seed], (msg) => newBlockhash(msg, 3)); // same start, new blockhash
    a.ws.send(input(3, again));
    assert.equal((await waitFor(a, confirmOf(3)))[5], 0);
    a.ws.send(input(4, inputTx(2))); // start 0xfffffff0 > chain tick: 6020 "ahead"
    assert.equal((await waitFor(a, confirmOf(4)))[5], 2);
    const tampered = Buffer.from(raw0); tampered[20] ^= 1;
    a.ws.send(input(5, tampered));
    assert.equal((await waitFor(a, confirmOf(5)))[5], 255);
    const st = relay.status().inputs;
    assert.deepEqual([st.unique, st.resent, st.identicalResend, st.ok, st.ahead, st.behind, st.refused], [2, 1, 1, 2, 1, 0, 3]);
    assert.deepEqual(st.hist.ok, { '-9': 2 });
    assert.deepEqual(st.hist.outOfWindow, { over: 1 });
    assert.equal(env.erSent.filter((b) => b.indexOf(IX_SUBMIT_INPUT) >= 0).length, 3);
    const s = await (await fetch(`http://127.0.0.1:${relay.port}/status`)).json();
    assert.equal(s.conns[0].inputs.unique, 2);
    const js = JSON.stringify(s);
    assert.ok(!js.includes(WALLET) && !js.includes(SESSION) && !js.includes('127.0.0.1'));
    env.nowMs += 4000 * 1000; // the token (valid 1 h) has expired
    a.ws.send(input(6, inputTx(1)));
    assert.equal((await waitFor(a, confirmOf(6)))[5], 255);
  });
});

test('signed replies: join_lobby for the wrong slot, create_session with the wrong authority or signer → err signed', async () => {
  const env = makeEnv();
  await withRelay(env, {}, async ({ open }) => {
    const a = await open();
    await hello(a);
    signer(a, () => ({ tx: b64(hexBuf(F.joinLobby[0].wire)) })); // a slot 0 tx for a slot 7 ask
    a.ws.send(JSON.stringify({ t: 'join', slot: 7 }));
    const e = await waitFor(a, isT('err'));
    assert.equal(e.code, 'signed');
    assert.match(e.why, /slot 0, the relay asked for 7/);
    assert.equal(env.erSent.length, 0);
  });
  const env2 = makeEnv({ token: false });
  await withRelay(env2, {}, async ({ open }) => {
    const other = Keypair.fromSeed(Buffer.alloc(32, 77)).publicKey.toBase58();
    const a = await open();
    await hello(a, { wallet: other }); // the hello binds wallet `other`; the create names the fixture wallet
    signer(a, (m) => { assert.equal(m.kind, 'create_session'); assert.equal(m.rotate, undefined); return { tx: b64(hexBuf(F.createSession[0].wire)) }; });
    a.ws.send(JSON.stringify({ t: 'join', slot: 7 }));
    const e = await waitFor(a, isT('err'));
    assert.equal(e.code, 'signed');
    assert.match(e.why, /authority is not this wallet/);
    const b = await open();
    await hello(b);
    signer(b, () => ({ tx: b64(hexBuf(F.createSession[0].wire)), session: other })); // announces a rotation the tx doesn't carry
    b.ws.send(JSON.stringify({ t: 'join', slot: 7 }));
    assert.match((await waitFor(b, isT('err'))).why, /session signer/);
    assert.equal(env2.baseSent.length, 0);
  });
});

test('create_session: a checked create lands → {"t":"session","state":"active"} and the join continues', async () => {
  const env = makeEnv({ token: false });
  await withRelay(env, {}, async ({ open }) => {
    const a = await open();
    await hello(a);
    signer(a, (m) => (m.kind === 'create_session' ? { tx: b64(hexBuf(F.createSession[0].wire)) } : join7()));
    a.ws.send(JSON.stringify({ t: 'join', slot: 7 }));
    const s = await waitFor(a, isT('session'));
    assert.deepEqual([s.state, s.session, s.token], ['active', SESSION, F.sessionToken]);
    assert.equal(s.sig, bs58(hexBuf(F.createSession[0].wire).subarray(1, 65)));
    assert.equal((await waitFor(a, isT('joined'))).slot, 7);
    assert.equal(env.baseSent.length, 1);
  });
});

test('B1: a gated arena refuses a player join (watch only) and the relay never walks seats there', async () => {
  const env = makeEnv({ gate: 1 });
  await withRelay(env, {}, async ({ open }) => {
    const a = await open();
    await hello(a);
    let asks = 0;
    signer(a, () => { asks++; return { err: 'no' }; });
    a.ws.send(JSON.stringify({ t: 'join', name: 'p' }));
    assert.deepEqual(await waitFor(a, isT('err')), { t: 'err', code: 'gated', why: GATED_WHY });
    assert.equal(asks, 0);
  });
  // realtime when the join starts; SlotTaken while the arena turns gated: no second ask, err gated
  const env2 = makeEnv();
  env2.onJoin = (slot) => { env2.humanMask |= 1 << slot; env2.gate = 1; return { confirmationStatus: 'processed', err: { InstructionError: [0, { Custom: 6023 }] } }; };
  await withRelay(env2, {}, async ({ open }) => {
    const a = await open();
    await hello(a);
    const slots = [];
    signer(a, (m) => { slots.push(m.slot); return { tx: b64(joinTxForSlot(m.slot)) }; });
    a.ws.send(JSON.stringify({ t: 'join', name: 'p' }));
    assert.equal((await waitFor(a, isT('err'))).code, 'gated');
    assert.deepEqual(slots, [0]);
  });
  // realtime: SlotTaken walks to the next free finalist seat (unchanged behaviour)
  const env3 = makeEnv();
  let n = 0;
  env3.onJoin = (slot) => {
    if (n++ === 0) { env3.humanMask |= 1 << slot; return { confirmationStatus: 'processed', err: { InstructionError: [0, { Custom: 6023 }] } }; }
    env3.wallets[slot] = WALLET; env3.status = 2; return { confirmationStatus: 'processed', err: null };
  };
  await withRelay(env3, {}, async ({ open }) => {
    const a = await open();
    await hello(a);
    const slots = [];
    signer(a, (m) => { slots.push(m.slot); return { tx: b64(joinTxForSlot(m.slot)) }; });
    a.ws.send(JSON.stringify({ t: 'join', name: 'p' }));
    assert.equal((await waitFor(a, isT('joined'))).slot, 1);
    assert.deepEqual(slots, [0, 1]);
  });
  // a program error on join_lobby comes back with its numeric code and player text
  const env4 = makeEnv();
  env4.onJoin = () => ({ confirmationStatus: 'processed', err: { InstructionError: [0, { Custom: 6025 }] } });
  await withRelay(env4, {}, async ({ open }) => {
    const a = await open();
    await hello(a);
    signer(a, join7);
    a.ws.send(JSON.stringify({ t: 'join', slot: 7 }));
    assert.deepEqual(await waitFor(a, isT('err')), { t: 'err', code: 6025, why: errorText(6025) });
  });
});

test('caps: connections per IP, input token bucket and the pending bound (→ 254), oversized frames', async () => {
  await withRelay(makeEnv(), { maxConnsPerIp: 2 }, async ({ open }) => {
    await open(); await open();
    await assert.rejects(open(), /refused/);
  });
  await withRelay(makeEnv(), { inputBurst: 2, inputRatePerSec: 0.001 }, async ({ open }) => {
    const a = await open();
    await hello(a);
    signer(a, join7);
    a.ws.send(JSON.stringify({ t: 'join', slot: 7 }));
    await waitFor(a, isT('joined'));
    F.submitInput.forEach((c, i) => a.ws.send(input(10 + i, inputTx(i))));
    assert.equal((await waitFor(a, confirmOf(12)))[5], ST_BUSY);
    assert.notEqual((await waitFor(a, confirmOf(10)))[5], ST_BUSY);
  });
  const env3 = makeEnv();
  env3.inputStatus = () => null; // the ER never answers: inputs stay pending
  await withRelay(env3, { maxPendingPerConn: 2 }, async ({ open, relay }) => {
    const a = await open();
    await hello(a);
    signer(a, join7);
    a.ws.send(JSON.stringify({ t: 'join', slot: 7 }));
    await waitFor(a, isT('joined'));
    F.submitInput.forEach((c, i) => a.ws.send(input(20 + i, inputTx(i))));
    assert.equal((await waitFor(a, confirmOf(22)))[5], ST_BUSY);
    assert.equal(relay.status().pending, 2);
    assert.equal(relay.status().inputs.busy, 1);
    a.ws.send(input(30, Buffer.alloc(1400))); // binary > 1300 B: closed
    await waitClosed(a);
  });
});

// ---- red-team follow-ups ------------------------------------------------------------------------------------------
const playerJoin = async (cl, slot = 7) => { signer(cl, join7); cl.ws.send(JSON.stringify({ t: 'join', slot })); return waitFor(cl, isT('joined')); };

test('RT1: a new join resets joined / slot / token: a spectate join then a player join forwards nothing until seated', async () => {
  const env = makeEnv({ status: 2 }); // running: a player join waits for the next lobby
  await withRelay(env, {}, async ({ open, relay }) => {
    const a = await open();
    await hello(a);
    a.ws.send(JSON.stringify({ t: 'join', spectate: true }));
    assert.equal((await waitFor(a, isT('joined'))).spectator, true);
    a.ws.send(JSON.stringify({ t: 'join', slot: 7 })); // player join: session reused, then waits for the lobby
    await waitFor(a, (m) => isT('chain')(m) && m.ev.stage === 'waitingLobby');
    assert.equal(relay.status().conns[0].joined, false);
    a.ws.send(input(1, inputTx(0)));
    assert.equal((await waitFor(a, confirmOf(1)))[5], 255);
    assert.equal(env.erSent.length, 0);
  });
});

test('RT2: one joined player connection per session key / wallet: the newer join replaces the older ("replaced")', async () => {
  const env = makeEnv();
  await withRelay(env, {}, async ({ open }) => {
    const a = await open();
    await hello(a);
    await playerJoin(a);
    const b = await open();
    await hello(b);
    await playerJoin(b); // already seated → alreadyJoined, same slot
    assert.equal((await waitFor(a, isT('err'))).code, 'replaced');
    await waitClosed(a);
    b.ws.send(input(1, inputTx(0)));
    assert.equal((await waitFor(b, confirmOf(1)))[5], 0);
  });
});

test('RT3: no join permit is held while the phone signs; asks time out after 30 s by default', async () => {
  assert.equal(DEFAULT_LIMITS.askTimeoutMs, 30000);
  const env = makeEnv({ token: false });
  await withRelay(env, { maxJoinsGlobal: 1, maxJoinsPerIp: 1, joinQueueMs: 300 }, async ({ open }) => {
    const a = await open();
    await hello(a);
    a.ws.send(JSON.stringify({ t: 'join', slot: 7 }));
    await waitFor(a, isT('sign')); // A's create_session ask stays unanswered
    const kp = Keypair.fromSeed(Buffer.alloc(32, 41)), wk = Keypair.fromSeed(Buffer.alloc(32, 42));
    const b = await open();
    await hello(b, { wallet: wk.publicKey.toBase58(), session: kp.publicKey.toBase58(), seed: Buffer.alloc(32, 41).toString('hex') });
    b.ws.send(JSON.stringify({ t: 'join', slot: 3 }));
    const m = await waitFor(b, (x) => isT('sign')(x) || isT('err')(x), 2000);
    assert.equal(m.t, 'sign'); // not err busy: A's open ask holds no permit
  });
});

/** A create_session_v2 tx for the fixture wallet and a NEW session key, signed by both. */
function rotationCreate(newKp) {
  const wallet = Keypair.fromSeed(hexBuf(F.keys.wallet.seed));
  const { ix } = S.createSessionV2Ix({ programId: SESSION_PROGRAM, targetProgram: PROG, sessionSigner: newKp.publicKey, feePayer: wallet.publicKey, authority: wallet.publicKey, topUp: true, validUntil: 1800000000, lamports: 2000000 });
  const tx = new Transaction({ feePayer: wallet.publicKey, recentBlockhash: F.baseBlockhash });
  tx.add(ix);
  tx.partialSign(newKp); tx.partialSign(wallet);
  return b64(tx.serialize());
}
const newSeed = Buffer.alloc(32, 55);
const newKp = Keypair.fromSeed(newSeed);
const NEW = newKp.publicKey.toBase58();
const sessionSigFor = (nonce) => bs58(sign(null, helloMessage(nonce, b58decode(WALLET, 32), b58decode(NEW, 32)), priv(newSeed.toString('hex'))));

test('RT4: rotation needs sessionSig by the new key over this nonce, and switches only after our create confirmed', async () => {
  const env = makeEnv({ token: false });
  env.onBaseSend = () => env.setToken(NEW);
  await withRelay(env, {}, async ({ open }) => {
    const a = await open();
    await hello(a);
    signer(a, () => ({ tx: rotationCreate(newKp), session: NEW })); // no sessionSig
    a.ws.send(JSON.stringify({ t: 'join', slot: 7 }));
    const e = await waitFor(a, isT('err'));
    assert.equal(e.code, 'signed');
    assert.match(e.why, /sessionSig/);
    const b = await open();
    await hello(b);
    signer(b, () => ({ tx: rotationCreate(newKp), session: NEW, sessionSig: sessionSigFor(Buffer.alloc(32, 1)) })); // another nonce
    b.ws.send(JSON.stringify({ t: 'join', slot: 7 }));
    assert.match((await waitFor(b, isT('err'))).why, /sessionSig/);
    assert.equal(env.baseSent.length, 0);
    const c = await open();
    const nonce = await hello(c);
    signer(c, (m) => (m.kind === 'create_session' ? { tx: rotationCreate(newKp), session: NEW, sessionSig: sessionSigFor(nonce) } : { err: 'stop here' }));
    c.ws.send(JSON.stringify({ t: 'join', slot: 7 }));
    const s = await waitFor(c, isT('session'));
    assert.deepEqual([s.state, s.session], ['active', NEW]);
  });
  // the send fails, but a token for the NEW key exists (someone else landed it): never adopted, k.session stays put
  const env2 = makeEnv({ token: false });
  env2.baseStatus = { confirmationStatus: 'confirmed', err: { InstructionError: [0, { Custom: 0 }] } };
  env2.onBaseSend = () => env2.setToken(NEW);
  await withRelay(env2, {}, async ({ open }) => {
    const c = await open();
    const nonce = await hello(c);
    let asks = 0;
    signer(c, () => { asks++; return { tx: rotationCreate(newKp), session: NEW, sessionSig: sessionSigFor(nonce) }; });
    c.ws.send(JSON.stringify({ t: 'join', slot: 7 }));
    const e = await waitFor(c, (m) => isT('err')(m) || isT('session')(m), 8000);
    assert.deepEqual([e.t, e.code], ['err', 'session']);
    assert.equal(asks, 3);
  });
});

test('RT5: backpressure: World frames dropped above 256 KB queued, the connection closed above 1 MB', async () => {
  assert.deepEqual([backpressure(0), backpressure(256 * 1024 + 1), backpressure(1024 * 1024 + 1)], ['ok', 'drop', 'close']);
  const env = makeEnv({ status: 2 });
  await withRelay(env, {}, async ({ open, relay }) => {
    const a = await open();
    await hello(a);
    a.ws.send(JSON.stringify({ t: 'join', spectate: true }));
    await waitFor(a, isT('joined'));
    const isWorld = (m) => Buffer.isBuffer(m) && m[0] === 0x90;
    env.worlds.push(env.view());
    await waitFor(a, isWorld);
    const k = [...relay._conns][0];
    let queued = 300 * 1024;
    Object.defineProperty(k.ws.socket, 'writableLength', { get: () => queued, configurable: true });
    env.worlds.push(env.view());
    await sleep(150);
    assert.ok(!a.msgs.some(isWorld));
    assert.equal(relay.status().worldDropped, 1);
    queued = 2 * 1024 * 1024;
    env.worlds.push(env.view());
    await waitClosed(a);
  });
});

test('RT6: get ≤ 2/s and ping ≤ 5/s (bursts 4 / 10), one ping before hello, idle close, IPv6 /64 buckets', async () => {
  assert.equal(ipBucket('2001:db8:1:2:aaaa::1'), '2001:db8:1:2::/64');
  assert.equal(ipBucket('2001:db8:1:2:ffff:ffff:ffff:fffe'), '2001:db8:1:2::/64');
  assert.equal(ipBucket('::1'), '0:0:0:0::/64');
  assert.equal(ipBucket('10.1.2.3'), '10.1.2.3');
  const env = makeEnv({ status: 2 });
  env.worldB64 = true;
  await withRelay(env, { idleMs: 400 }, async ({ open }) => {
    const a = await open();
    await hello(a);
    a.ws.send(JSON.stringify({ t: 'join', spectate: true }));
    await waitFor(a, isT('joined'));
    for (let i = 0; i < 12; i++) a.ws.send(JSON.stringify({ t: 'get' }));
    for (let i = 0; i < 20; i++) a.ws.send(JSON.stringify({ t: 'ping', c: i }));
    await sleep(200);
    const polls = a.msgs.filter((m) => Buffer.isBuffer(m) && m[0] === 0x91).length, pongs = a.msgs.filter(isT('pong')).length;
    assert.ok(polls >= 4 && polls <= 5, `polls ${polls}`);
    assert.ok(pongs >= 10 && pongs <= 11, `pongs ${pongs}`);
    const b = await open();
    await waitFor(b, isT('nonce'));
    b.ws.send(JSON.stringify({ t: 'ping', c: 1 }));
    await waitFor(b, isT('pong'));
    b.ws.send(JSON.stringify({ t: 'ping', c: 2 }));
    assert.equal((await waitFor(b, isT('err'))).code, 'hello');
    await waitClosed(b);
    // a is now silent: closed as idle
    assert.equal((await waitFor(a, isT('err'), 3000)).code, 'idle');
    await waitClosed(a);
  });
});

test('G4 gas tank: funds a new device wallet once, tops up to the amount, caps per IP / window and the budget, rolls back a failed send', async () => {
  let t = 0; const sent = [];
  const g = makeGasTank({ lamports: 6_000_000, below: 4_800_000, budget: 20_000_000, perIp: 2, windowMs: 1000, now: () => t,
    send: async (to, n) => { if (to === 'boom') throw new Error('rpc down'); sent.push([to, n]); return 'sig-' + to; } });
  assert.deepEqual(g.decide('w', 'ip', 5_000_000), { fund: false, why: 'has SOL' });
  assert.equal(g.decide('w', 'ip', -1).fund, false, 'unknown balance: no funding');
  const a = await g.maybeFund('w1', 'ip1', 0);
  assert.equal(a.fund, true); assert.equal(a.lamports, 6_000_000); assert.equal(a.sig, 'sig-w1');
  assert.match((await g.maybeFund('w1', 'ip9', 0)).why, /already funded/);
  assert.equal((await g.maybeFund('w2', 'ip1', 1_000_000)).lamports, 5_000_000, 'tops up to the amount');
  assert.match((await g.maybeFund('w3', 'ip1', 0)).why, /from this network/, 'per-IP cap');
  t = 2000; // the IP window has passed
  const f = await g.maybeFund('boom', 'ip1', 0);
  assert.match(f.why, /send failed/);
  assert.equal(g.status().spent, 11_000_000, 'a failed send is not counted');
  assert.equal((await g.maybeFund('w4', 'ip2', 0)).lamports, 6_000_000); // 17M spent
  assert.match((await g.maybeFund('w5', 'ip3', 0)).why, /budget/, 'budget: 17M + 6M > 20M');
  assert.equal((await g.maybeFund('w5', 'ip3', 3_000_000)).lamports, 3_000_000, 'what still fits the budget');
  assert.deepEqual(sent.map((x) => x[0]), ['w1', 'w2', 'w4', 'w5']);
});

test('G4 gas tank CLI: --fund-from with --airdrop-local is refused before any network call', () => {
  const r = spawnSync(process.execPath, ['--experimental-strip-types', '--no-warnings', 'tools/mobile-relay/relay.mjs', '--config',
    'client-unity/Assets/_Game/Scripts/Mobile/Config/chain-local-arena.json', '--airdrop-local', '--fund-from', '/nonexistent.json'], { encoding: 'utf8', timeout: 20000 });
  assert.equal(r.status, 2);
  assert.match(r.stderr, /exclusive/);
});

test('G4 gas tank payer: --fund-from wins, else ARENA_RELAY_FUND_FROM (the VPS container), empty = off', () => {
  assert.equal(fundFromOf(['--config', 'c.json']), null);
  assert.equal(fundFromOf(['--config', 'c.json'], { ARENA_RELAY_FUND_FROM: '' }), null);
  assert.equal(fundFromOf(['--config', 'c.json'], { ARENA_RELAY_FUND_FROM: '  ' }), null);
  assert.equal(fundFromOf(['--config', 'c.json'], { ARENA_RELAY_FUND_FROM: '/etc/arena/relay-keys/relay-gas.json' }), '/etc/arena/relay-keys/relay-gas.json');
  assert.equal(fundFromOf(['--fund-from', '/a.json'], { ARENA_RELAY_FUND_FROM: '/b.json' }), '/a.json');
});

test('A12 host demand: /status waitingLobby counts waiting players (not spectators), cleared on lobby open and on close', async () => {
  const env = makeEnv({ status: 3 }); // DONE: nothing to join until a host opens a lobby
  await withRelay(env, {}, async ({ open, relay }) => {
    assert.equal(relay.status().waitingLobby, 0);
    const w = await open();
    await hello(w);
    w.ws.send(JSON.stringify({ t: 'join', spectate: true }));
    await sleep(150);
    assert.equal(relay.status().waitingLobby, 0, 'a waiting spectator is no demand');
    const a = await open();
    await hello(a);
    signer(a, () => join7());
    a.ws.send(JSON.stringify({ t: 'join', slot: 7 }));
    await waitFor(a, (m) => isT('chain')(m) && m.ev.stage === 'waitingLobby');
    assert.equal(relay.status().waitingLobby, 1);
    const http = await (await fetch(`http://127.0.0.1:${relay.port}/status`)).json();
    assert.equal(http.waitingLobby, 1, 'the HTTP /status carries it');
    env.status = 1; // the host opened a lobby: the waiting player leaves the wait and joins
    assert.equal((await waitFor(a, isT('joined'))).slot, 7);
    assert.equal(relay.status().waitingLobby, 0);
    // a player that disconnects while waiting stops counting
    env.status = 3; env.wallets = new Array(12).fill(null);
    const b = await open();
    await hello(b);
    b.ws.send(JSON.stringify({ t: 'join', slot: 3 }));
    await waitFor(b, (m) => isT('chain')(m) && m.ev.stage === 'waitingLobby');
    assert.equal(relay.status().waitingLobby, 1);
    b.ws.close();
    await waitClosed(b);
    await sleep(100);
    assert.equal(relay.status().waitingLobby, 0);
  });
});
