import { createPublicKey, verify } from "node:crypto";

const GITHUB_ISSUER = "https://token.actions.githubusercontent.com";

export function decode(token) {
  const parts = String(token).split(".");
  if (parts.length !== 3) throw new Error("malformed token");
  const parse = (s) => JSON.parse(Buffer.from(s, "base64url").toString("utf8"));
  return { header: parse(parts[0]), claims: parse(parts[1]), signed: `${parts[0]}.${parts[1]}`, signature: Buffer.from(parts[2], "base64url") };
}

export function createVerifier({ jwks, policy, now = () => Date.now() / 1000 }) {
  const seen = new Map();
  const keys = new Map();

  async function key(kid, refresh) {
    if (!refresh && keys.has(kid)) return keys.get(kid);
    const set = await jwks();
    keys.clear();
    for (const k of set.keys || []) keys.set(k.kid, createPublicKey({ key: k, format: "jwk" }));
    return keys.get(kid);
  }

  return async function check(token) {
    const t = decode(token);
    if (t.header.alg !== "RS256") throw new Error("unsupported algorithm");
    let pub = await key(t.header.kid, false);
    if (!pub) pub = await key(t.header.kid, true);
    if (!pub) throw new Error("unknown signing key");
    if (!verify("RSA-SHA256", Buffer.from(t.signed), pub, t.signature)) throw new Error("bad signature");
    const c = t.claims;
    const skew = 60;
    const n = now();
    if (c.iss !== (policy.issuer || GITHUB_ISSUER)) throw new Error("wrong issuer");
    if (c.aud !== policy.audience) throw new Error("wrong audience");
    if (typeof c.exp !== "number" || c.exp + skew < n) throw new Error("token expired");
    if (typeof c.nbf === "number" && c.nbf - skew > n) throw new Error("token not yet valid");
    if (typeof c.iat === "number" && n - c.iat > 900) throw new Error("token too old");
    if (c.repository !== policy.repository) throw new Error("repository not allowed");
    if (!policy.refs.includes(c.ref)) throw new Error("ref not allowed");
    if (!policy.events.includes(c.event_name)) throw new Error("event not allowed");
    if (!policy.workflows.some((w) => String(c.workflow_ref || "").startsWith(w))) throw new Error("workflow not allowed");
    if (!c.jti) throw new Error("missing jti");
    for (const [id, exp] of seen) if (exp < n) seen.delete(id);
    if (seen.has(c.jti)) throw new Error("token replay");
    seen.set(c.jti, c.exp + skew);
    return c;
  };
}
