"use strict";
const H = __host;
const { Transform } = require("node:stream");
const run = H.op("zlib.run");
const runAsync = H.opAsync("zlib.run");
const crcOp = H.op("zlib.crc32");

const constants = {
  Z_NO_FLUSH: 0, Z_PARTIAL_FLUSH: 1, Z_SYNC_FLUSH: 2, Z_FULL_FLUSH: 3, Z_FINISH: 4, Z_BLOCK: 5,
  Z_OK: 0, Z_STREAM_END: 1, Z_NEED_DICT: 2, Z_ERRNO: -1, Z_STREAM_ERROR: -2, Z_DATA_ERROR: -3, Z_MEM_ERROR: -4, Z_BUF_ERROR: -5, Z_VERSION_ERROR: -6,
  Z_NO_COMPRESSION: 0, Z_BEST_SPEED: 1, Z_BEST_COMPRESSION: 9, Z_DEFAULT_COMPRESSION: -1,
  Z_FILTERED: 1, Z_HUFFMAN_ONLY: 2, Z_RLE: 3, Z_FIXED: 4, Z_DEFAULT_STRATEGY: 0, ZLIB_VERNUM: 4880,
  DEFLATE: 1, INFLATE: 2, GZIP: 3, GUNZIP: 4, DEFLATERAW: 5, INFLATERAW: 6, UNZIP: 7, BROTLI_DECODE: 8, BROTLI_ENCODE: 9,
  Z_MIN_WINDOWBITS: 8, Z_MAX_WINDOWBITS: 15, Z_DEFAULT_WINDOWBITS: 15, Z_MIN_CHUNK: 64, Z_MAX_CHUNK: Infinity, Z_DEFAULT_CHUNK: 16384,
  Z_MIN_MEMLEVEL: 1, Z_MAX_MEMLEVEL: 9, Z_DEFAULT_MEMLEVEL: 8, Z_MIN_LEVEL: -1, Z_MAX_LEVEL: 9, Z_DEFAULT_LEVEL: -1,
  BROTLI_OPERATION_PROCESS: 0, BROTLI_OPERATION_FLUSH: 1, BROTLI_OPERATION_FINISH: 2, BROTLI_OPERATION_EMIT_METADATA: 3,
  BROTLI_PARAM_MODE: 0, BROTLI_MODE_GENERIC: 0, BROTLI_MODE_TEXT: 1, BROTLI_MODE_FONT: 2, BROTLI_DEFAULT_MODE: 0,
  BROTLI_PARAM_QUALITY: 1, BROTLI_MIN_QUALITY: 0, BROTLI_MAX_QUALITY: 11, BROTLI_DEFAULT_QUALITY: 11,
  BROTLI_PARAM_LGWIN: 2, BROTLI_MIN_WINDOW_BITS: 10, BROTLI_MAX_WINDOW_BITS: 24, BROTLI_DEFAULT_WINDOW: 22, BROTLI_PARAM_SIZE_HINT: 5,
};

const codes = { Z_OK: 0, Z_STREAM_END: 1, Z_NEED_DICT: 2, Z_ERRNO: -1, Z_STREAM_ERROR: -2, Z_DATA_ERROR: -3, Z_MEM_ERROR: -4, Z_BUF_ERROR: -5, Z_VERSION_ERROR: -6 };
for (const [k, v] of Object.entries(codes)) codes[v] = k;

function toBuf(b, name = "buffer") {
  if (typeof b === "string") return Buffer.from(b);
  if (Buffer.isBuffer(b)) return b;
  if (ArrayBuffer.isView(b)) return Buffer.from(b.buffer, b.byteOffset, b.byteLength);
  if (b instanceof ArrayBuffer) return Buffer.from(b);
  throw Object.assign(new TypeError('The "' + name + '" argument must be of type string or an instance of Buffer, TypedArray, DataView, or ArrayBuffer. Received ' + (b === null ? "null" : typeof b)), { code: "ERR_INVALID_ARG_TYPE" });
}

function levelOf(mode, opts) {
  opts = opts || {};
  if (mode.startsWith("brotli")) {
    const p = opts.params || {};
    return p[constants.BROTLI_PARAM_QUALITY] !== undefined ? p[constants.BROTLI_PARAM_QUALITY] : 11;
  }
  return opts.level === undefined || opts.level < 0 ? 6 : opts.level;
}

function zerr(e) {
  const code = e && e.code === "Z_DATA_ERROR" ? "Z_DATA_ERROR" : e && e.code;
  const err = new Error(e && e.message && /incorrect header|invalid|corrupt|unexpected|header/i.test(e.message) ? (e.message.replace(/^.*?:\s*/, "") || e.message) : (e && e.message) || "zlib error");
  err.errno = codes[code] === undefined ? -3 : codes[code]; err.code = code || "Z_DATA_ERROR";
  return err;
}

function sync(mode) {
  return (buf, opts) => {
    const b = toBuf(buf);
    try { return Buffer.from(run(mode, b, levelOf(mode, opts))); } catch (e) { throw zerr(e); }
  };
}

function callback(mode) {
  return (buf, opts, cb) => {
    if (typeof opts === "function") { cb = opts; opts = {}; }
    const b = toBuf(buf);
    runAsync(mode, b, levelOf(mode, opts)).then((r) => cb(null, Buffer.from(r)), (e) => cb(zerr(e)));
  };
}

class ZlibBase extends Transform {
  constructor(mode, opts = {}) {
    super({ ...opts });
    this._mode = mode;
    this._zopts = opts;
    this._chunks = [];
    this.bytesWritten = 0;
    this._handle = {};
  }
  _transform(chunk, enc, cb) {
    this._chunks.push(typeof chunk === "string" ? Buffer.from(chunk, enc) : chunk);
    this.bytesWritten += chunk.length;
    cb();
  }
  _flush(cb) {
    const input = Buffer.concat(this._chunks);
    this._chunks = [];
    runAsync(this._mode, input, levelOf(this._mode, this._zopts)).then((out) => {
      if (out.length) this.push(Buffer.from(out));
      cb();
    }, (e) => cb(zerr(e)));
  }
  flush(kind, cb) { if (typeof kind === "function") cb = kind; if (cb) process.nextTick(cb); }
  params(l, s, cb) { if (cb) process.nextTick(cb); }
  reset() { this._chunks = []; }
  close(cb) { if (cb) this.once("close", cb); this.destroy(); }
}

const defs = [
  ["Deflate", "deflate"], ["Inflate", "inflate"], ["Gzip", "gzip"], ["Gunzip", "gunzip"], ["DeflateRaw", "deflateRaw"], ["InflateRaw", "inflateRaw"], ["Unzip", "unzip"],
  ["BrotliCompress", "brotliCompress"], ["BrotliDecompress", "brotliDecompress"],
];

const out = { constants, codes, crc32, Z_NO_COMPRESSION: 0, Z_BEST_SPEED: 1, Z_BEST_COMPRESSION: 9, Z_DEFAULT_COMPRESSION: -1 };
for (const [k, v] of Object.entries(constants)) if (/^Z_/.test(k) || /^BROTLI_/.test(k)) out[k] = v;

for (const [Name, mode] of defs) {
  const C = { [Name]: class extends ZlibBase { constructor(opts) { super(mode, opts); } } }[Name];
  out[Name] = C;
  out["create" + Name] = (opts) => new C(opts);
  const lower = Name[0].toLowerCase() + Name.slice(1);
  out[lower] = callback(mode);
  out[lower + "Sync"] = sync(mode);
}

const crcTable = (() => {
  const t = new Uint32Array(256);
  for (let n = 0; n < 256; n += 1) { let c = n; for (let k = 0; k < 8; k += 1) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1; t[n] = c >>> 0; }
  return t;
})();

function crc32(data, value = 0) {
  const b = toBuf(data, "data");
  if (value === 0) return crcOp(b);
  let c = ~value >>> 0;
  for (let i = 0; i < b.length; i += 1) c = crcTable[(c ^ b[i]) & 0xff] ^ (c >>> 8);
  return ~c >>> 0;
}

module.exports = out;
