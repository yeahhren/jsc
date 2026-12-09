"use strict";
const H = __host;
const hashOp = H.op("crypto.hash");
const hmacOp = H.op("crypto.hmac");
const randomOp = H.op("crypto.random");

const hashes = ["md5", "sha1", "sha224", "sha256", "sha384", "sha512"];

function toBuf(data, enc) {
  if (typeof data === "string") return Buffer.from(data, enc);
  if (data instanceof Uint8Array) return data;
  if (ArrayBuffer.isView(data)) return new Uint8Array(data.buffer, data.byteOffset, data.byteLength);
  if (data instanceof ArrayBuffer) return new Uint8Array(data);
  throw Object.assign(new TypeError('The "data" argument must be of type string or an instance of Buffer, TypedArray, or DataView. Received ' + (data === null ? "null" : typeof data)), { code: "ERR_INVALID_ARG_TYPE" });
}
function out(bytes, enc) {
  const b = Buffer.from(bytes.buffer, bytes.byteOffset, bytes.length);
  return enc && enc !== "buffer" ? b.toString(enc) : b;
}

class Hash {
  #alg; #chunks = []; #done = false;
  constructor(alg) {
    const a = String(alg).toLowerCase().replace("-", "");
    if (!hashes.includes(a)) throw Object.assign(new Error("Digest method not supported"), { code: "ERR_CRYPTO_INVALID_DIGEST" });
    this.#alg = a;
  }
  update(data, enc) {
    if (this.#done) throw Object.assign(new Error("Digest already called"), { code: "ERR_CRYPTO_HASH_FINALIZED" });
    this.#chunks.push(toBuf(data, enc));
    return this;
  }
  digest(enc) {
    if (this.#done) throw Object.assign(new Error("Digest already called"), { code: "ERR_CRYPTO_HASH_FINALIZED" });
    this.#done = true;
    return out(hashOp(this.#alg, Buffer.concat(this.#chunks)), enc);
  }
  copy() { const h = new Hash(this.#alg); h.#chunks = this.#chunks.slice(); return h; }
}
class Hmac {
  #alg; #key; #chunks = []; #done = false;
  constructor(alg, key) { this.#alg = String(alg).toLowerCase().replace("-", ""); this.#key = toBuf(key); }
  update(data, enc) { this.#chunks.push(toBuf(data, enc)); return this; }
  digest(enc) {
    if (this.#done) throw Object.assign(new Error("Digest already called"), { code: "ERR_CRYPTO_HASH_FINALIZED" });
    this.#done = true;
    return out(hmacOp(this.#alg, this.#key, Buffer.concat(this.#chunks)), enc);
  }
}

function randomBytes(n, cb) {
  const b = out(randomOp(n));
  if (cb) { process.nextTick(cb, null, b); return; }
  return b;
}
function randomFillSync(buf, offset = 0, size) {
  const view = new Uint8Array(buf.buffer || buf, buf.byteOffset || 0, buf.byteLength);
  const n = size === undefined ? view.length - offset : size;
  view.set(randomOp(n), offset);
  return buf;
}
function randomInt(min, max, cb) {
  if (max === undefined || typeof max === "function") { cb = max; max = min; min = 0; }
  const range = max - min;
  if (!Number.isSafeInteger(range) || range <= 0 || range > 2 ** 48) throw Object.assign(new RangeError('The value of "max" is out of range. It must be greater than the value of "min" (' + min + "). Received " + max), { code: "ERR_OUT_OF_RANGE" });
  const limit = 2 ** 48 - (2 ** 48 % range);
  let v;
  do { const b = randomOp(6); v = 0; for (let i = 0; i < 6; i++) v = v * 256 + b[i]; } while (v >= limit);
  const r = min + (v % range);
  if (cb) { process.nextTick(cb, null, r); return; }
  return r;
}
function randomUUID() {
  const b = randomOp(16);
  b[6] = (b[6] & 0x0f) | 0x40;
  b[8] = (b[8] & 0x3f) | 0x80;
  const h = Buffer.from(b.buffer, b.byteOffset, 16).toString("hex");
  return h.slice(0, 8) + "-" + h.slice(8, 12) + "-" + h.slice(12, 16) + "-" + h.slice(16, 20) + "-" + h.slice(20);
}
function timingSafeEqual(a, b) {
  if (a.byteLength !== b.byteLength) throw Object.assign(new RangeError("Input buffers must have the same byte length"), { code: "ERR_CRYPTO_TIMING_SAFE_EQUAL_LENGTH" });
  let r = 0;
  const x = new Uint8Array(a.buffer, a.byteOffset, a.byteLength), y = new Uint8Array(b.buffer, b.byteOffset, b.byteLength);
  for (let i = 0; i < x.length; i++) r |= x[i] ^ y[i];
  return r === 0;
}
function pbkdf2Sync(password, salt, iterations, keylen, digest) {
  const pw = toBuf(password), sl = toBuf(salt);
  const hlen = hmacOp(digest, pw, new Uint8Array(0)).length;
  const blocks = Math.ceil(keylen / hlen);
  const out2 = Buffer.alloc(blocks * hlen);
  for (let i = 1; i <= blocks; i++) {
    const ib = Buffer.alloc(4); ib.writeUInt32BE(i);
    let u = hmacOp(digest, pw, Buffer.concat([sl, ib]));
    const t = Uint8Array.from(u);
    for (let j = 1; j < iterations; j++) { u = hmacOp(digest, pw, u); for (let k = 0; k < t.length; k++) t[k] ^= u[k]; }
    out2.set(t, (i - 1) * hlen);
  }
  return out2.subarray(0, keylen);
}

function webcryptoImpl() {
  const t = globalThis.__ov_bun_ext;
  const f = t && t["overture:webcrypto"];
  if (!f) throw Object.assign(new Error("WebCrypto is not available in this build"), { code: "ERR_FEATURE_DISABLED" });
  return f();
}
const subtle = new Proxy({}, {
  get(_, k) {
    if (k === "digest") return async (alg, data) => {
      const name = (typeof alg === "string" ? alg : alg.name).toLowerCase().replace("-", "");
      const r = hashOp(name, toBuf(data));
      return r.buffer.slice(r.byteOffset, r.byteOffset + r.length);
    };
    if (typeof k === "symbol") return undefined;
    return (...a) => webcryptoImpl().subtle[k](...a);
  },
});
const webcrypto = {
  subtle,
  getRandomValues(arr) { return randomFillSync(arr); },
  randomUUID,
};

module.exports = {
  createHash: (alg, opts) => new Hash(alg),
  createHmac: (alg, key) => new Hmac(alg, key),
  hash: (alg, data, enc = "hex") => out(hashOp(String(alg).toLowerCase().replace("-", ""), toBuf(data)), enc),
  randomBytes, randomFillSync, randomFill: (b, o, s, cb) => { cb = [o, s, cb].find((x) => typeof x === "function"); randomFillSync(b); process.nextTick(cb, null, b); },
  randomInt, randomUUID, timingSafeEqual,
  pbkdf2Sync, pbkdf2: (p, s, i, k, d, cb) => { let r; try { r = pbkdf2Sync(p, s, i, k, d); } catch (e) { return process.nextTick(cb, e); } process.nextTick(cb, null, r); },
  getHashes: () => hashes.slice(),
  getRandomValues: webcrypto.getRandomValues,
  webcrypto, subtle,
  createCipheriv: (...a) => webcryptoImpl().createCipheriv(...a),
  createDecipheriv: (...a) => webcryptoImpl().createDecipheriv(...a),
  getCiphers: () => webcryptoImpl().getCiphers(),
  constants: {},
  Hash, Hmac,
};
