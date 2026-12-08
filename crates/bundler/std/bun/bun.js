"use strict";
const H = __host;
const fs = require("node:fs");
const fsp = require("node:fs/promises");
const path = require("node:path");
const nodeUrl = require("node:url");
const util = require("node:util");
const { Blob } = require("overture:blob");
const { ReadableStream } = require("overture:streams");
const { isDeepEqual } = require("overture:deep");

const mimeTypes = {
  html: "text/html;charset=utf-8", htm: "text/html;charset=utf-8", css: "text/css;charset=utf-8", js: "text/javascript;charset=utf-8", mjs: "text/javascript;charset=utf-8", cjs: "text/javascript;charset=utf-8",
  ts: "text/javascript;charset=utf-8", tsx: "text/javascript;charset=utf-8", jsx: "text/javascript;charset=utf-8", json: "application/json;charset=utf-8", txt: "text/plain;charset=utf-8", md: "text/markdown;charset=utf-8",
  xml: "application/xml;charset=utf-8", csv: "text/csv;charset=utf-8", svg: "image/svg+xml", png: "image/png", jpg: "image/jpeg", jpeg: "image/jpeg", gif: "image/gif", webp: "image/webp", avif: "image/avif", ico: "image/x-icon",
  pdf: "application/pdf", zip: "application/zip", gz: "application/gzip", wasm: "application/wasm", mp3: "audio/mpeg", wav: "audio/wav", ogg: "audio/ogg", mp4: "video/mp4", webm: "video/webm", woff: "font/woff", woff2: "font/woff2",
  ttf: "font/ttf", otf: "font/otf", yaml: "application/yaml", yml: "application/yaml", toml: "application/toml",
};

function mimeFor(p) {
  const ext = path.extname(String(p)).slice(1).toLowerCase();
  return mimeTypes[ext] || "application/octet-stream";
}

function toPathOrFd(p) {
  if (typeof p === "number") return p;
  if (p instanceof URL) return nodeUrl.fileURLToPath(p);
  if (typeof p === "string") return p.startsWith("file://") ? nodeUrl.fileURLToPath(p) : p;
  if (p instanceof Uint8Array) return Buffer.from(p).toString();
  throw new TypeError("Expected a path string, URL, or file descriptor");
}

class BunFile extends Blob {
  constructor(target, options = {}, range) {
    super([], { type: options.type });
    this._target = target;
    this._explicitType = options.type !== undefined;
    this._range = range || null;
  }
  get name() { return typeof this._target === "string" ? this._target : undefined; }
  get type() { return this._explicitType ? this._type : typeof this._target === "string" ? mimeFor(this._target) : "application/octet-stream"; }
  get size() {
    try {
      const s = typeof this._target === "number" ? fs.fstatSync(this._target) : fs.statSync(this._target);
      const total = s.size;
      if (!this._range) return total;
      const start = Math.min(this._range[0], total), end = Math.min(this._range[1], total);
      return Math.max(0, end - start);
    } catch { return 0; }
  }
  get lastModified() { try { return fs.statSync(this._target).mtimeMs; } catch { return 0; } }
  get _bytes() { return this._readSync(); }
  set _bytes(v) {}
  _readSync() {
    let buf;
    if (typeof this._target === "number") {
      if (this._target === 0) buf = Buffer.concat(this._stdinChunks || []);
      else buf = fs.readFileSync(this._target);
    } else buf = fs.readFileSync(this._target);
    if (this._range) buf = buf.subarray(this._range[0], this._range[1]);
    return new Uint8Array(buf.buffer, buf.byteOffset, buf.length);
  }
  async _read() {
    if (this._target === 0) {
      const chunks = [];
      for await (const c of process.stdin) chunks.push(Buffer.from(c));
      const all = Buffer.concat(chunks);
      return new Uint8Array(all.buffer, all.byteOffset, all.length);
    }
    let buf = await fsp.readFile(this._target);
    if (this._range) buf = buf.subarray(this._range[0], this._range[1]);
    return new Uint8Array(buf.buffer, buf.byteOffset, buf.length);
  }
  async text() { return new util.TextDecoder().decode(await this._read()); }
  async json() { return JSON.parse(await this.text()); }
  async arrayBuffer() { const b = await this._read(); return b.buffer.slice(b.byteOffset, b.byteOffset + b.byteLength); }
  async bytes() { return new Uint8Array(await this._read()); }
  async formData() { return new Response(await this.arrayBuffer(), { headers: { "content-type": this.type } }).formData(); }
  stream(chunkSize = 65536) {
    const target = this._target;
    if (target === 0) {
      const it = process.stdin[Symbol.asyncIterator]();
      return new ReadableStream({ async pull(c) { const r = await it.next(); if (r.done) c.close(); else c.enqueue(new Uint8Array(r.value)); } });
    }
    let fd = null, pos = this._range ? this._range[0] : 0;
    const end = this._range ? this._range[1] : Infinity;
    return new ReadableStream({
      async start() { fd = typeof target === "number" ? target : await fsp.open(target, "r"); },
      async pull(c) {
        const want = Math.min(chunkSize, end - pos);
        if (want <= 0) { c.close(); return; }
        const b = Buffer.allocUnsafe(want);
        const r = typeof fd === "number" ? { bytesRead: fs.readSync(fd, b, 0, want, pos) } : await fd.read(b, 0, want, pos);
        if (r.bytesRead === 0) { c.close(); return; }
        pos += r.bytesRead;
        c.enqueue(new Uint8Array(b.buffer, b.byteOffset, r.bytesRead));
      },
      async cancel() { if (fd && typeof fd !== "number") await fd.close(); },
    }, { highWaterMark: 1 });
  }
  slice(start = 0, end, type) {
    if (typeof end === "string") { type = end; end = undefined; }
    const total = this.size;
    const base = this._range ? this._range[0] : 0;
    start = start < 0 ? Math.max(total + start, 0) : Math.min(start, total);
    end = end === undefined ? total : end < 0 ? Math.max(total + end, 0) : Math.min(end, total);
    return new BunFile(this._target, { type: type === undefined && !this._explicitType ? undefined : type || this.type }, [base + start, base + Math.max(start, end)]);
  }
  async exists() { try { await fsp.access(this._target); return true; } catch { return false; } }
  async stat() { return fsp.stat(this._target); }
  async delete() { await fsp.unlink(this._target); }
  async unlink() { return this.delete(); }
  writer(options = {}) { return new FileSink(this._target, options); }
  async write(data, options) { return write(this, data, options); }
  toString() { return typeof this._target === "string" ? "[object BunFile]" : "[object BunFile]"; }
  get [Symbol.toStringTag]() { return "BunFile"; }
  [Symbol.for("nodejs.util.inspect.custom")]() {
    return "FileRef (" + this.size + " bytes) " + (typeof this._target === "string" ? "{\n  name: " + JSON.stringify(this._target) + ",\n  lastModified: " + this.lastModified + "\n}" : "{}");
  }
}

class FileSink {
  constructor(target, options) {
    this._target = target;
    this._hwm = options.highWaterMark || 65536;
    this._buf = [];
    this._len = 0;
    this._fd = null;
    this._ended = false;
    this._written = 0;
    this._opts = options;
  }
  _open() {
    if (this._fd === null) this._fd = typeof this._target === "number" ? this._target : fs.openSync(this._target, this._opts.append ? "a" : "w");
  }
  write(chunk) {
    const b = typeof chunk === "string" ? Buffer.from(chunk) : chunk instanceof ArrayBuffer ? Buffer.from(chunk) : Buffer.from(chunk.buffer, chunk.byteOffset, chunk.byteLength);
    this._buf.push(b); this._len += b.length;
    if (this._len >= this._hwm) this.flush();
    return b.length;
  }
  flush() {
    this._open();
    if (this._len) {
      const all = Buffer.concat(this._buf);
      this._buf = []; this._len = 0;
      fs.writeSync(this._fd, all);
      this._written += all.length;
    }
    return this._written;
  }
  end() {
    const n = this.flush();
    if (typeof this._target !== "number" && this._fd !== null) fs.closeSync(this._fd);
    this._ended = true;
    return n;
  }
  start() {}
  ref() {} unref() {}
}

async function write(dest, data, options = {}) {
  let target;
  if (dest instanceof BunFile) target = dest._target;
  else target = toPathOrFd(dest);
  let bytes;
  if (typeof data === "string") bytes = Buffer.from(data);
  else if (data instanceof BunFile && typeof target !== "number") {
    if (options.createPath !== false) fs.mkdirSync(path.dirname(target), { recursive: true });
    await fsp.copyFile(data._target, target);
    return data.size;
  } else if (data instanceof Blob) bytes = Buffer.from(await data.arrayBuffer());
  else if (data instanceof Response || (typeof Request !== "undefined" && data instanceof Request)) bytes = Buffer.from(await data.arrayBuffer());
  else if (data instanceof ArrayBuffer) bytes = Buffer.from(data);
  else if (ArrayBuffer.isView(data)) bytes = Buffer.from(data.buffer, data.byteOffset, data.byteLength);
  else if (data instanceof ReadableStream) { const parts = []; for await (const c of data) parts.push(Buffer.from(c)); bytes = Buffer.concat(parts); }
  else bytes = Buffer.from(String(data));
  if (typeof target === "number") { fs.writeSync(target, bytes); return bytes.length; }
  if (options.createPath !== false) fs.mkdirSync(path.dirname(path.resolve(target)), { recursive: true });
  await fsp.writeFile(target, bytes, { mode: options.mode });
  return bytes.length;
}

function file(p, options) {
  if (p instanceof BunFile) return p;
  return new BunFile(toPathOrFd(p), options);
}

function which(cmd, options = {}) {
  const sep = process.platform === "win32" ? ";" : ":";
  const exts = process.platform === "win32" ? (process.env.PATHEXT || ".EXE;.CMD;.BAT;.COM").split(";") : [""];
  if (path.isAbsolute(cmd) || cmd.includes("/") || cmd.includes("\\")) {
    const base = path.resolve(options.cwd || process.cwd(), cmd);
    for (const e of ["", ...exts]) if (isFile(base + e)) return base + e;
    return null;
  }
  const dirs = (options.PATH !== undefined ? options.PATH : process.env.PATH || process.env.Path || "").split(sep).filter(Boolean);
  for (const d of dirs) for (const e of exts) {
    const p = path.join(d, cmd + e.toLowerCase());
    if (isFile(p)) return p;
    const p2 = path.join(d, cmd + e);
    if (isFile(p2)) return p2;
  }
  return null;
}
function isFile(p) { try { return fs.statSync(p).isFile(); } catch { return false; } }

function deepMatch(subset, obj) {
  if (subset === obj) return true;
  if (subset === null || typeof subset !== "object" || obj === null || typeof obj !== "object") return Object.is(subset, obj);
  if (Array.isArray(subset)) return Array.isArray(obj) && subset.length === obj.length && subset.every((v, i) => deepMatch(v, obj[i]));
  for (const k of Object.keys(subset)) if (!(k in obj) || !deepMatch(subset[k], obj[k])) return false;
  return true;
}

function escapeHTML(v) {
  return String(v).replace(/[&<>"']/g, (c) => (c === "&" ? "&amp;" : c === "<" ? "&lt;" : c === ">" ? "&gt;" : c === '"' ? "&quot;" : "&#x27;"));
}

const wide = [[0x1100, 0x115f], [0x2e80, 0x303e], [0x3041, 0x33ff], [0x3400, 0x4dbf], [0x4e00, 0x9fff], [0xa000, 0xa4cf], [0xac00, 0xd7a3], [0xf900, 0xfaff], [0xfe30, 0xfe6f], [0xff00, 0xff60], [0xffe0, 0xffe6], [0x1f300, 0x1f64f], [0x1f900, 0x1f9ff], [0x20000, 0x3fffd]];
function stringWidth(str, opts = {}) {
  let s = String(str);
  if (!opts.countAnsiEscapeCodes) s = s.replace(/\x1b\[[0-9;?]*[ -\/]*[@-~]|\x1b\][^\x07\x1b]*(\x07|\x1b\\)/g, "");
  let w = 0;
  for (const ch of s) {
    const c = ch.codePointAt(0);
    if (c < 32 || (c >= 0x7f && c < 0xa0)) continue;
    if ((c >= 0x300 && c <= 0x36f) || (c >= 0x200b && c <= 0x200f) || (c >= 0xfe00 && c <= 0xfe0f) || c === 0x200d) continue;
    w += wide.some(([a, b]) => c >= a && c <= b) ? 2 : 1;
  }
  return w;
}

async function streamParts(stream) {
  const out = [];
  const reader = stream.getReader();
  for (;;) { const { value, done } = await reader.read(); if (done) break; out.push(value); }
  return out;
}
const asBytes = (v) => (typeof v === "string" ? Buffer.from(v) : v instanceof ArrayBuffer ? new Uint8Array(v) : new Uint8Array(v.buffer, v.byteOffset, v.byteLength));

function concatArrayBuffers(chunks, maxLength, asUint8Array) {
  const parts = chunks.map(asBytes);
  let total = parts.reduce((n, p) => n + p.length, 0);
  if (maxLength !== undefined) total = Math.min(total, maxLength);
  const out = new Uint8Array(total);
  let o = 0;
  for (const p of parts) { if (o >= total) break; const n = Math.min(p.length, total - o); out.set(p.subarray(0, n), o); o += n; }
  return asUint8Array ? out : out.buffer;
}

class ArrayBufferSink {
  constructor() { this._chunks = []; this._opts = {}; }
  start(options = {}) { this._opts = options; this._chunks = []; }
  write(c) { const b = asBytes(c); this._chunks.push(new Uint8Array(b)); return b.length; }
  flush() { const r = concatArrayBuffers(this._chunks, undefined, this._opts.asUint8Array); this._chunks = []; return r; }
  end() { return this.flush(); }
}

function resolveSync(spec, parent) {
  const base = parent ? (parent.startsWith("file:") ? nodeUrl.fileURLToPath(parent) : parent) : process.cwd();
  const dir = fs.existsSync(base) && fs.statSync(base).isDirectory() ? base : path.dirname(base);
  if (spec.startsWith("./") || spec.startsWith("../") || path.isAbsolute(spec)) {
    const full = path.resolve(dir, spec);
    for (const e of ["", ".ts", ".tsx", ".js", ".jsx", ".mjs", ".cjs", ".json", "/index.ts", "/index.js"]) if (isFile(full + e)) return full + e;
    throw Object.assign(new Error("Cannot find module '" + spec + "' from '" + dir + "'"), { code: "ERR_MODULE_NOT_FOUND" });
  }
  let d = dir;
  for (;;) {
    const pkg = path.join(d, "node_modules", spec);
    for (const e of ["", ".js", ".ts", "/index.js", "/index.ts"]) if (isFile(pkg + e)) return pkg + e;
    try {
      const j = JSON.parse(fs.readFileSync(path.join(pkg, "package.json"), "utf8"));
      const main = j.module || j.main || "index.js";
      for (const e of ["", ".js"]) if (isFile(path.join(pkg, main + e))) return path.join(pkg, main + e);
    } catch {}
    const up = path.dirname(d);
    if (up === d) break;
    d = up;
  }
  throw Object.assign(new Error("Cannot find package '" + spec + "' from '" + dir + "'"), { code: "ERR_MODULE_NOT_FOUND" });
}

function randomUUIDv7(encoding = "hex", timestamp = Date.now()) {
  const b = Buffer.alloc(16);
  require("node:crypto").randomFillSync(b);
  const t = BigInt(timestamp);
  b[0] = Number((t >> 40n) & 0xffn); b[1] = Number((t >> 32n) & 0xffn); b[2] = Number((t >> 24n) & 0xffn);
  b[3] = Number((t >> 16n) & 0xffn); b[4] = Number((t >> 8n) & 0xffn); b[5] = Number(t & 0xffn);
  b[6] = (b[6] & 0x0f) | 0x70; b[8] = (b[8] & 0x3f) | 0x80;
  if (encoding === "buffer") return b;
  const h = b.toString("hex");
  if (encoding === "base64") return b.toString("base64");
  if (encoding === "base64url") return b.toString("base64url");
  return h.slice(0, 8) + "-" + h.slice(8, 12) + "-" + h.slice(12, 16) + "-" + h.slice(16, 20) + "-" + h.slice(20);
}

const stdinFile = new BunFile(0, { type: "application/octet-stream" });
const stdoutFile = new BunFile(1, { type: "application/octet-stream" });
const stderrFile = new BunFile(2, { type: "application/octet-stream" });

const zlib = () => require("node:zlib");
const unsupported = (name) => () => { throw new Error("Bun." + name + " is not supported by Overture"); };

const Bun = {
  version: "1.2.0",
  revision: "overture",
  isMainThread: true,
  argv: process.argv,
  env: process.env,
  main: process.argv[1] ? path.resolve(process.argv[1]) : "",
  origin: "",
  stdin: stdinFile,
  stdout: stdoutFile,
  stderr: stderrFile,
  enableANSIColors: !process.env.NO_COLOR,
  file, write, which, deepMatch, escapeHTML, stringWidth, concatArrayBuffers, ArrayBufferSink, resolveSync, randomUUIDv7,
  BunFile,
  deepEquals: (a, b, strict) => isDeepEqual(a, b, !!strict),
  inspect: Object.assign((v, opts) => util.inspect(v, opts), { custom: Symbol.for("nodejs.util.inspect.custom") }),
  sleep: (ms) => new Promise((r) => setTimeout(r, ms instanceof Date ? Math.max(0, ms.getTime() - Date.now()) : ms)),
  sleepSync: (ms) => { H.op("sleep")(ms); },
  nanoseconds: () => Number(process.hrtime.bigint()),
  gc: (sync) => { if (typeof globalThis.gc === "function") globalThis.gc(); },
  pathToFileURL: (p) => nodeUrl.pathToFileURL(p),
  fileURLToPath: (u) => nodeUrl.fileURLToPath(u),
  resolve: async (spec, parent) => resolveSync(spec, parent),
  peek: Object.assign((p) => p, { status: () => "pending" }),
  openInEditor() {},
  mmap: (p) => new Uint8Array(fs.readFileSync(p)),
  fetch: (...a) => globalThis.fetch(...a),
  readableStreamToText: async (s) => (await streamParts(s)).map((c) => (typeof c === "string" ? c : new util.TextDecoder().decode(c, { stream: true }))).join(""),
  readableStreamToArrayBuffer: async (s) => concatArrayBuffers(await streamParts(s)),
  readableStreamToBytes: async (s) => concatArrayBuffers(await streamParts(s), undefined, true),
  readableStreamToBlob: async (s) => new Blob(await streamParts(s)),
  readableStreamToArray: (s) => streamParts(s),
  readableStreamToJSON: async (s) => JSON.parse(await Bun.readableStreamToText(s)),
  readableStreamToFormData: async (s, boundary) => new Response(await Bun.readableStreamToBytes(s), { headers: { "content-type": boundary ? "multipart/form-data; boundary=" + boundary : "application/x-www-form-urlencoded" } }).formData(),
  gzipSync: (d, o) => zlib().gzipSync(d, o),
  gunzipSync: (d) => zlib().gunzipSync(d),
  deflateSync: (d, o) => zlib().deflateRawSync(d, o),
  inflateSync: (d) => zlib().inflateRawSync(d),
  indexOfLine(buf, offset = 0) { const b = asBytes(buf); const i = b.indexOf(10, offset); return i; },
  build: unsupported("build"),
  Transpiler: class Transpiler { constructor() { throw new Error("Bun.Transpiler is not supported by Overture"); } },
  generateHeapSnapshot: unsupported("generateHeapSnapshot"),
  unsafe: { gcAggressionLevel: () => 0, arrayBufferToString: (b) => new util.TextDecoder().decode(b), mimalloc: {} },
};

const FEATURES = {
  serve: "bun:serve", ServeOptions: "bun:serve",
  $: "bun:shell", Shell: "bun:shell", ShellPromise: "bun:shell", ShellError: "bun:shell",
  spawn: "bun:spawn", spawnSync: "bun:spawn",
  Glob: "bun:glob",
  connect: "bun:sockets", listen: "bun:sockets", udpSocket: "bun:sockets", dns: "bun:sockets",
  semver: "bun:semver",
  TOML: "bun:formats", YAML: "bun:formats", JSONC: "bun:formats", JSON5: "bun:formats",
  hash: "bun:hash", CryptoHasher: "bun:hash", SHA1: "bun:hash", SHA224: "bun:hash", SHA256: "bun:hash", SHA384: "bun:hash", SHA512: "bun:hash", SHA512_256: "bun:hash", MD4: "bun:hash", MD5: "bun:hash", password: "bun:hash", sha: "bun:hash",
};

const ext = globalThis.__ov_bun_ext || {};
for (const prop of Object.keys(FEATURES)) {
  const loader = ext[FEATURES[prop]];
  if (loader) {
    Object.defineProperty(Bun, prop, {
      configurable: true, enumerable: true,
      get() { const v = loader()[prop]; Object.defineProperty(Bun, prop, { value: v, writable: true, configurable: true, enumerable: true }); return v; },
      set(v) { Object.defineProperty(Bun, prop, { value: v, writable: true, configurable: true, enumerable: true }); },
    });
  } else {
    Object.defineProperty(Bun, prop, {
      configurable: true, enumerable: false,
      get() { throw new Error("Bun." + prop + " was not linked into this program"); },
    });
  }
}

Object.defineProperty(Bun, Symbol.toStringTag, { value: "Bun", configurable: true });
Bun.default = Bun;
module.exports = Bun;
