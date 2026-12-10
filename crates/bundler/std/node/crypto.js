"use strict";
const H = __host;
const randomOp = H.op("crypto.random");
const nHash = H.fn("crypto.hash");
const nHashInit = H.fn("crypto.hashInit");
const nHashUpdate = H.fn("crypto.hashUpdate");
const nHashDigest = H.fn("crypto.hashDigest");
const nHashCopy = H.fn("crypto.hashCopy");
const nPbkdf2 = H.fn("crypto.pbkdf2");
const nScrypt = H.fn("crypto.scrypt");
const nTimingSafeEqual = H.fn("crypto.timingSafeEqual");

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

const hashAlgs = { __proto__: null, md5: "md5", sha1: "sha1", sha224: "sha224", sha256: "sha256", sha384: "sha384", sha512: "sha512" };
function hashAlg(alg) {
  const a = hashAlgs[alg];
  return a !== undefined ? a : hashAlgs[String(alg).toLowerCase().replace("-", "")];
}
function chunk(data, enc) {
  if (typeof data === "string") return enc === undefined || enc === "utf8" || enc === "utf-8" ? data : Buffer.from(data, enc);
  if (ArrayBuffer.isView(data) || data instanceof ArrayBuffer) return data;
  return toBuf(data, enc);
}
const finalized = () => Object.assign(new Error("Digest already called"), { code: "ERR_CRYPTO_HASH_FINALIZED" });

class Hash {
  #alg; #st; #pend; #done = false;
  constructor(alg) {
    const a = hashAlg(alg);
    if (a === undefined) throw new Error("Digest method not supported");
    this.#alg = a;
  }
  update(data, enc) {
    if (this.#done) throw finalized();
    const c = chunk(data, enc);
    let st = this.#st;
    if (st === undefined) {
      if (typeof c === "string" && this.#pend === undefined) { this.#pend = c; return this; }
      st = this.#st = nHashInit(this.#alg);
      if (this.#pend !== undefined) { nHashUpdate(st, this.#pend); this.#pend = undefined; }
    }
    nHashUpdate(st, c);
    return this;
  }
  digest(enc) {
    if (this.#done) throw finalized();
    this.#done = true;
    const st = this.#st;
    return st === undefined ? nHash(this.#alg, this.#pend, enc) : nHashDigest(st, enc);
  }
  copy() {
    if (this.#done) throw finalized();
    const h = new Hash(this.#alg);
    h.#pend = this.#pend;
    if (this.#st !== undefined) h.#st = nHashCopy(this.#st);
    return h;
  }
}
class Hmac {
  #st; #done = false;
  constructor(alg, key) {
    const a = hashAlg(alg);
    if (a === undefined) throw Object.assign(new TypeError("Invalid digest: " + alg), { code: "ERR_CRYPTO_INVALID_DIGEST" });
    this.#st = nHashInit(a, chunk(key));
  }
  update(data, enc) {
    if (this.#done) throw finalized();
    nHashUpdate(this.#st, chunk(data, enc));
    return this;
  }
  digest(enc) {
    if (this.#done) throw finalized();
    this.#done = true;
    return nHashDigest(this.#st, enc);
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
const randomUUID = H.fn("crypto.randomUUID");
function bufArg(name, v) {
  if (ArrayBuffer.isView(v) || v instanceof ArrayBuffer) return v;
  throw Object.assign(new TypeError('The "' + name + '" argument must be an instance of ArrayBuffer, Buffer, TypedArray, or DataView. Received ' + (v === null ? "null" : v === undefined ? "undefined" : typeof v === "object" ? "an instance of " + (v.constructor && v.constructor.name) : "type " + typeof v + " (" + String(v) + ")")), { code: "ERR_INVALID_ARG_TYPE" });
}
function timingSafeEqual(a, b) {
  return nTimingSafeEqual(bufArg("buf1", a), bufArg("buf2", b));
}
function checkKeylen(keylen) {
  if (typeof keylen !== "number") throw Object.assign(new TypeError('The "keylen" argument must be of type number. Received type ' + typeof keylen + " (" + String(keylen) + ")"), { code: "ERR_INVALID_ARG_TYPE" });
  if (!Number.isInteger(keylen) || keylen < 0 || keylen > 2147483647) throw Object.assign(new RangeError('The value of "keylen" is out of range. It must be >= 0 && <= 2147483647. Received ' + keylen), { code: "ERR_OUT_OF_RANGE" });
}
function pbkdf2Sync(password, salt, iterations, keylen, digest) {
  checkKeylen(keylen);
  return nPbkdf2(toBuf(password), toBuf(salt), iterations, keylen, digest);
}
function scryptSync(password, salt, keylen, options) {
  checkKeylen(keylen);
  const o = options || {};
  const pick = (a, b, d) => {
    if (o[a] !== undefined && o[b] !== undefined) throw Object.assign(new TypeError("Option \"" + a + "\" cannot be used in combination with option \"" + b + "\""), { code: "ERR_INCOMPATIBLE_OPTION_PAIR" });
    return o[a] !== undefined ? o[a] : o[b] !== undefined ? o[b] : d;
  };
  const N = pick("N", "cost", 16384), r = pick("r", "blockSize", 8), p = pick("p", "parallelization", 1);
  const maxmem = o.maxmem !== undefined ? o.maxmem : 32 << 20;
  return nScrypt(toBuf(password), toBuf(salt), keylen, N, r, p, maxmem);
}
function scrypt(password, salt, keylen, options, cb) {
  if (typeof options === "function") { cb = options; options = undefined; }
  const r = scryptSync(password, salt, keylen, options);
  process.nextTick(cb, null, r);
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
      const r = nHash(name, chunk(data));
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
  hash: (alg, data, enc = "hex") => nHash(alg, chunk(data), enc),
  randomBytes, randomFillSync, randomFill: (b, o, s, cb) => { cb = [o, s, cb].find((x) => typeof x === "function"); randomFillSync(b); process.nextTick(cb, null, b); },
  randomInt, randomUUID, timingSafeEqual,
  scryptSync, scrypt, pbkdf2Sync, pbkdf2: (p, s, i, k, d, cb) => { let r; try { r = pbkdf2Sync(p, s, i, k, d); } catch (e) { return process.nextTick(cb, e); } process.nextTick(cb, null, r); },
  getHashes: () => hashes.slice(),
  getRandomValues: webcrypto.getRandomValues,
  webcrypto, subtle,
  createCipheriv: (...a) => webcryptoImpl().createCipheriv(...a),
  createDecipheriv: (...a) => webcryptoImpl().createDecipheriv(...a),
  getCiphers: () => webcryptoImpl().getCiphers(),
  constants: {},
  Hash, Hmac,
};
