"use strict";
const H = __host;
const hashOp = H.op("crypto.hash");
const hmacOp = H.op("crypto.hmac");
const randomOp = H.op("crypto.random");
const aesOp = H.op("crypto.aes");
const ecOp = H.op("crypto.ec");
const edOp = H.op("crypto.ed25519");
const rsaOp = H.op("crypto.rsa");
const nodeCrypto = require("node:crypto");

const bytes = (d) => {
  if (typeof d === "string") return Buffer.from(d);
  if (d instanceof ArrayBuffer || (typeof SharedArrayBuffer !== "undefined" && d instanceof SharedArrayBuffer)) return new Uint8Array(d);
  if (ArrayBuffer.isView(d)) return new Uint8Array(d.buffer, d.byteOffset, d.byteLength);
  throw new TypeError("The data argument must be an ArrayBuffer or ArrayBufferView");
};
const ab = (u8) => u8.buffer.slice(u8.byteOffset, u8.byteOffset + u8.byteLength);
const b64u = (u8) => Buffer.from(u8.buffer, u8.byteOffset, u8.byteLength).toString("base64url");
const unb64u = (s) => { try { return new Uint8Array(Buffer.from(String(s), "base64url")); } catch { throw dom("The JWK contains an invalid base64url value", "DataError"); } };
const dom = (msg, name) => new DOMException(msg, name);
const notSupported = (what) => dom("Unrecognized or unsupported " + what, "NotSupportedError");
const concat = (...a) => Buffer.concat(a.map((x) => Buffer.from(x.buffer, x.byteOffset, x.byteLength)));

const HASHES = { "SHA-1": "sha1", "SHA-256": "sha256", "SHA-384": "sha384", "SHA-512": "sha512" };
const HASH_LEN = { sha1: 20, sha256: 32, sha384: 48, sha512: 64 };
const HASH_BLOCK = { sha1: 64, sha256: 64, sha384: 128, sha512: 128 };
function hashName(h) {
  const n = String(typeof h === "string" ? h : h && h.name).toUpperCase();
  const r = HASHES[n];
  if (!r) throw notSupported("hash algorithm " + n);
  return r;
}
const hashLabel = (h) => Object.keys(HASHES).find((k) => HASHES[k] === h);

const CANON = { "AES-GCM": "AES-GCM", "AES-CBC": "AES-CBC", "AES-CTR": "AES-CTR", HMAC: "HMAC", PBKDF2: "PBKDF2", HKDF: "HKDF", ECDSA: "ECDSA", ECDH: "ECDH", ED25519: "Ed25519", "RSASSA-PKCS1-V1_5": "RSASSA-PKCS1-v1_5", "RSA-PSS": "RSA-PSS", "RSA-OAEP": "RSA-OAEP" };
function norm(alg) {
  const a = typeof alg === "string" ? { name: alg } : alg;
  if (!a || typeof a.name !== "string") throw new TypeError("Algorithm: Unrecognized name");
  const name = CANON[a.name.toUpperCase()];
  if (!name) throw notSupported("algorithm: " + a.name);
  return { ...a, name };
}

const DATA = new WeakMap();
class CryptoKey {
  constructor() { throw new TypeError("Illegal constructor"); }
  get [Symbol.toStringTag]() { return "CryptoKey"; }
}
function makeKey(type, extractable, algorithm, usages, material) {
  const k = Object.create(CryptoKey.prototype);
  Object.defineProperties(k, {
    type: { value: type, enumerable: true }, extractable: { value: !!extractable, enumerable: true },
    algorithm: { value: Object.freeze(algorithm), enumerable: true }, usages: { value: Object.freeze([...usages]), enumerable: true },
  });
  DATA.set(k, material);
  return k;
}
function material(key, usage, alg) {
  const m = DATA.get(key);
  if (!m) throw new TypeError("parameter 2 is not of type 'CryptoKey'.");
  if (alg && key.algorithm.name !== alg) throw dom("key.algorithm does not match that of operation", "InvalidAccessError");
  if (usage && !key.usages.includes(usage)) throw dom("key.usages does not permit this operation", "InvalidAccessError");
  return m;
}
const checkUsages = (usages, allowed, what) => {
  for (const u of usages) if (!allowed.includes(u)) throw dom("Unsupported key usage for " + what + ". Usages: " + allowed.join(", "), "SyntaxError");
};
const CURVES = { "P-256": 32, "P-384": 48 };
const curveOf = (a) => { if (!CURVES[a.namedCurve]) throw notSupported("namedCurve: " + a.namedCurve); return a.namedCurve; };
const jwkBase = (key, extra) => ({ ...extra, key_ops: [...key.usages], ext: key.extractable });

function hkdf(hash, ikm, salt, info, len) {
  const hl = HASH_LEN[hash];
  if (len > 255 * hl) throw dom("HKDF length too large", "OperationError");
  const prk = hmacOp(hash, salt.length ? salt : new Uint8Array(hl), ikm);
  const out = new Uint8Array(Math.ceil(len / hl) * hl);
  let t = new Uint8Array(0);
  for (let i = 1; i * hl <= out.length; i++) {
    t = hmacOp(hash, prk, concat(t, info, Uint8Array.of(i)));
    out.set(t, (i - 1) * hl);
  }
  return out.subarray(0, len);
}

function importAesLike(alg, format, data, extractable, usages, allowed) {
  checkUsages(usages, allowed, alg.name);
  let raw;
  if (format === "raw") raw = new Uint8Array(bytes(data));
  else if (format === "jwk") {
    if (data.kty !== "oct") throw dom("Invalid JWK key type", "DataError");
    raw = unb64u(data.k);
    if (data.alg && data.alg !== "A" + raw.length * 8 + { "AES-GCM": "GCM", "AES-CBC": "CBC", "AES-CTR": "CTR" }[alg.name]) throw dom("JWK alg does not match", "DataError");
  } else throw notSupported("key format " + format);
  if (![16, 24, 32].includes(raw.length)) throw dom("Invalid AES key length", "DataError");
  return makeKey("secret", extractable, { name: alg.name, length: raw.length * 8 }, usages, { raw });
}
function importHmac(alg, format, data, extractable, usages) {
  checkUsages(usages, ["sign", "verify"], "HMAC");
  const hash = hashName(alg.hash);
  let raw;
  if (format === "raw") raw = new Uint8Array(bytes(data));
  else if (format === "jwk") {
    if (data.kty !== "oct") throw dom("Invalid JWK key type", "DataError");
    raw = unb64u(data.k);
  } else throw notSupported("key format " + format);
  if (!raw.length) throw dom("Zero-length key is not supported", "DataError");
  const length = alg.length === undefined ? raw.length * 8 : alg.length;
  return makeKey("secret", extractable, { name: "HMAC", hash: { name: hashLabel(hash) }, length }, usages, { raw });
}

function importEc(alg, format, data, extractable, usages) {
  const curve = curveOf(alg), n = CURVES[curve];
  const ecdh = alg.name === "ECDH";
  const pubUsages = ecdh ? [] : ["verify"], privUsages = ecdh ? ["deriveKey", "deriveBits"] : ["sign"];
  const mk = (type, m) => makeKey(type, type === "public" ? true : extractable, { name: alg.name, namedCurve: curve }, usages, m);
  if (format === "raw") {
    checkUsages(usages, pubUsages, alg.name);
    const pub = new Uint8Array(bytes(data));
    if (!ecOp("check", curve, pub)) throw dom("Invalid EC public key", "DataError");
    return mk("public", { pub });
  }
  if (format === "spki") {
    checkUsages(usages, pubUsages, alg.name);
    let pub;
    try { pub = ecOp("fromSpki", curve, bytes(data)); } catch { throw dom("Invalid keyData", "DataError"); }
    return mk("public", { pub });
  }
  if (format === "pkcs8") {
    checkUsages(usages, privUsages, alg.name);
    let r;
    try { r = ecOp("fromPkcs8", curve, bytes(data)); } catch { throw dom("Invalid keyData", "DataError"); }
    return mk("private", { priv: r[0], pub: r[1] });
  }
  if (format === "jwk") {
    if (data.kty !== "EC" || data.crv !== curve) throw dom("Invalid JWK EC key", "DataError");
    const x = unb64u(data.x), y = unb64u(data.y);
    const pub = concat(Uint8Array.of(4), x, y);
    if (x.length !== n || y.length !== n || !ecOp("check", curve, pub)) throw dom("Invalid EC public key", "DataError");
    if (data.d !== undefined) {
      checkUsages(usages, privUsages, alg.name);
      const priv = unb64u(data.d);
      if (Buffer.compare(Buffer.from(ecOp("pub", curve, priv)), Buffer.from(pub)) !== 0) throw dom("JWK private and public key do not match", "DataError");
      return mk("private", { priv, pub: new Uint8Array(pub) });
    }
    checkUsages(usages, pubUsages, alg.name);
    return mk("public", { pub: new Uint8Array(pub) });
  }
  throw notSupported("key format " + format);
}
function exportEc(key, format, m) {
  const curve = key.algorithm.namedCurve;
  if (format === "raw") { if (key.type !== "public") throw dom("Cannot export a private key as raw", "InvalidAccessError"); return ab(m.pub); }
  if (format === "spki") { if (key.type !== "public") throw dom("Cannot export a private key as spki", "InvalidAccessError"); return ab(ecOp("spki", curve, m.pub)); }
  if (format === "pkcs8") { if (key.type !== "private") throw dom("Cannot export a public key as pkcs8", "InvalidAccessError"); return ab(ecOp("pkcs8", curve, m.priv)); }
  if (format === "jwk") {
    const n = CURVES[curve];
    const j = jwkBase(key, { kty: "EC", crv: curve, x: b64u(m.pub.subarray(1, 1 + n)), y: b64u(m.pub.subarray(1 + n)) });
    if (key.type === "private") j.d = b64u(m.priv);
    return j;
  }
  throw notSupported("key format " + format);
}

function importEd(alg, format, data, extractable, usages) {
  const mk = (type, m) => makeKey(type, type === "public" ? true : extractable, { name: "Ed25519" }, usages, m);
  if (format === "raw") { checkUsages(usages, ["verify"], "Ed25519"); const pub = new Uint8Array(bytes(data)); if (pub.length !== 32) throw dom("Invalid Ed25519 public key", "DataError"); return mk("public", { pub }); }
  if (format === "spki") { checkUsages(usages, ["verify"], "Ed25519"); try { return mk("public", { pub: edOp("fromSpki", bytes(data)) }); } catch { throw dom("Invalid keyData", "DataError"); } }
  if (format === "pkcs8") { checkUsages(usages, ["sign"], "Ed25519"); try { const r = edOp("fromPkcs8", bytes(data)); return mk("private", { priv: r[0], pub: r[1] }); } catch { throw dom("Invalid keyData", "DataError"); } }
  if (format === "jwk") {
    if (data.kty !== "OKP" || data.crv !== "Ed25519") throw dom("Invalid JWK Ed25519 key", "DataError");
    const pub = unb64u(data.x);
    if (data.d !== undefined) { checkUsages(usages, ["sign"], "Ed25519"); return mk("private", { priv: unb64u(data.d), pub }); }
    checkUsages(usages, ["verify"], "Ed25519");
    return mk("public", { pub });
  }
  throw notSupported("key format " + format);
}
function exportEd(key, format, m) {
  if (format === "raw") { if (key.type !== "public") throw dom("Cannot export a private key as raw", "InvalidAccessError"); return ab(m.pub); }
  if (format === "spki") { if (key.type !== "public") throw dom("Cannot export a private key as spki", "InvalidAccessError"); return ab(edOp("spki", m.pub)); }
  if (format === "pkcs8") { if (key.type !== "private") throw dom("Cannot export a public key as pkcs8", "InvalidAccessError"); return ab(edOp("pkcs8", m.priv)); }
  if (format === "jwk") {
    const j = jwkBase(key, { kty: "OKP", crv: "Ed25519", x: b64u(m.pub) });
    if (key.type === "private") j.d = b64u(m.priv);
    return j;
  }
  throw notSupported("key format " + format);
}


const RSA_NAMES = ["RSASSA-PKCS1-v1_5", "RSA-PSS", "RSA-OAEP"];
const rsaUsages = (name) => (name === "RSA-OAEP" ? { pub: ["encrypt", "wrapKey"], priv: ["decrypt", "unwrapKey"] } : { pub: ["verify"], priv: ["sign"] });
const bitLength = (u8) => { let i = 0; while (i < u8.length && u8[i] === 0) i++; return i === u8.length ? 0 : (u8.length - i) * 8 - Math.clz32(u8[i]) + 24; };
function rsaAlgorithm(name, hash, n, e) {
  return { name, modulusLength: bitLength(n), publicExponent: new Uint8Array(e.subarray(e.findIndex((x) => x !== 0))), hash: { name: hashLabel(hash) } };
}
function rsaKeys(a, spki, pkcs8, extractable, usages) {
  const hash = hashName(a.hash), u = rsaUsages(a.name);
  const [n, e] = rsaOp("pubParts", spki);
  const algorithm = rsaAlgorithm(a.name, hash, n, e);
  return {
    publicKey: makeKey("public", true, algorithm, usages.filter((x) => u.pub.includes(x)), { pub: spki, hash }),
    privateKey: makeKey("private", extractable, algorithm, usages.filter((x) => u.priv.includes(x)), { priv: pkcs8, pub: spki, hash }),
  };
}
function importRsa(a, format, data, extractable, usages) {
  const hash = hashName(a.hash), u = rsaUsages(a.name);
  const mk = (type, m) => {
    const [n, e] = rsaOp("pubParts", m.pub);
    return makeKey(type, type === "public" ? true : extractable, rsaAlgorithm(a.name, hash, n, e), usages, { ...m, hash });
  };
  try {
    if (format === "spki") { checkUsages(usages, u.pub, a.name); return mk("public", { pub: new Uint8Array(bytes(data)) }); }
    if (format === "pkcs8") { checkUsages(usages, u.priv, a.name); const priv = new Uint8Array(bytes(data)); return mk("private", { priv, pub: rsaOp("spki", priv) }); }
    if (format === "jwk") {
      if (data.kty !== "RSA") throw dom("Invalid JWK key type", "DataError");
      if (data.d !== undefined) {
        checkUsages(usages, u.priv, a.name);
        const priv = rsaOp("fromParts", unb64u(data.n), unb64u(data.e), unb64u(data.d), unb64u(data.p), unb64u(data.q));
        return mk("private", { priv, pub: rsaOp("spki", priv) });
      }
      checkUsages(usages, u.pub, a.name);
      return mk("public", { pub: rsaOp("pubFromParts", unb64u(data.n), unb64u(data.e)) });
    }
  } catch (e) {
    if (e instanceof DOMException) throw e;
    throw dom("Invalid keyData", "DataError");
  }
  throw notSupported("key format " + format);
}
function exportRsa(key, format, m) {
  if (format === "spki") { if (key.type !== "public") throw dom("Cannot export a private key as spki", "InvalidAccessError"); return ab(m.pub); }
  if (format === "pkcs8") { if (key.type !== "private") throw dom("Cannot export a public key as pkcs8", "InvalidAccessError"); return ab(m.priv); }
  if (format === "jwk") {
    const algName = { "RSASSA-PKCS1-v1_5": "RS", "RSA-PSS": "PS" }[key.algorithm.name];
    const bits = HASH_LEN[m.hash] * 8;
    const alg = algName ? algName + bits : "RSA-OAEP" + (bits === 160 ? "" : "-" + bits);
    const [n, e] = rsaOp("pubParts", m.pub);
    const j = jwkBase(key, { kty: "RSA", alg, n: b64u(n), e: b64u(e) });
    if (key.type === "private") {
      const [, , d, p, q, dp, dq, qi] = rsaOp("parts", m.priv);
      Object.assign(j, { d: b64u(d), p: b64u(p), q: b64u(q), dp: b64u(dp), dq: b64u(dq), qi: b64u(qi) });
    }
    return j;
  }
  throw notSupported("key format " + format);
}

const subtle = {
  async digest(alg, data) {
    const r = hashOp(hashName(alg), bytes(data));
    return ab(r);
  },

  async generateKey(alg, extractable, usages) {
    const a = norm(alg);
    switch (a.name) {
      case "AES-GCM": case "AES-CBC": case "AES-CTR": {
        checkUsages(usages, ["encrypt", "decrypt", "wrapKey", "unwrapKey"], a.name);
        if (![128, 192, 256].includes(a.length)) throw dom("AES key length must be 128, 192 or 256", "OperationError");
        return makeKey("secret", extractable, { name: a.name, length: a.length }, usages, { raw: randomOp(a.length / 8) });
      }
      case "HMAC": {
        checkUsages(usages, ["sign", "verify"], "HMAC");
        const hash = hashName(a.hash);
        const length = a.length || HASH_BLOCK[hash] * 8;
        return makeKey("secret", extractable, { name: "HMAC", hash: { name: hashLabel(hash) }, length }, usages, { raw: randomOp(Math.ceil(length / 8)) });
      }
      case "ECDSA": case "ECDH": {
        const curve = curveOf(a);
        const pu = a.name === "ECDH" ? [] : ["verify"], pr = a.name === "ECDH" ? ["deriveKey", "deriveBits"] : ["sign"];
        checkUsages(usages, [...pu, ...pr], a.name);
        const [priv, pub] = ecOp("gen", curve);
        const algorithm = { name: a.name, namedCurve: curve };
        return {
          publicKey: makeKey("public", true, algorithm, usages.filter((u) => pu.includes(u)), { pub }),
          privateKey: makeKey("private", extractable, algorithm, usages.filter((u) => pr.includes(u)), { priv, pub }),
        };
      }
      case "RSASSA-PKCS1-v1_5": case "RSA-PSS": case "RSA-OAEP": {
        const u = rsaUsages(a.name);
        checkUsages(usages, [...u.pub, ...u.priv], a.name);
        if (!(a.modulusLength >= 512 && a.modulusLength <= 16384)) throw dom("Invalid modulusLength", "OperationError");
        const priv = rsaOp("gen", a.modulusLength, bytes(a.publicExponent));
        return rsaKeys(a, rsaOp("spki", priv), priv, extractable, usages);
      }
      case "Ed25519": {
        checkUsages(usages, ["sign", "verify"], "Ed25519");
        const [priv, pub] = edOp("gen");
        return {
          publicKey: makeKey("public", true, { name: "Ed25519" }, usages.filter((u) => u === "verify"), { pub }),
          privateKey: makeKey("private", extractable, { name: "Ed25519" }, usages.filter((u) => u === "sign"), { priv, pub }),
        };
      }
    }
    throw notSupported("algorithm: " + a.name);
  },

  async importKey(format, data, alg, extractable, usages) {
    const a = norm(alg);
    usages = [...usages];
    switch (a.name) {
      case "AES-GCM": case "AES-CBC": case "AES-CTR": return importAesLike(a, format, data, extractable, usages, ["encrypt", "decrypt", "wrapKey", "unwrapKey"]);
      case "HMAC": return importHmac(a, format, data, extractable, usages);
      case "PBKDF2": case "HKDF": {
        if (format !== "raw") throw notSupported("key format " + format);
        checkUsages(usages, ["deriveKey", "deriveBits"], a.name);
        if (extractable) throw new SyntaxError(a.name + " keys are not extractable");
        return makeKey("secret", false, { name: a.name }, usages, { raw: new Uint8Array(bytes(data)) });
      }
      case "ECDSA": case "ECDH": return importEc(a, format, data, extractable, usages);
      case "Ed25519": return importEd(a, format, data, extractable, usages);
      case "RSASSA-PKCS1-v1_5": case "RSA-PSS": case "RSA-OAEP": return importRsa(a, format, data, extractable, usages);
    }
    throw notSupported("algorithm: " + a.name);
  },

  async exportKey(format, key) {
    const m = DATA.get(key);
    if (!m) throw new TypeError("parameter 2 is not of type 'CryptoKey'.");
    if (!key.extractable) throw dom("key is not extractable", "InvalidAccessError");
    switch (key.algorithm.name) {
      case "AES-GCM": case "AES-CBC": case "AES-CTR":
        if (format === "raw") return ab(m.raw);
        if (format === "jwk") return jwkBase(key, { kty: "oct", k: b64u(m.raw), alg: "A" + m.raw.length * 8 + { "AES-GCM": "GCM", "AES-CBC": "CBC", "AES-CTR": "CTR" }[key.algorithm.name] });
        break;
      case "HMAC":
        if (format === "raw") return ab(m.raw);
        if (format === "jwk") return jwkBase(key, { kty: "oct", k: b64u(m.raw), alg: "HS" + HASH_LEN[hashName(key.algorithm.hash)] * 8 });
        break;
      case "ECDSA": case "ECDH": return exportEc(key, format, m);
      case "Ed25519": return exportEd(key, format, m);
      case "RSASSA-PKCS1-v1_5": case "RSA-PSS": case "RSA-OAEP": return exportRsa(key, format, m);
    }
    throw notSupported("key format " + format);
  },

  async sign(alg, key, data) {
    const a = norm(alg), d = bytes(data);
    switch (a.name) {
      case "HMAC": return ab(hmacOp(hashName(key.algorithm.hash), material(key, "sign", "HMAC").raw, d));
      case "ECDSA": {
        const m = material(key, "sign", "ECDSA");
        return ab(ecOp("sign", key.algorithm.namedCurve, m.priv, hashOp(hashName(a.hash), d)));
      }
      case "Ed25519": return ab(edOp("sign", material(key, "sign", "Ed25519").priv, d));
      case "RSASSA-PKCS1-v1_5": { const m = material(key, "sign", a.name); return ab(rsaOp("sign", "pkcs1", m.hash, m.priv, d, 0)); }
      case "RSA-PSS": { const m = material(key, "sign", a.name); return ab(rsaOp("sign", "pss", m.hash, m.priv, d, a.saltLength)); }
    }
    throw notSupported("algorithm: " + a.name);
  },

  async verify(alg, key, signature, data) {
    const a = norm(alg), d = bytes(data), sig = bytes(signature);
    switch (a.name) {
      case "HMAC": {
        const mac = hmacOp(hashName(key.algorithm.hash), material(key, "verify", "HMAC").raw, d);
        if (mac.length !== sig.length) return false;
        let r = 0;
        for (let i = 0; i < mac.length; i++) r |= mac[i] ^ sig[i];
        return r === 0;
      }
      case "ECDSA": {
        const m = material(key, "verify", "ECDSA");
        return ecOp("verify", key.algorithm.namedCurve, m.pub, hashOp(hashName(a.hash), d), sig);
      }
      case "Ed25519": return edOp("verify", material(key, "verify", "Ed25519").pub, d, sig);
      case "RSASSA-PKCS1-v1_5": { const m = material(key, "verify", a.name); return rsaOp("verify", "pkcs1", m.hash, m.pub, d, sig, 0); }
      case "RSA-PSS": { const m = material(key, "verify", a.name); return rsaOp("verify", "pss", m.hash, m.pub, d, sig, a.saltLength); }
    }
    throw notSupported("algorithm: " + a.name);
  },

  async encrypt(alg, key, data) { return cipherOp(alg, key, data, true); },
  async decrypt(alg, key, data) { return cipherOp(alg, key, data, false); },

  async deriveBits(alg, key, length) {
    const a = norm(alg);
    switch (a.name) {
      case "PBKDF2": {
        const m = material(key, "deriveBits", "PBKDF2");
        if (length === null || length === undefined || length % 8 !== 0) throw dom("length must be a multiple of 8", "OperationError");
        if (!(a.iterations > 0)) throw dom("iterations must be greater than zero", "OperationError");
        return ab(nodeCrypto.pbkdf2Sync(m.raw, bytes(a.salt), a.iterations, length / 8, hashName(a.hash)));
      }
      case "HKDF": {
        const m = material(key, "deriveBits", "HKDF");
        if (length === null || length === undefined || length % 8 !== 0) throw dom("length must be a multiple of 8", "OperationError");
        return ab(hkdf(hashName(a.hash), m.raw, a.salt ? bytes(a.salt) : new Uint8Array(0), a.info ? bytes(a.info) : new Uint8Array(0), length / 8));
      }
      case "ECDH": {
        const m = material(key, "deriveBits", "ECDH");
        const pm = DATA.get(a.public);
        if (!pm || a.public.type !== "public" || a.public.algorithm.name !== "ECDH" || a.public.algorithm.namedCurve !== key.algorithm.namedCurve) throw dom("public key is not a matching ECDH public key", "InvalidAccessError");
        const secret = ecOp("ecdh", key.algorithm.namedCurve, m.priv, pm.pub);
        if (length === null || length === undefined) return ab(secret);
        if (length > secret.length * 8) throw dom("derived bit length is too large", "OperationError");
        return ab(secret.subarray(0, Math.ceil(length / 8)));
      }
    }
    throw notSupported("algorithm: " + a.name);
  },

  async deriveKey(alg, baseKey, derivedAlg, extractable, usages) {
    const t = norm(derivedAlg);
    let bits;
    if (t.name === "HMAC") bits = t.length || HASH_BLOCK[hashName(t.hash)] * 8;
    else if (t.name.startsWith("AES-")) bits = t.length;
    else throw notSupported("derived key algorithm: " + t.name);
    const raw = await subtle.deriveBits(alg, baseKey, bits);
    return subtle.importKey("raw", raw, derivedAlg, extractable, usages);
  },

  async wrapKey(format, key, wrappingKey, wrapAlg) {
    const exported = await subtle.exportKey(format, key);
    const data = format === "jwk" ? new TextEncoder().encode(JSON.stringify(exported)) : exported;
    return subtle.encrypt(wrapAlg, wrappingKey, data);
  },
  async unwrapKey(format, wrapped, unwrappingKey, unwrapAlg, keyAlg, extractable, usages) {
    const data = await subtle.decrypt(unwrapAlg, unwrappingKey, wrapped);
    return subtle.importKey(format, format === "jwk" ? JSON.parse(new TextDecoder().decode(data)) : data, keyAlg, extractable, usages);
  },
};

function cipherOp(alg, key, data, encrypt) {
  const a = norm(alg), d = bytes(data);
  const usage = encrypt ? "encrypt" : "decrypt";
  switch (a.name) {
    case "RSA-OAEP": {
      const m = material(key, usage, "RSA-OAEP");
      const label = a.label ? bytes(a.label) : new Uint8Array(0);
      try { return ab(encrypt ? rsaOp("encrypt", m.hash, m.pub, d, label) : rsaOp("decrypt", m.hash, m.priv, d, label)); }
      catch { throw dom("The operation failed for an operation-specific reason", "OperationError"); }
    }
    case "AES-GCM": {
      const m = material(key, usage, "AES-GCM");
      if (a.tagLength !== undefined && a.tagLength !== 128) throw notSupported("tagLength: " + a.tagLength);
      try { return ab(aesOp("gcm", m.raw, bytes(a.iv), d, encrypt, a.additionalData ? bytes(a.additionalData) : new Uint8Array(0))); }
      catch (e) { throw dom(encrypt ? "The operation failed for an operation-specific reason" : "The operation failed for an operation-specific reason", "OperationError"); }
    }
    case "AES-CBC": {
      const m = material(key, usage, "AES-CBC");
      if (bytes(a.iv).length !== 16) throw dom("iv must be 16 bytes", "OperationError");
      try { return ab(aesOp("cbc", m.raw, bytes(a.iv), d, encrypt, undefined, true)); } catch { throw dom("The operation failed for an operation-specific reason", "OperationError"); }
    }
    case "AES-CTR": {
      const m = material(key, usage, "AES-CTR");
      if (bytes(a.counter).length !== 16) throw dom("counter must be 16 bytes", "OperationError");
      return ab(aesOp("ctr", m.raw, bytes(a.counter), d, encrypt));
    }
  }
  throw notSupported("algorithm: " + a.name);
}

class SubtleCrypto { get [Symbol.toStringTag]() { return "SubtleCrypto"; } }
for (const k of Object.keys(subtle)) Object.defineProperty(SubtleCrypto.prototype, k, { value: subtle[k], writable: true, configurable: true });
const subtleObj = new SubtleCrypto();

class Crypto {
  get subtle() { return subtleObj; }
  getRandomValues(arr) {
    if (!ArrayBuffer.isView(arr) || arr instanceof Float32Array || arr instanceof Float64Array || arr instanceof DataView) throw dom("The data argument must be an integer-type TypedArray", "TypeMismatchError");
    if (arr.byteLength > 65536) throw dom("The ArrayBufferView's byte length (" + arr.byteLength + ") exceeds the number of bytes of entropy available via this API (65536)", "QuotaExceededError");
    new Uint8Array(arr.buffer, arr.byteOffset, arr.byteLength).set(randomOp(arr.byteLength));
    return arr;
  }
  randomUUID() { return nodeCrypto.randomUUID(); }
  get [Symbol.toStringTag]() { return "Crypto"; }
}
const cryptoObj = new Crypto();

const CIPHERS = {};
for (const bits of [128, 192, 256]) for (const mode of ["cbc", "ctr", "gcm"]) CIPHERS["aes-" + bits + "-" + mode] = { bits, mode };
CIPHERS["aes128"] = CIPHERS["aes-128-cbc"]; CIPHERS["aes192"] = CIPHERS["aes-192-cbc"]; CIPHERS["aes256"] = CIPHERS["aes-256-cbc"];

const toBytes = (d, enc) => (typeof d === "string" ? Buffer.from(d, enc || "utf8") : bytes(d));
const outEnc = (b, enc) => (enc && enc !== "buffer" ? Buffer.from(b.buffer, b.byteOffset, b.byteLength).toString(enc) : Buffer.from(b.buffer, b.byteOffset, b.byteLength));
function cipherErr(code, msg) { return Object.assign(new Error(msg), { code }); }

class CipherBase {
  constructor(encrypt, algorithm, key, iv, options) {
    const spec = CIPHERS[String(algorithm).toLowerCase()];
    if (!spec) throw cipherErr("ERR_CRYPTO_UNKNOWN_CIPHER", "Unknown cipher");
    this._spec = spec; this._encrypt = encrypt;
    this._key = toBytes(key); this._iv = iv === null || iv === undefined ? new Uint8Array(0) : toBytes(iv);
    if (this._key.length !== spec.bits / 8) throw cipherErr("ERR_CRYPTO_INVALID_KEYLEN", "Invalid key length");
    if (spec.mode !== "gcm" && this._iv.length !== 16) throw cipherErr("ERR_CRYPTO_INVALID_IV", "Invalid initialization vector");
    if (spec.mode === "gcm" && !this._iv.length) throw cipherErr("ERR_CRYPTO_INVALID_IV", "Invalid initialization vector");
    this._chunks = []; this._aad = new Uint8Array(0); this._pad = true; this._done = false; this._tag = undefined;
    this._tagLen = options && options.authTagLength || 16;
  }
  setAutoPadding(v = true) { this._pad = !!v; return this; }
  setAAD(buf) { this._aad = toBytes(buf); return this; }
  update(data, inEnc, outEncoding) {
    if (this._done) throw cipherErr("ERR_CRYPTO_INVALID_STATE", "Unsupported state");
    this._chunks.push(Buffer.from(toBytes(data, inEnc)));
    return outEnc(new Uint8Array(0), outEncoding);
  }
  final(outEncoding) {
    if (this._done) throw cipherErr("ERR_CRYPTO_INVALID_STATE", "Unsupported state");
    this._done = true;
    const input = Buffer.concat(this._chunks);
    const { mode } = this._spec;
    let out;
    if (mode === "gcm") {
      if (this._encrypt) {
        const r = aesOp("gcm", this._key, this._iv, input, true, this._aad);
        out = r.subarray(0, r.length - 16);
        this._tag = Buffer.from(r.subarray(r.length - 16)).subarray(0, this._tagLen);
      } else {
        if (!this._tag) throw cipherErr("ERR_CRYPTO_INVALID_STATE", "Unsupported state or unable to authenticate data");
        out = aesOp("gcm", this._key, this._iv, Buffer.concat([input, this._tag]), false, this._aad);
      }
    } else if (mode === "ctr") out = aesOp("ctr", this._key, this._iv, input, this._encrypt);
    else out = aesOp("cbc", this._key, this._iv, input, this._encrypt, undefined, this._pad);
    return outEnc(out, outEncoding);
  }
  getAuthTag() {
    if (!this._encrypt || !this._done || this._spec.mode !== "gcm") throw cipherErr("ERR_CRYPTO_INVALID_STATE", "Invalid state for operation getAuthTag");
    return this._tag;
  }
  setAuthTag(tag) {
    if (this._encrypt || this._spec.mode !== "gcm" || this._done) throw cipherErr("ERR_CRYPTO_INVALID_STATE", "Invalid state for operation setAuthTag");
    this._tag = Buffer.from(toBytes(tag));
    return this;
  }
}
class Cipheriv extends CipherBase { constructor(a, k, iv, o) { super(true, a, k, iv, o); } }
class Decipheriv extends CipherBase { constructor(a, k, iv, o) { super(false, a, k, iv, o); } }

module.exports = {
  subtle: subtleObj, crypto: cryptoObj, webcrypto: cryptoObj, Crypto, SubtleCrypto, CryptoKey,
  createCipheriv: (a, k, iv, o) => new Cipheriv(a, k, iv, o),
  createDecipheriv: (a, k, iv, o) => new Decipheriv(a, k, iv, o),
  Cipheriv, Decipheriv,
  getCiphers: () => Object.keys(CIPHERS).sort(),
};
