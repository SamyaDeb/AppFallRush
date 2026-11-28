// infra/arena (Phase F step 3 drafts): static checks of the server files. No server, no network.
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";

const DIR = new URL("../../../infra/arena/", import.meta.url).pathname;
const read = (p: string) => readFileSync(join(DIR, p), "utf8");

/** the body of the Caddy site block whose address is `{$NAME}` (placeholders like `{$X}` / `{path}` are masked out
 * before the braces are counted) */
function site(caddy: string, name: string): string {
  const masked = caddy.replace(/\{[$a-z][^{}\s]*\}/g, (m) => "X".repeat(m.length));
  const i = caddy.indexOf(`{$${name}} {`);
  assert.ok(i >= 0, `no site block for ${name}`);
  let depth = 0;
  for (let j = i; j < masked.length; j++) {
    if (masked[j] === "{") depth++;
    else if (masked[j] === "}" && --depth === 0) return caddy.slice(i, j + 1);
  }
  throw new Error(`unterminated block ${name}`);
}

test("Caddy: the spectator block sends the Byte frame-ancestors CSP as a header and falls back to /2d/", () => {
  const c = read("Caddyfile");
  const s = site(c, "SPECTATOR_DOMAIN");
  assert.match(s, /header \{[^}]*Content-Security-Policy "frame-ancestors https:\/\/app\.bytearena\.fun https:\/\/bytearena\.fun;/s);
  assert.match(s, /connect-src 'self' blob: data: \{\$GATEWAY_ORIGIN\}/);
  assert.match(s, /handle \/2d\/\* \{\s*try_files \{path\} \{path\}\/ \/2d\/index\.html\s*file_server/);
  assert.match(s, /try_files \{path\} \{path\}\/ \/index\.html/);
  // config lines only (the comments name what is forbidden)
  const conf = c.split("\n").filter((l) => !l.trimStart().startsWith("#")).join("\n");
  assert.doesNotMatch(conf, /<meta/i);
  // the gateway block hides the internal API; the bridge port is never proxied
  assert.match(site(c, "ARENA_DOMAIN"), /@internal path \/internal\/\* \/metrics\s*respond @internal 404/);
  assert.doesNotMatch(conf, /8791/);
  assert.doesNotMatch(conf, /fallrush\.fun/);
});

test("units bind loopback, read secrets only from env files, rotate logs; env examples carry no values for secrets", () => {
  const g = read("systemd/arena-gateway.service"), b = read("systemd/arena-bridge.service"), r = read("systemd/arena-relay.service");
  assert.match(g, /ARENA_BIND=127\.0\.0\.1:8790/);
  assert.match(r, /--host 127\.0\.0\.1 --port 8788 --trust-proxy/);
  for (const u of [g, b]) assert.match(u, /^EnvironmentFile=\/etc\/arena\/\w+\.env$/m);
  for (const u of [g, b, r]) { assert.match(u, /NoNewPrivileges=true/); assert.match(u, /append:\/var\/log\/arena\//); }
  assert.match(read("logrotate/arena"), /\/var\/log\/arena\/\*\.log[\s\S]*copytruncate/);
  for (const f of readdirSync(join(DIR, "env"))) {
    for (const line of read(`env/${f}`).split("\n")) {
      const m = /^(ARENA_SALT_KEY|ARENA_SERVICE_TOKEN|ARENA_TOKEN_SECRET|ARENA_BRIDGE_TOKEN|ARENA_HOUSE_CLAIM_PIN|ARENA_SEAT_MASTER)=(.*)$/.exec(line);
      if (m) assert.equal(m[2], "", `${f}: ${m[1]} has a value`);
    }
  }
  const readme = read("README.md");
  assert.match(readme, /## Where the spectator is hosted/);
  assert.match(readme, /3D Unity WebGL\s+spectator at `\/`/);
});
