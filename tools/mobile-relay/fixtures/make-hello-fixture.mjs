// make-hello-fixture.mjs: the golden hello v2 fixture for the phone (wire protocol v2, tools/mobile-relay/relay.mjs).
// Standalone (node:crypto only) so relay.test.mjs checks the relay's helloMessage / verifyHello against an independent
// build of the same bytes. Deterministic: the wallet / session seeds of make-phone-fixtures.mjs (phone_tx_v1.json), a
// fixed nonce; Ed25519 signatures are deterministic.
//   node tools/mobile-relay/fixtures/make-hello-fixture.mjs > tools/mobile-relay/fixtures/hello_v2.json
//
// Signed message = 0xFF ‖ ASCII "fallrush-arena/relay-hello/v2" ‖ 0x00 ‖ nonce (32) ‖ wallet pubkey (32) ‖ session pubkey (32)
// signed by the SESSION key. The leading 0xFF makes it unparseable as a Solana transaction message.
import { createPrivateKey, createPublicKey, sign } from 'node:crypto';

const seed = (n) => Uint8Array.from({ length: 32 }, (_, i) => (i * 13 + n * 29 + 5) & 0xff); // make-phone-fixtures.mjs
const hex = (b) => Buffer.from(b).toString('hex');
const B58 = '123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz';
const b58 = (bytes) => {
  let n = 0n;
  for (const b of bytes) n = n * 256n + BigInt(b);
  let s = '';
  while (n > 0n) { s = B58[Number(n % 58n)] + s; n /= 58n; }
  for (const b of bytes) { if (b !== 0) break; s = '1' + s; }
  return s;
};
const priv = (s) => createPrivateKey({ key: Buffer.concat([Buffer.from('302e020100300506032b657004220420', 'hex'), Buffer.from(s)]), format: 'der', type: 'pkcs8' });
const pub = (k) => createPublicKey(k).export({ format: 'der', type: 'spki' }).subarray(12);

const walletSeed = seed(1), sessionSeed = seed(2);
const wallet = pub(priv(walletSeed)), sessionKey = priv(sessionSeed), session = pub(sessionKey);
const nonce = Buffer.from(Array.from({ length: 32 }, (_, i) => (i * 7 + 3) & 0xff));
const domain = 'fallrush-arena/relay-hello/v2';
const message = Buffer.concat([Buffer.from([0xff]), Buffer.from(domain, 'ascii'), Buffer.from([0]), nonce, wallet, session]);
const sig = sign(null, message, sessionKey);
const out = {
  source: 'tools/mobile-relay/fixtures/make-hello-fixture.mjs (node:crypto Ed25519); relay side: relay.mjs helloMessage / verifyHello',
  domain, layout: '0xFF | ascii(domain) | 0x00 | nonce[32] | wallet[32] | session[32], Ed25519 by the session key',
  session: { seed: hex(sessionSeed), pubkey: b58(session) },
  wallet: { seed: hex(walletSeed), pubkey: b58(wallet) },
  nonce: { b58: b58(nonce), hex: hex(nonce) },
  message: hex(message),
  sig: { b58: b58(sig), hex: hex(sig) },
  hello: { t: 'hello', v: 2, wallet: b58(wallet), session: b58(session), sig: b58(sig) },
  nonceFrame: { t: 'nonce', v: 2, n: b58(nonce) },
};
process.stdout.write(JSON.stringify(out, null, 1) + '\n');
