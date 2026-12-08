"use strict";
const H = __host;
const crypto = require("node:crypto");
const passwordHash = H.opAsync("password.hash");
const passwordVerify = H.opAsync("password.verify");

const bytesOf = (d) => (typeof d === "string" ? Buffer.from(d) : d instanceof ArrayBuffer ? Buffer.from(d) : Buffer.from(d.buffer, d.byteOffset, d.byteLength));

const algNames = { md5: "md5", sha1: "sha1", sha224: "sha224", sha256: "sha256", sha384: "sha384", sha512: "sha512", "sha-1": "sha1", "sha-256": "sha256", "sha-384": "sha384", "sha-512": "sha512" };

class CryptoHasher {
  constructor(algorithm, hmacKey) {
    const a = algNames[String(algorithm).toLowerCase()];
    if (!a) throw new Error("Unsupported algorithm " + algorithm);
    this.algorithm = String(algorithm).toLowerCase();
    this._hmac = hmacKey !== undefined;
    this._h = this._hmac ? crypto.createHmac(a, bytesOf(hmacKey)) : crypto.createHash(a);
    this._a = a; this._key = hmacKey;
    this.byteLength = { md5: 16, sha1: 20, sha224: 28, sha256: 32, sha384: 48, sha512: 64 }[a];
  }
  update(d, enc) { this._h.update(typeof d === "string" && enc ? Buffer.from(d, enc) : bytesOf(d)); return this; }
  digest(enc) {
    const out = this._h.digest();
    if (enc === undefined) return out;
    if (enc === "hex" || enc === "base64" || enc === "base64url") return out.toString(enc);
    if (enc instanceof Uint8Array) { enc.set(out); return enc; }
    return out;
  }
  copy() { const c = new CryptoHasher(this.algorithm, this._key); c._h = this._h.copy ? this._h.copy() : c._h; return c; }
  static hash(alg, data, enc) { return new CryptoHasher(alg).update(data).digest(enc); }
  static get algorithms() { return ["md5", "sha1", "sha224", "sha256", "sha384", "sha512"]; }
}

const shaClass = (alg) => class {
  constructor() { this._h = new CryptoHasher(alg); }
  update(d) { this._h.update(d); return this; }
  digest(enc) { return this._h.digest(enc); }
  static hash(d, enc) { return CryptoHasher.hash(alg, d, enc); }
  static get byteLength() { return new CryptoHasher(alg).byteLength; }
};

function crc32(data, seed = 0) { return require("node:zlib").crc32(bytesOf(data), seed) >>> 0; }
function adler32(data) {
  const b = bytesOf(data);
  let a = 1, s = 0;
  for (let i = 0; i < b.length; i++) { a = (a + b[i]) % 65521; s = (s + a) % 65521; }
  return ((s << 16) | a) >>> 0;
}
const imul = Math.imul;
const rotl32 = (x, r) => ((x << r) | (x >>> (32 - r))) >>> 0;
function xxHash32(data, seed = 0) {
  const b = bytesOf(data), len = b.length, P1 = 2654435761, P2 = 2246822519, P3 = 3266489917, P4 = 668265263, P5 = 374761393;
  const rd = (i) => (b[i] | (b[i + 1] << 8) | (b[i + 2] << 16) | (b[i + 3] << 24)) >>> 0;
  let i = 0, h;
  if (len >= 16) {
    let v1 = (seed + P1 + P2) >>> 0, v2 = (seed + P2) >>> 0, v3 = seed >>> 0, v4 = (seed - P1) >>> 0;
    const round = (acc, inp) => imul(rotl32((acc + imul(inp, P2)) >>> 0, 13), P1) >>> 0;
    for (; i <= len - 16; i += 16) { v1 = round(v1, rd(i)); v2 = round(v2, rd(i + 4)); v3 = round(v3, rd(i + 8)); v4 = round(v4, rd(i + 12)); }
    h = (rotl32(v1, 1) + rotl32(v2, 7) + rotl32(v3, 12) + rotl32(v4, 18)) >>> 0;
  } else h = (seed + P5) >>> 0;
  h = (h + len) >>> 0;
  for (; i <= len - 4; i += 4) h = imul(rotl32((h + imul(rd(i), P3)) >>> 0, 17), P4) >>> 0;
  for (; i < len; i++) h = imul(rotl32((h + imul(b[i], P5)) >>> 0, 11), P1) >>> 0;
  h ^= h >>> 15; h = imul(h, P2) >>> 0; h ^= h >>> 13; h = imul(h, P3) >>> 0; h ^= h >>> 16;
  return h >>> 0;
}
const M64 = (1n << 64n) - 1n;
const rotl64 = (x, r) => ((x << BigInt(r)) | (x >> BigInt(64 - r))) & M64;
function xxHash64(data, seed = 0n) {
  const b = bytesOf(data), len = b.length;
  seed = BigInt.asUintN(64, BigInt(seed));
  const P1 = 11400714785074694791n, P2 = 14029467366897019727n, P3 = 1609587929392839161n, P4 = 9650029242287828579n, P5 = 2870177450012600261n;
  const rd64 = (i) => { let v = 0n; for (let k = 7; k >= 0; k--) v = (v << 8n) | BigInt(b[i + k]); return v; };
  const rd32 = (i) => BigInt((b[i] | (b[i + 1] << 8) | (b[i + 2] << 16) | (b[i + 3] << 24)) >>> 0);
  const round = (acc, inp) => (rotl64((acc + inp * P2) & M64, 31) * P1) & M64;
  const merge = (h, v) => ((h ^ round(0n, v)) * P1 + P4) & M64;
  let i = 0, h;
  if (len >= 32) {
    let v1 = (seed + P1 + P2) & M64, v2 = (seed + P2) & M64, v3 = seed, v4 = (seed - P1) & M64;
    for (; i <= len - 32; i += 32) { v1 = round(v1, rd64(i)); v2 = round(v2, rd64(i + 8)); v3 = round(v3, rd64(i + 16)); v4 = round(v4, rd64(i + 24)); }
    h = (rotl64(v1, 1) + rotl64(v2, 7) + rotl64(v3, 12) + rotl64(v4, 18)) & M64;
    h = merge(h, v1); h = merge(h, v2); h = merge(h, v3); h = merge(h, v4);
  } else h = (seed + P5) & M64;
  h = (h + BigInt(len)) & M64;
  for (; i <= len - 8; i += 8) h = (rotl64(h ^ round(0n, rd64(i)), 27) * P1 + P4) & M64;
  if (i <= len - 4) { h = (rotl64(h ^ ((rd32(i) * P1) & M64), 23) * P2 + P3) & M64; i += 4; }
  for (; i < len; i++) h = (rotl64(h ^ ((BigInt(b[i]) * P5) & M64), 11) * P1) & M64;
  h ^= h >> 33n; h = (h * P2) & M64; h ^= h >> 29n; h = (h * P3) & M64; h ^= h >> 32n;
  return h;
}
function murmur32v3(data, seed = 0) {
  const b = bytesOf(data), len = b.length, c1 = 0xcc9e2d51, c2 = 0x1b873593;
  let h = seed >>> 0, i = 0;
  for (; i <= len - 4; i += 4) {
    let k = (b[i] | (b[i + 1] << 8) | (b[i + 2] << 16) | (b[i + 3] << 24)) >>> 0;
    k = imul(k, c1); k = rotl32(k, 15); k = imul(k, c2);
    h ^= k; h = rotl32(h, 13); h = (imul(h, 5) + 0xe6546b64) >>> 0;
  }
  let k = 0;
  switch (len & 3) { case 3: k ^= b[i + 2] << 16; case 2: k ^= b[i + 1] << 8; case 1: k ^= b[i]; k = imul(k, c1); k = rotl32(k, 15); k = imul(k, c2); h ^= k; }
  h ^= len; h ^= h >>> 16; h = imul(h, 0x85ebca6b); h ^= h >>> 13; h = imul(h, 0xc2b2ae35); h ^= h >>> 16;
  return h >>> 0;
}

const M = 0xffffffffffffffffn;
const S = [0xa0761d6478bd642fn, 0xe7037ed1a0b428dbn, 0x8ebc6af09c88c6e3n, 0x589965cc75374cc3n, 0x1d8e4e27c47d124fn];
function mix(a, b) { const p = a * b; return (p & M) ^ (p >> 64n); }
function wyhash64(data, seed = 0n) {
  const b = bytesOf(data);
  const len = b.length;
  const r8 = (i) => { let v = 0n; for (let k = 7; k >= 0; k--) v = (v << 8n) | BigInt(b[i + k]); return v; };
  const r4 = (i) => BigInt((b[i] | (b[i + 1] << 8) | (b[i + 2] << 16) | (b[i + 3] << 24)) >>> 0);
  seed = BigInt.asUintN(64, seed);
  seed = seed ^ mix(seed ^ S[0], S[1]);
  let a, bb;
  if (len <= 16) {
    if (len >= 4) {
      const end = len - 4, quarter = (len >>> 3) << 2;
      a = (r4(0) << 32n) | r4(quarter);
      bb = (r4(end) << 32n) | r4(end - quarter);
    } else if (len > 0) {
      a = (BigInt(b[0]) << 16n) | (BigInt(b[len >>> 1]) << 8n) | BigInt(b[len - 1]);
      bb = 0n;
    } else { a = 0n; bb = 0n; }
  } else {
    let i = 0;
    if (len >= 48) {
      let s0 = seed, s1 = seed, s2 = seed;
      while (i + 48 < len) {
        s0 = mix(r8(i) ^ S[1], r8(i + 8) ^ s0);
        s1 = mix(r8(i + 16) ^ S[2], r8(i + 24) ^ s1);
        s2 = mix(r8(i + 32) ^ S[3], r8(i + 40) ^ s2);
        i += 48;
      }
      seed = s0 ^ s1 ^ s2;
    }
    while (i + 16 < len) { seed = mix(r8(i) ^ S[1], r8(i + 8) ^ seed); i += 16; }
    a = r8(len - 16); bb = r8(len - 8);
  }
  a ^= S[1]; bb ^= seed;
  const p = a * bb; a = p & M; bb = p >> 64n;
  return mix(a ^ S[0] ^ BigInt(len), bb ^ S[1]);
}

const wyhash = (data, seed = 0n) => wyhash64(data, BigInt(seed));
const hash = Object.assign(wyhash, { wyhash, crc32, adler32, xxHash32, xxHash64, murmur32v3 });

const password = {
  async hash(pw, opts = "argon2id") {
    const o = typeof opts === "string" ? { algorithm: opts } : opts;
    const alg = o.algorithm || "argon2id";
    return passwordHash(alg, bytesOf(pw), alg === "bcrypt" ? o.cost || 0 : o.memoryCost || 0, o.timeCost || 0);
  },
  async verify(pw, hashStr) { return passwordVerify(bytesOf(pw), String(hashStr)); },
  hashSync() { throw new Error("Bun.password.hashSync is not supported; use Bun.password.hash"); },
  verifySync() { throw new Error("Bun.password.verifySync is not supported; use Bun.password.verify"); },
};

module.exports = {
  hash, CryptoHasher, password,
  SHA1: shaClass("sha1"), SHA224: shaClass("sha224"), SHA256: shaClass("sha256"), SHA384: shaClass("sha384"), SHA512: shaClass("sha512"), MD5: shaClass("md5"),
  SHA512_256: undefined, MD4: undefined,
  sha: (d, enc) => CryptoHasher.hash("sha256", d, enc),
};
