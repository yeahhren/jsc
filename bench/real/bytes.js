import { createHash, createHmac, randomBytes } from "node:crypto";

let seed = 4242;
function rnd() {
  seed = (Math.imul(seed, 1103515245) + 12345) & 0x7fffffff;
  return seed / 0x80000000;
}

const PIECES = ["hello", "wörld", "日本語", "😀", "naïve café", "Ελληνικά", "\u0000", "abc123", " ", "\n", "Straße"];
function makeText(n) {
  let s = "";
  while (s.length < n) s += PIECES[(rnd() * PIECES.length) | 0];
  return s;
}

function crc32Table() {
  const t = new Uint32Array(256);
  for (let i = 0; i < 256; i++) {
    let c = i;
    for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    t[i] = c >>> 0;
  }
  return t;
}
const CRC = crc32Table();
function crc32(buf) {
  let c = 0xffffffff;
  for (let i = 0; i < buf.length; i++) c = CRC[(c ^ buf[i]) & 0xff] ^ (c >>> 8);
  return (c ^ 0xffffffff) >>> 0;
}

function base64url(buf) {
  return Buffer.from(buf).toString("base64").replace(/=+$/, "").replace(/\+/g, "-").replace(/\//g, "_");
}

function signJwt(payload, secret) {
  const header = base64url(Buffer.from(JSON.stringify({ alg: "HS256", typ: "JWT" })));
  const body = base64url(Buffer.from(JSON.stringify(payload)));
  const sig = base64url(createHmac("sha256", secret).update(header + "." + body).digest());
  return header + "." + body + "." + sig;
}
function verifyJwt(token, secret) {
  const [h, b, s] = token.split(".");
  const expect = base64url(createHmac("sha256", secret).update(h + "." + b).digest());
  if (expect !== s) return null;
  return JSON.parse(Buffer.from(b.replace(/-/g, "+").replace(/_/g, "/"), "base64").toString("utf8"));
}

function writeFrame(payload, opcode) {
  const len = payload.length;
  const hdr = len < 126 ? 2 : len < 65536 ? 4 : 10;
  const buf = Buffer.allocUnsafe(hdr + len);
  buf[0] = 0x80 | opcode;
  if (hdr === 2) buf[1] = len;
  else if (hdr === 4) { buf[1] = 126; buf.writeUInt16BE(len, 2); }
  else { buf[1] = 127; buf.writeUInt32BE(0, 2); buf.writeUInt32BE(len, 6); }
  payload.copy(buf, hdr);
  return buf;
}
function readFrames(buf) {
  const out = [];
  let off = 0;
  while (off < buf.length) {
    const op = buf[off] & 0x0f;
    let len = buf[off + 1] & 0x7f;
    let p = off + 2;
    if (len === 126) { len = buf.readUInt16BE(p); p += 2; }
    else if (len === 127) { len = buf.readUInt32BE(p + 4); p += 8; }
    out.push([op, buf.subarray(p, p + len)]);
    off = p + len;
  }
  return out;
}

const texts = [];
for (let i = 0; i < 200; i++) texts.push(makeText(200 + ((rnd() * 4000) | 0)));
const enc = new TextEncoder();
const dec = new TextDecoder();

const t = Date.now();
let acc = 0;
const digests = [];
for (let rep = 0; rep < 10; rep++) {
  for (let i = 0; i < texts.length; i++) {
    const s = texts[i];
    const u8 = enc.encode(s);
    const b = Buffer.from(s, "utf8");
    acc = (acc + u8.length + b.length + Buffer.byteLength(s)) | 0;
    const b64 = b.toString("base64");
    const back = Buffer.from(b64, "base64");
    if (!back.equals(b)) acc ^= 1;
    const hex = back.toString("hex");
    acc = (acc + hex.length + btoa(String.fromCharCode(...u8.subarray(0, 64))).length) | 0;
    if (dec.decode(u8) !== s) acc ^= 2;
    acc = (acc + crc32(u8)) | 0;
    if (rep === 0) {
      digests.push(createHash("sha256").update(b).digest("hex").slice(0, 8));
      digests.push(createHash("md5").update(s).digest("base64").slice(0, 6));
      digests.push(createHash("sha1").update(u8).digest("hex").slice(0, 6));
    }
  }
}
const secret = "s3cr3t-key";
let ok = 0;
for (let i = 0; i < 3000; i++) {
  const tok = signJwt({ sub: "user" + i, iat: 1700000000 + i, scope: ["read", "write"], name: texts[i % 50].slice(0, 20) }, secret);
  const p = verifyJwt(tok, secret);
  if (p && p.sub === "user" + i) ok++;
  acc = (acc + tok.length) | 0;
}
const frames = [];
for (let i = 0; i < 2000; i++) frames.push(writeFrame(Buffer.from(texts[i % texts.length].slice(0, (i * 37) % 3000), "utf8"), i % 2 ? 1 : 2));
const stream = Buffer.concat(frames);
let fsum = 0;
for (const [op, p] of readFrames(stream)) fsum = (fsum + op + p.length + (p.length ? p[p.length >> 1] : 0)) | 0;
const rb = randomBytes(32);
const dh = createHash("sha256");
for (const d of digests) dh.update(d);
console.log("bytes", acc, ok, fsum, stream.length, rb.length, dh.digest("hex").slice(0, 16), Date.now() - t);
