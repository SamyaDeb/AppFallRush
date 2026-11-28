// infra/arena (Phase F step 3 drafts): static checks of the server files. No server, no network.
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";

const DIR = new URL("../../../infra/arena/", import.meta.url).pathname;
const read = (p: string) => readFileSync(join(DIR, p), "utf8");

/** the body of the Caddy site block whose address is `host` at the start of a line (placeholders like `{path}` are
 * masked out before the braces are counted) */
function site(caddy: string, host: string): string {
  const masked = caddy.replace(/\{[$a-z][^{}\s]*\}/g, (m) => "X".repeat(m.length));
  const i = caddy.split("\n").findIndex((l) => l === `${host} {`);
  const at = i < 0 ? -1 : caddy.split("\n").slice(0, i).join("\n").length + (i > 0 ? 1 : 0);
  return block(caddy, masked, at, host);
}

function block(caddy: string, masked: string, i: number, name: string): string {
  assert.ok(i >= 0, `no site block for ${name}`);
  let depth = 0;
  for (let j = i; j < masked.length; j++) {
    if (masked[j] === "{") depth++;
    else if (masked[j] === "}" && --depth === 0) return caddy.slice(i, j + 1);
  }
  throw new Error(`unterminated block ${name}`);
}

test("Caddy (FIN-07, one origin app.fallrush.fun): spectator paths send the Byte frame-ancestors CSP as a header, /2d/ fallback, internal routes hidden", () => {
  const c = read("Caddyfile");
  const s = site(c, "app.fallrush.fun");
  assert.match(s, /@spectator path \/arena \/arena\/\* \/2d \/2d\/\* \/Build\/\*/);
  assert.match(s, /header @spectator \{[^}]*Content-Security-Policy "frame-ancestors https:\/\/app\.bytearena\.fun https:\/\/bytearena\.fun; connect-src 'self' blob: data: wss:\/\/app\.fallrush\.fun"/s);
  assert.match(s, /handle \/2d\/\* \{\s*try_files \{path\} \{path\}\/ \/2d\/index\.html\s*file_server/);
  assert.match(s, /handle \/arena\/\* \{\s*try_files \{path\} \/arena\/index\.html\s*file_server/);
  // config lines only (the comments name what is forbidden)
  const conf = c.split("\n").filter((l) => !l.trimStart().startsWith("#")).join("\n");
  assert.doesNotMatch(conf, /<meta/i);
  // the gateway's internal routes and metrics are hidden; the bridge port is never proxied
  assert.match(s, /@internal path \/internal \/internal\/\* \/metrics \/metrics\/\*\s*handle @internal \{\s*respond 404/);
  assert.doesNotMatch(conf, /8791/);
  // hard rule 1 + FIN-07: every live-domain host the config names is exactly our app host
  for (const h of conf.match(/[a-z0-9.-]*fallrush\.fun/gi) ?? []) assert.equal(h.toLowerCase(), "app.fallrush.fun", h);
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
  assert.match(readme, /## The site on app\.fallrush\.fun/);
  assert.match(readme, /3D Unity WebGL spectator at `\/arena\/<rid>`/);
  assert.match(readme, /2D spectator at `\/2d\/`/);
});
