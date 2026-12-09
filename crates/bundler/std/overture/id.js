"use strict";
const crypto = require("node:crypto");

const URL_ALPHABET = "useandom-26T198340PX75pxJACKVERYMINDBUSHWOLF_GQZbfghjklqvwyzrict";
const CROCKFORD = "0123456789ABCDEFGHJKMNPQRSTVWXYZ";

function randomBytes(n) { return crypto.randomBytes(n); }

function nanoid(size = 21, alphabet = URL_ALPHABET) {
  if (alphabet.length < 2 || alphabet.length > 256) throw new RangeError("alphabet must contain 2..256 characters");
  const mask = (2 << (31 - Math.clz32((alphabet.length - 1) | 1))) - 1;
  const step = Math.ceil((1.6 * mask * size) / alphabet.length);
  let id = "";
  while (id.length < size) {
    const bytes = randomBytes(step);
    for (let i = 0; i < step && id.length < size; i++) {
      const c = alphabet[bytes[i] & mask];
      if (c) id += c;
    }
  }
  return id;
}

function customAlphabet(alphabet, size) { return (n = size) => nanoid(n, alphabet); }

function encodeTime(ms, len) {
  let out = "";
  for (let i = len - 1; i >= 0; i--) {
    const mod = ms % 32;
    out = CROCKFORD[mod] + out;
    ms = (ms - mod) / 32;
  }
  return out;
}

let lastTime = -1;
let lastRandom = null;

function ulid(time = Date.now()) {
  let random;
  if (time === lastTime && lastRandom) {
    random = lastRandom.slice();
    let i = 15;
    while (i >= 0) {
      if (random[i] === 31) { random[i] = 0; i--; } else { random[i]++; break; }
    }
  } else {
    random = Array.from(randomBytes(16), (b) => b & 31);
  }
  lastTime = time;
  lastRandom = random;
  return encodeTime(time, 10) + random.map((r) => CROCKFORD[r]).join("");
}

function decodeUlidTime(id) {
  let t = 0;
  for (const c of id.slice(0, 10)) t = t * 32 + CROCKFORD.indexOf(c);
  return t;
}

function uuidv4() { return crypto.randomUUID(); }

function uuidv7(time = Date.now()) {
  const b = randomBytes(16);
  b[0] = Math.floor(time / 2 ** 40) & 0xff;
  b[1] = Math.floor(time / 2 ** 32) & 0xff;
  b[2] = (time >>> 24) & 0xff;
  b[3] = (time >>> 16) & 0xff;
  b[4] = (time >>> 8) & 0xff;
  b[5] = time & 0xff;
  b[6] = (b[6] & 0x0f) | 0x70;
  b[8] = (b[8] & 0x3f) | 0x80;
  const h = Buffer.from(b).toString("hex");
  return h.slice(0, 8) + "-" + h.slice(8, 12) + "-" + h.slice(12, 16) + "-" + h.slice(16, 20) + "-" + h.slice(20);
}

function slug(text, { separator = "-", max = 80 } = {}) {
  const base = String(text).normalize("NFKD").replace(/[̀-ͯ]/g, "").toLowerCase().replace(/[^a-z0-9]+/g, separator).replace(new RegExp("^" + separator + "+|" + separator + "+$", "g"), "");
  return base.slice(0, max).replace(new RegExp(separator + "+$"), "");
}

module.exports = { nanoid, customAlphabet, ulid, decodeUlidTime, uuidv4, uuidv7, slug };
