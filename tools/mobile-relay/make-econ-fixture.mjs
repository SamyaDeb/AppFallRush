// make-econ-fixture.mjs (A11 M3): reference instructions for the phone's econ builders, encoded by Anchor from the
// committed Arena IDL (docs/arena/interfaces/fall_rush_arena.json), with fixed keys. No network: Anchor resolves the
// PDAs locally. Run from the repo root with the staged node_modules:
//   NODE_PATH=.mobile-stage/node_modules node tools/mobile-relay/make-econ-fixture.mjs > tools/mobile-relay/fixtures/econ_v1.json
import { createRequire } from 'node:module';
import { readFileSync } from 'node:fs';
const require = createRequire(process.cwd() + '/.mobile-stage/package.json');
const anchor = require('@coral-xyz/anchor');
const { PublicKey, Keypair, Connection, SystemProgram } = require('@solana/web3.js');
const idl = JSON.parse(readFileSync('docs/arena/interfaces/fall_rush_arena.json', 'utf8'));
const PROGRAM = new PublicKey(idl.address);
const LIVE = '4yehffTS5zxw9vqHpmiAgxoqqUDBVgrCTyH5eyL4Dsk4';
if (PROGRAM.toBase58() === LIVE) throw new Error('refused: the live program');
const conn = new Connection('http://127.0.0.1:1'); // never contacted: .instruction() only
const seed = (n) => Keypair.fromSeed(Uint8Array.from({ length: 32 }, (_, i) => (i * 7 + n) & 255));
const wallet = seed(1).publicKey, session = seed(2).publicKey, validator = seed(3).publicKey;
const provider = new anchor.AnchorProvider(conn, { publicKey: wallet, signTransaction: async (t) => t, signAllTransactions: async (t) => t }, {});
const program = new anchor.Program(idl, provider);
const P = (s) => PublicKey.findProgramAddressSync(s, PROGRAM)[0];
const arenaId = 3;
const arena = P([Buffer.from('arena'), Buffer.from([arenaId])]);
const world = P([Buffer.from('world'), arena.toBuffer()]);
const chips = P([Buffer.from('chips'), wallet.toBuffer()]);
const drops = P([Buffer.from('drops'), arena.toBuffer()]);
const market = (k) => P([Buffer.from('market'), Buffer.from([arenaId]), Buffer.from([k])]);
const match = P([Buffer.from('match'), Buffer.alloc(16, 9)]);
const KEYS = new PublicKey('KeyspM2ssCJbqUhQ4k7sveSiY4WjnYsrXkC8oDbwde5');
const token = PublicKey.findProgramAddressSync([Buffer.from('session_token_v2'), PROGRAM.toBuffer(), session.toBuffer(), wallet.toBuffer()], KEYS)[0];
const w = (k) => ({ pubkey: k, isSigner: false, isWritable: true }), r = (k) => ({ pubkey: k, isSigner: false, isWritable: false });
const econ = (signer, op, a, b, accs) => program.methods.econ(op, new anchor.BN(a.toString()), new anchor.BN(b.toString())).accountsPartial({ signer }).remainingAccounts(accs).instruction();
const out = (ix) => ({ program: ix.programId.toBase58(), data: Buffer.from(ix.data).toString('hex'), keys: ix.keys.map((k) => [k.pubkey.toBase58(), k.isSigner, k.isWritable]) });
const cases = {
  init_chips: await econ(wallet, 1, 0, 0, [w(chips), r(SystemProgram.programId)]),
  delegate_chips: await program.methods.delegateSim(6, 0, 0).accountsPartial({ authority: wallet, pda: chips }).remainingAccounts([r(validator)]).instruction(),
  faucet_session: await econ(session, 2, 0, 0, [w(chips), r(token)]),
  place_bet_session: await econ(session, 7, 5, 3_000_000n, [w(chips), w(market(0)), r(match), r(arena), r(world), r(token)]),
  place_bet_wallet: await econ(wallet, 7, 11, 1_000_000n, [w(chips), w(market(1)), r(match), r(arena), r(world)]),
  buy_drop_session: await econ(session, 9, 3, 0, [w(chips), w(drops), r(arena), r(world), r(token)]),
};
const res = { _source: 'tools/mobile-relay/make-econ-fixture.mjs: Anchor ' + (require('@coral-xyz/anchor/package.json').version) + ' from docs/arena/interfaces/fall_rush_arena.json; markets.md v0.2 account orders', arenaId, wallet: wallet.toBase58(), session: session.toBase58(), validator: validator.toBase58(), match: match.toBase58(), token: token.toBase58() };
for (const [k, v] of Object.entries(cases)) res[k] = out(v);
console.log(JSON.stringify(res, null, 1));
