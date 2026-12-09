import test from "node:test";
import assert from "node:assert/strict";
import http from "node:http";
import { spawn } from "node:child_process";
import { generateKeyPairSync, sign, randomUUID } from "node:crypto";
import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const { publicKey, privateKey } = generateKeyPairSync("rsa", { modulusLength: 2048 });
const jwk = { ...publicKey.export({ format: "jwk" }), kid: "k1", alg: "RS256", use: "sig" };

function token(over = {}) {
  const now = Math.floor(Date.now() / 1000);
  const h = Buffer.from(JSON.stringify({ alg: "RS256", kid: "k1" })).toString("base64url");
  const c = Buffer.from(JSON.stringify({ iss: "https://token.actions.githubusercontent.com", aud: "overture-signd", exp: now + 300, iat: now, nbf: now, repository: "o/r", ref: "refs/heads/production", event_name: "push", workflow_ref: "o/r/.github/workflows/release.yml@refs/heads/production", jti: randomUUID(), run_id: "1", ...over })).toString("base64url");
  return `${h}.${c}.${sign("RSA-SHA256", Buffer.from(`${h}.${c}`), privateKey).toString("base64url")}`;
}

test("service signs for valid tokens only", async () => {
  const jwks = http.createServer((_, res) => res.end(JSON.stringify({ keys: [jwk] })));
  await new Promise((r) => jwks.listen(0, "127.0.0.1", r));
  const port = 18000 + Math.floor(Math.random() * 1000);
  const home = mkdtempSync(join(tmpdir(), "signd-test-"));
  const child = spawn(process.execPath, [join(here, "signd.mjs")], {
    env: { ...process.env, SIGND_HOME: home, SIGND_PORT: String(port), SIGND_MODE: "dry", SIGND_REPOSITORY: "o/r", SIGND_WORKFLOWS: "o/r/.github/workflows/release.yml@refs/heads/production", SIGND_JWKS_URL: `http://127.0.0.1:${jwks.address().port}/` },
    stdio: ["ignore", "pipe", "inherit"],
  });
  await new Promise((r) => child.stdout.once("data", r));
  try {
    const pe = Buffer.concat([Buffer.from("MZ"), Buffer.alloc(2048)]);
    const call = (tok, name = "a.exe", data = pe) => fetch(`http://127.0.0.1:${port}/sign?name=${name}`, { method: "POST", headers: tok ? { authorization: `Bearer ${tok}` } : {}, body: data });
    assert.equal((await fetch(`http://127.0.0.1:${port}/healthz`)).status, 200);
    const ok = await call(token());
    assert.equal(ok.status, 200);
    const out = Buffer.from(await ok.arrayBuffer());
    assert.equal(out.length, pe.length + 6);
    assert.equal((await call(null)).status, 401);
    assert.equal((await call(token({ ref: "refs/heads/main" }))).status, 401);
    assert.equal((await call(token(), "../evil.exe")).status, 400);
    assert.equal((await call(token(), "a.exe", Buffer.alloc(4096))).status, 400);
  } finally {
    child.kill();
    jwks.close();
  }
});
