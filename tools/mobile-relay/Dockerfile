# tools/mobile-relay: the phone's key-less relay (MD-04, wire protocol v2) as a container.
# STATUS: NOT BUILT, NOT RUN, NOT DEPLOYED. The base images are downloads; deploying it is a public action that waits for
# Akash's OK and for the Arena devnet deployment (the relay refuses configs naming the live program or any
# fallrush.fun host but exactly app.fallrush.fun, FIN-07; it is served at wss://app.fallrush.fun/relay).
#
# Network shape (review S5): the relay binds 127.0.0.1 only and is never reachable directly. TLS (wss://) is
# terminated by the Caddy sidecar in compose.yaml, which shares this container's network namespace and proxies to
# 127.0.0.1:8788; the relay honours X-Forwarded-For only from that loopback peer (--trust-proxy) for its per-IP caps.
#   docker compose -f tools/mobile-relay/compose.yaml up --build   (from the repo root; see compose.yaml for the env)
FROM node:24.21.0-bookworm-slim
WORKDIR /app
# only what relay.mjs loads: its own file, the wire helpers, the P3 relay's frame helpers, the browser chain bundle
# (World observer), packages/chain's p2 / session / wire / b58 sources and web3.js (Ed25519 checks use node:crypto)
COPY packages/chain/package.json packages/chain/
RUN cd packages/chain && npm install --omit=dev --no-audit --no-fund @solana/web3.js@1.99.0
COPY packages/chain/src/p2.ts packages/chain/src/session.ts packages/chain/src/wire.ts packages/chain/src/b58.ts packages/chain/src/config.ts packages/chain/src/
COPY tools/chain-emulator/src/ws.mjs tools/chain-emulator/src/
COPY tools/p3/chain-relay.mjs tools/p3/
COPY client-unity/Assets/StreamingAssets/fallrush-chain.js client-unity/Assets/StreamingAssets/
COPY tools/mobile-relay/relay.mjs tools/mobile-relay/
USER node
# no EXPOSE: nothing listens on a public interface inside this container except the Caddy sidecar (80 / 443)
ENTRYPOINT ["node", "--experimental-strip-types", "--no-warnings", "tools/mobile-relay/relay.mjs", "--host", "127.0.0.1", "--port", "8788", "--trust-proxy"]
