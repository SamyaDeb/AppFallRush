// make-tx-fixtures.mjs — golden fixtures for the phone's C# Solana layer (Mobile/Wallet/SolanaTx.cs), produced by
// @solana/web3.js 1.99.0 (packages/chain's pinned version). Deterministic: fixed seeds, fixed blockhash.
//   node tools/mobile-relay/fixtures/make-tx-fixtures.mjs > client-unity/Assets/_Game/Scripts/Mobile/Tests/Fixtures/solana_tx_v1.json
import { createRequire } from 'node:module';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
const require = createRequire(join(dirname(fileURLToPath(import.meta.url)), '../../../packages/chain/package.json'));
const { Keypair, PublicKey, Transaction, TransactionInstruction, SystemProgram } = require('@solana/web3.js');

const seed = (n) => Uint8Array.from({ length: 32 }, (_, i) => (i * 7 + n * 31 + 1) & 0xff);
const kp = (n) => Keypair.fromSeed(seed(n));
const hex = (b) => Buffer.from(b).toString('hex');
const blockhash = new PublicKey(Uint8Array.from({ length: 32 }, (_, i) => (255 - i * 3) & 0xff)).toBase58();
const SESSION_KEYS = new PublicKey('KeyspM2ssCJbqUhQ4k7sveSiY4WjnYsrXkC8oDbwde5');
const MEMO = new PublicKey('MemoSq4gqABAXKb96qnH8TzLuf5TcLx3pJGWRb4pqvP');
const ARENA_PROGRAM = new PublicKey('7KUtUjMqAB2dy5e15DDdcSPkXCtSNuxX7d3Ef6aGgwv4');

const wallet = kp(1), session = kp(2), sponsor = kp(3);
const out = { web3: '1.99.0', blockhash, keys: {}, pdas: [], txs: [] };
for (const [name, k] of Object.entries({ wallet, session, sponsor })) out.keys[name] = { seed: hex(seed({ wallet: 1, session: 2, sponsor: 3 }[name])), pubkey: k.publicKey.toBase58() };

// PDAs: session_token_v2 (session.ts) and an arena-style seed set
const tok = PublicKey.findProgramAddressSync([Buffer.from('session_token_v2'), MEMO.toBytes(), session.publicKey.toBytes(), wallet.publicKey.toBytes()], SESSION_KEYS);
out.pdas.push({ seeds: [hex(Buffer.from('session_token_v2')), hex(MEMO.toBytes()), hex(session.publicKey.toBytes()), hex(wallet.publicKey.toBytes())], program: SESSION_KEYS.toBase58(), address: tok[0].toBase58(), bump: tok[1] });
const ar = PublicKey.findProgramAddressSync([Buffer.from('arena'), Buffer.from([7, 0, 0, 0])], ARENA_PROGRAM);
out.pdas.push({ seeds: [hex(Buffer.from('arena')), '07000000'], program: ARENA_PROGRAM.toBase58(), address: ar[0].toBase58(), bump: ar[1] });

for (let n = 0; n < 1000; n++) { // one PDA whose bump is < 255 (exercises the on-curve retry)
  const sd = [Buffer.from('bump'), Buffer.from([n & 0xff, n >> 8])];
  const r = PublicKey.findProgramAddressSync(sd, ARENA_PROGRAM);
  if (r[1] < 255) { out.pdas.push({ seeds: sd.map(hex), program: ARENA_PROGRAM.toBase58(), address: r[0].toBase58(), bump: r[1] }); break; }
}

function add(name, feePayer, ixs, signers) {
  const tx = new Transaction({ feePayer: feePayer.publicKey, recentBlockhash: blockhash });
  for (const ix of ixs) tx.add(ix);
  const msg = tx.compileMessage().serialize();
  if (signers.length) tx.partialSign(...signers);
  const wire = tx.serialize({ requireAllSignatures: false, verifySignatures: false });
  out.txs.push({
    name, feePayer: feePayer.publicKey.toBase58(),
    instructions: ixs.map((ix) => ({ program: ix.programId.toBase58(), data: hex(ix.data), accounts: ix.keys.map((k) => ({ key: k.pubkey.toBase58(), signer: k.isSigner, writable: k.isWritable })) })),
    signedBy: signers.map((s) => s.publicKey.toBase58()), message: hex(msg), wire: hex(wire),
  });
}

// create_session_v2 shape (session.ts): token, session_signer(s,w), fee_payer(s,w), authority(s), target, system
const le64 = (v) => { const b = Buffer.alloc(8); b.writeBigUInt64LE(BigInt(v)); return b.toString('hex'); };
// disc · top_up Some(true) · valid_until Some(1_800_000_000) · lamports Some(2_000_000)
const createData = Buffer.from('dfe96c0741c2eb26' + '0101' + '01' + le64(1_800_000_000) + '01' + le64(2_000_000), 'hex');
const createIx = (payer) => new TransactionInstruction({ programId: SESSION_KEYS, data: createData, keys: [
  { pubkey: tok[0], isSigner: false, isWritable: true }, { pubkey: session.publicKey, isSigner: true, isWritable: true },
  { pubkey: payer.publicKey, isSigner: true, isWritable: true }, { pubkey: wallet.publicKey, isSigner: true, isWritable: false },
  { pubkey: MEMO, isSigner: false, isWritable: false }, { pubkey: SystemProgram.programId, isSigner: false, isWritable: false }] });
add('create_session_v2 wallet pays, phone pre-signs', wallet, [createIx(wallet)], [session]);
add('create_session_v2 sponsor pays, phone + sponsor pre-sign', sponsor, [createIx(sponsor)], [session, sponsor]);
// submit_input shape: session signs and pays; a few writable/readonly accounts; 25 B data
const accts = [3, 4, 5].map((n) => kp(10 + n).publicKey);
add('submit_input session signs', session, [new TransactionInstruction({ programId: ARENA_PROGRAM, data: Buffer.from(Array.from({ length: 25 }, (_, i) => i)), keys: [
  { pubkey: session.publicKey, isSigner: true, isWritable: false }, { pubkey: accts[0], isSigner: false, isWritable: true },
  { pubkey: accts[1], isSigner: false, isWritable: true }, { pubkey: accts[2], isSigner: false, isWritable: false }] })], [session]);
// a memo signed by the wallet only (no local signer): message + all-zero signature slot
add('memo wallet only', wallet, [new TransactionInstruction({ programId: MEMO, data: Buffer.from('fall rush arena m0'), keys: [{ pubkey: wallet.publicKey, isSigner: true, isWritable: false }] })], []);
console.log(JSON.stringify(out, null, 1));
