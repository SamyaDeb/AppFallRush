// make-phone-fixtures.mjs: golden fixtures for the phone's transaction builder (Mobile/Chain/PhoneTx.cs + IxSpec.cs),
// produced by the browser/relay code itself: packages/chain/src/ix.ts buildInstruction, p2.ts toP2Batch, session.ts
// createSessionV2Ix / revokeSessionV2Ix, and the rollup.ts buildErTx / sendBase transaction shapes (web3.js 1.99.0).
// The config is the phone's mobile local config (the P2 local config with the Arena program id).
//   node --experimental-strip-types --no-warnings tools/mobile-relay/fixtures/make-phone-fixtures.mjs \
//     > client-unity/Assets/_Game/Scripts/Mobile/Tests/Fixtures/phone_tx_v1.json
import { createRequire } from 'node:module';
import { readFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const HERE = dirname(fileURLToPath(import.meta.url));
const ROOT = resolve(HERE, '../../..');
const require = createRequire(join(ROOT, 'packages/chain/package.json'));
const { Keypair, PublicKey, Transaction, SystemProgram, ComputeBudgetProgram } = require('@solana/web3.js');
const { buildInstruction } = await import(join(ROOT, 'packages/chain/src/ix.ts'));
const { toP2Batch } = await import(join(ROOT, 'packages/chain/src/p2.ts'));
const { createSessionV2Ix, revokeSessionV2Ix, sessionTokenV2Pda } = await import(join(ROOT, 'packages/chain/src/session.ts'));

const cfg = JSON.parse(readFileSync(join(ROOT, 'client-unity/Assets/_Game/Scripts/Mobile/Config/chain-local-arena.json'), 'utf8'));
const seed = (n) => Uint8Array.from({ length: 32 }, (_, i) => (i * 13 + n * 29 + 5) & 0xff);
const hex = (b) => Buffer.from(b).toString('hex');
const bh = (n) => new PublicKey(Uint8Array.from({ length: 32 }, (_, i) => (n * 17 + i * 5) & 0xff)).toBase58();
const wallet = Keypair.fromSeed(seed(1));
const session = Keypair.fromSeed(seed(2));
const erBlockhash = bh(1), baseBlockhash = bh(2);

// rollup.ts constructor + refs(), with the wallet as the authority (phone = the "phantom" path: wallet pays + signs)
const prog = new PublicKey(cfg.addresses.program);
const arena = PublicKey.findProgramAddressSync([new TextEncoder().encode('arena'), Uint8Array.of(cfg.rollup.p2.arenaId)], prog)[0];
const world = PublicKey.findProgramAddressSync([new TextEncoder().encode('world'), arena.toBytes()], prog)[0];
const sessionProgram = new PublicKey(cfg.session.programId);
const target = prog; // session.targetProgram = "$program"
const sessionToken = sessionTokenV2Pda(sessionProgram, target, session.publicKey, wallet.publicKey);
const refs = (extra) => ({
  program: cfg.addresses.program, arena: arena.toBase58(), world: world.toBase58(),
  burner: wallet.publicKey, authority: wallet.publicKey, session: session.publicKey, systemProgram: SystemProgram.programId,
  sessionProgram, targetProgram: target, sessionToken, player: session.publicKey, ...extra,
});
const erTx = (ix) => {
  const tx = new Transaction({ feePayer: session.publicKey, recentBlockhash: erBlockhash });
  if (cfg.rollup.computeUnitLimit) tx.add(ComputeBudgetProgram.setComputeUnitLimit({ units: cfg.rollup.computeUnitLimit }));
  tx.add(ix);
  tx.sign(session);
  return hex(tx.serialize());
};

// wire-v0 InputBatch: u8 slot, u32 first_tick, u8 count, count × {i8 mx, i8 my, u8 buttons, u16 yaw}
const batch = (slot, tick, cmds) => {
  const b = Buffer.alloc(6 + cmds.length * 5);
  b[0] = slot; b.writeUInt32LE(tick, 1); b[5] = cmds.length;
  cmds.forEach(([mx, my, btn, yaw], k) => { b.writeInt8(mx, 6 + k * 5); b.writeInt8(my, 7 + k * 5); b[8 + k * 5] = btn; b.writeUInt16LE(yaw, 9 + k * 5); });
  return b;
};
const inputs = [
  batch(0, 1, [[0, 0, 0, 0]]),
  batch(3, 4242, [[127, -128, 1, 0xffff], [5, -5, 3, 0x1234]]),
  batch(11, 0xfffffff0, [[-1, 1, 2, 0x8000], [64, 64, 0, 0x00ff], [-64, 0, 4, 0xabcd]]),
];
const out = {
  source: 'packages/chain/src ix.ts + p2.ts + session.ts, rollup.ts tx shapes, @solana/web3.js 1.99.0',
  keys: { wallet: { seed: hex(seed(1)), pubkey: wallet.publicKey.toBase58() }, session: { seed: hex(seed(2)), pubkey: session.publicKey.toBase58() } },
  erBlockhash, baseBlockhash, arena: arena.toBase58(), world: world.toBase58(), sessionToken: sessionToken.toBase58(),
  submitInput: inputs.map((b) => {
    const p = toP2Batch(new Uint8Array(b));
    return { batch: hex(b), wire: erTx(buildInstruction(cfg.rollup.submitInput, refs({ batch: b, slot: p.slot, start: p.start, batch12: p.batch12 }))) };
  }),
  joinLobby: [0, 7, 11].map((slot) => ({
    slot, cosmetic: cfg.rollup.p2.cosmetic ?? 0,
    wire: erTx(buildInstruction(cfg.rollup.p2.joinLobby, refs({ slot, cosmetic: cfg.rollup.p2.cosmetic ?? 0, wallet: wallet.publicKey, player: session.publicKey, sessionToken }))),
  })),
  createSession: [[true, 1800000000, 2000000], [null, null, null], [false, 1700000123, 0]].map(([topUp, validUntil, lamports]) => {
    const { ix, token } = createSessionV2Ix({ programId: sessionProgram, targetProgram: target, sessionSigner: session.publicKey, feePayer: wallet.publicKey, authority: wallet.publicKey, topUp, validUntil, lamports });
    const tx = new Transaction({ feePayer: wallet.publicKey, recentBlockhash: baseBlockhash });
    tx.add(ix);
    const message = hex(tx.serializeMessage());
    tx.partialSign(session);
    tx.partialSign(wallet);
    return { topUp, validUntil, lamports, token: token.toBase58(), message, wire: hex(tx.serialize()) };
  }),
  revokeSession: (() => {
    const tx = new Transaction({ feePayer: wallet.publicKey, recentBlockhash: baseBlockhash });
    tx.add(revokeSessionV2Ix(sessionToken, wallet.publicKey, wallet.publicKey, true, sessionProgram));
    tx.sign(wallet);
    return { wire: hex(tx.serialize()) };
  })(),
};
process.stdout.write(JSON.stringify(out, null, 1) + '\n');
