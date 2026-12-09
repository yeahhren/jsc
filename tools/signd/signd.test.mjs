import test from "node:test";
import assert from "node:assert/strict";
import { generateKeyPairSync, sign, randomUUID } from "node:crypto";
import { createVerifier } from "./jwt.mjs";

const { publicKey, privateKey } = generateKeyPairSync("rsa", { modulusLength: 2048 });
const jwk = { ...publicKey.export({ format: "jwk" }), kid: "k1", alg: "RS256", use: "sig" };
const policy = { audience: "overture-signd", repository: "o/r", refs: ["refs/heads/production"], events: ["push"], workflows: ["o/r/.github/workflows/release.yml@refs/heads/production"] };
const now = 1_800_000_000;

function token(over = {}, header = {}) {
  const h = Buffer.from(JSON.stringify({ alg: "RS256", kid: "k1", ...header })).toString("base64url");
  const c = Buffer.from(JSON.stringify({ iss: "https://token.actions.githubusercontent.com", aud: "overture-signd", exp: now + 300, iat: now, nbf: now, repository: "o/r", ref: "refs/heads/production", event_name: "push", workflow_ref: "o/r/.github/workflows/release.yml@refs/heads/production", jti: randomUUID(), ...over })).toString("base64url");
  const s = sign("RSA-SHA256", Buffer.from(`${h}.${c}`), privateKey).toString("base64url");
  return `${h}.${c}.${s}`;
}

const verifier = () => createVerifier({ jwks: async () => ({ keys: [jwk] }), policy, now: () => now });

test("accepts a valid token", async () => {
  const c = await verifier()(token());
  assert.equal(c.repository, "o/r");
});

test("rejects policy violations", async () => {
  const v = verifier();
  await assert.rejects(v(token({ repository: "evil/r" })), /repository/);
  await assert.rejects(v(token({ ref: "refs/heads/main" })), /ref/);
  await assert.rejects(v(token({ event_name: "pull_request" })), /event/);
  await assert.rejects(v(token({ workflow_ref: "o/r/.github/workflows/ci.yml@refs/heads/production" })), /workflow/);
  await assert.rejects(v(token({ aud: "other" })), /audience/);
  await assert.rejects(v(token({ iss: "https://evil.example" })), /issuer/);
});

test("rejects expired, old, forged and replayed tokens", async () => {
  const v = verifier();
  await assert.rejects(v(token({ exp: now - 120 })), /expired/);
  await assert.rejects(v(token({ iat: now - 2000 })), /too old/);
  const forged = token().split(".");
  forged[1] = Buffer.from(JSON.stringify({ repository: "o/r", ref: "refs/heads/production" })).toString("base64url");
  await assert.rejects(v(forged.join(".")), /bad signature/);
  await assert.rejects(v(token({}, { alg: "none" })), /algorithm/);
  await assert.rejects(v(token({}, { kid: "zzz" })), /unknown signing key/);
  const t = token();
  await v(t);
  await assert.rejects(v(t), /replay/);
});
