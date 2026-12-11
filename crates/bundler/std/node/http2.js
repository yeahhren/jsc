"use strict";
const EventEmitter = require("node:events");
const net = require("node:net");
const { Duplex, Readable, Writable } = require("node:stream");

const HUFF_CODES = [
  8184, 8388568, 268435426, 268435427, 268435428, 268435429, 268435430, 268435431, 268435432, 16777194, 1073741820,
  268435433, 268435434, 1073741821, 268435435, 268435436, 268435437, 268435438, 268435439, 268435440, 268435441,
  268435442, 1073741822, 268435443, 268435444, 268435445, 268435446, 268435447, 268435448, 268435449, 268435450,
  268435451, 20, 1016, 1017, 4090, 8185, 21, 248, 2042, 1018, 1019, 249, 2043, 250, 22, 23, 24, 0, 1, 2, 25, 26, 27,
  28, 29, 30, 31, 92, 251, 32764, 32, 4091, 1020, 8186, 33, 93, 94, 95, 96, 97, 98, 99, 100, 101, 102, 103, 104, 105,
  106, 107, 108, 109, 110, 111, 112, 113, 114, 252, 115, 253, 8187, 524272, 8188, 16380, 34, 32765, 3, 35, 4, 36, 5,
  37, 38, 39, 6, 116, 117, 40, 41, 42, 7, 43, 118, 44, 8, 9, 45, 119, 120, 121, 122, 123, 32766, 2044, 16381, 8189,
  268435452, 1048550, 4194258, 1048551, 1048552, 4194259, 4194260, 4194261, 8388569, 4194262, 8388570, 8388571,
  8388572, 8388573, 8388574, 16777195, 8388575, 16777196, 16777197, 4194263, 8388576, 16777198, 8388577, 8388578,
  8388579, 8388580, 2097116, 4194264, 8388581, 4194265, 8388582, 8388583, 16777199, 4194266, 2097117, 1048553,
  4194267, 4194268, 8388584, 8388585, 2097118, 8388586, 4194269, 4194270, 16777200, 2097119, 4194271, 8388587,
  8388588, 2097120, 2097121, 4194272, 2097122, 8388589, 4194273, 8388590, 8388591, 1048554, 4194274, 4194275,
  4194276, 8388592, 4194277, 4194278, 8388593, 67108832, 67108833, 1048555, 524273, 4194279, 8388594, 4194280,
  33554412, 67108834, 67108835, 67108836, 134217694, 134217695, 67108837, 16777201, 33554413, 524274, 2097123,
  67108838, 134217696, 134217697, 67108839, 134217698, 16777202, 2097124, 2097125, 67108840, 67108841, 268435453,
  134217699, 134217700, 134217701, 1048556, 16777203, 1048557, 2097126, 4194281, 2097127, 2097128, 8388595, 4194282,
  4194283, 33554414, 33554415, 16777204, 16777205, 67108842, 8388596, 67108843, 134217702, 67108844, 67108845,
  134217703, 134217704, 134217705, 134217706, 134217707, 268435454, 134217708, 134217709, 134217710, 134217711,
  134217712, 67108846,
];
const HUFF_LENS = [
  13, 23, 28, 28, 28, 28, 28, 28, 28, 24, 30, 28, 28, 30, 28, 28, 28, 28, 28, 28, 28, 28, 30, 28, 28, 28, 28, 28, 28,
  28, 28, 28, 6, 10, 10, 12, 13, 6, 8, 11, 10, 10, 8, 11, 8, 6, 6, 6, 5, 5, 5, 6, 6, 6, 6, 6, 6, 6, 7, 8, 15, 6, 12,
  10, 13, 6, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 8, 7, 8, 13, 19, 13, 14, 6, 15, 5, 6,
  5, 6, 5, 6, 6, 6, 5, 7, 7, 6, 6, 6, 5, 6, 7, 6, 5, 5, 6, 7, 7, 7, 7, 7, 15, 11, 14, 13, 28, 20, 22, 20, 20, 22, 22,
  22, 23, 22, 23, 23, 23, 23, 23, 24, 23, 24, 24, 22, 23, 24, 23, 23, 23, 23, 21, 22, 23, 22, 23, 23, 24, 22, 21, 20,
  22, 22, 23, 23, 21, 23, 22, 22, 24, 21, 22, 23, 23, 21, 21, 22, 21, 23, 22, 23, 23, 20, 22, 22, 22, 23, 22, 22, 23,
  26, 26, 20, 19, 22, 23, 22, 25, 26, 26, 26, 27, 27, 26, 24, 25, 19, 21, 26, 27, 27, 26, 27, 24, 21, 21, 26, 26, 28,
  27, 27, 27, 20, 24, 20, 21, 22, 21, 21, 23, 22, 22, 25, 25, 24, 24, 26, 23, 26, 27, 26, 26, 27, 27, 27, 27, 27, 28,
  27, 27, 27, 27, 27, 26,
];

const STATIC = [
  [":authority", ""], [":method", "GET"], [":method", "POST"], [":path", "/"], [":path", "/index.html"], [":scheme", "http"], [":scheme", "https"],
  [":status", "200"], [":status", "204"], [":status", "206"], [":status", "304"], [":status", "400"], [":status", "404"], [":status", "500"],
  ["accept-charset", ""], ["accept-encoding", "gzip, deflate"], ["accept-language", ""], ["accept-ranges", ""], ["accept", ""],
  ["access-control-allow-origin", ""], ["age", ""], ["allow", ""], ["authorization", ""], ["cache-control", ""], ["content-disposition", ""],
  ["content-encoding", ""], ["content-language", ""], ["content-length", ""], ["content-location", ""], ["content-range", ""], ["content-type", ""],
  ["cookie", ""], ["date", ""], ["etag", ""], ["expect", ""], ["expires", ""], ["from", ""], ["host", ""], ["if-match", ""], ["if-modified-since", ""],
  ["if-none-match", ""], ["if-range", ""], ["if-unmodified-since", ""], ["last-modified", ""], ["link", ""], ["location", ""], ["max-forwards", ""],
  ["proxy-authenticate", ""], ["proxy-authorization", ""], ["range", ""], ["referer", ""], ["refresh", ""], ["retry-after", ""], ["server", ""],
  ["set-cookie", ""], ["strict-transport-security", ""], ["transfer-encoding", ""], ["user-agent", ""], ["vary", ""], ["via", ""], ["www-authenticate", ""],
];
const STATIC_FULL = new Map();
const STATIC_NAME = new Map();
for (let i = 0; i < STATIC.length; i++) {
  const [n, v] = STATIC[i];
  if (!STATIC_NAME.has(n)) STATIC_NAME.set(n, i + 1);
  STATIC_FULL.set(n + "\0" + v, i + 1);
}

const FT = { DATA: 0, HEADERS: 1, PRIORITY: 2, RST_STREAM: 3, SETTINGS: 4, PUSH_PROMISE: 5, PING: 6, GOAWAY: 7, WINDOW_UPDATE: 8, CONTINUATION: 9, ALTSVC: 10, ORIGIN: 12 };
const F_END_STREAM = 1, F_ACK = 1, F_END_HEADERS = 4, F_PADDED = 8, F_PRIORITY = 0x20;
const EC = { NO_ERROR: 0, PROTOCOL_ERROR: 1, INTERNAL_ERROR: 2, FLOW_CONTROL_ERROR: 3, SETTINGS_TIMEOUT: 4, STREAM_CLOSED: 5, FRAME_SIZE_ERROR: 6, REFUSED_STREAM: 7, CANCEL: 8, COMPRESSION_ERROR: 9, CONNECT_ERROR: 10, ENHANCE_YOUR_CALM: 11, INADEQUATE_SECURITY: 12, HTTP_1_1_REQUIRED: 13 };
const EC_NAME = Object.fromEntries(Object.entries(EC).map(([k, v]) => [v, "NGHTTP2_" + k]));
const SETTING_ID = { headerTableSize: 1, enablePush: 2, maxConcurrentStreams: 3, initialWindowSize: 4, maxFrameSize: 5, maxHeaderListSize: 6, enableConnectProtocol: 8 };
const SETTING_NAME = Object.fromEntries(Object.entries(SETTING_ID).map(([k, v]) => [v, k]));
const PREFACE = Buffer.from("PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n");
const MAX_WINDOW = 2147483647;
const kSensitive = Symbol("nodejs.http2.sensitiveHeaders");

function defaultSettings() {
  return { headerTableSize: 4096, enablePush: true, initialWindowSize: 65535, maxFrameSize: 16384, maxConcurrentStreams: 4294967295, maxHeaderSize: 65535, maxHeaderListSize: 65535, enableConnectProtocol: false };
}

function h2err(code, message, Base) {
  const e = new (Base || Error)(message);
  e.code = code;
  return e;
}

function checkSettings(s) {
  const out = {};
  for (const k of Object.keys(s || {})) {
    const v = s[k];
    if (v === undefined) continue;
    if (!(k in SETTING_ID) && k !== "maxHeaderSize") throw h2err("ERR_HTTP2_INVALID_SETTING_VALUE", "Invalid value for setting \"" + k + "\": " + v, TypeError);
    if (k === "enablePush" || k === "enableConnectProtocol") {
      if (typeof v !== "boolean") throw h2err("ERR_HTTP2_INVALID_SETTING_VALUE", "Invalid value for setting \"" + k + "\": " + v, TypeError);
    } else {
      const lim = k === "initialWindowSize" ? MAX_WINDOW : k === "maxFrameSize" ? 16777215 : 4294967295;
      const min = k === "maxFrameSize" ? 16384 : 0;
      if (typeof v !== "number" || !Number.isInteger(v) || v < min || v > lim) throw h2err("ERR_HTTP2_INVALID_SETTING_VALUE", "Invalid value for setting \"" + k + "\": " + v, RangeError);
    }
    out[k] = v;
  }
  return out;
}

let huffTrie = null;
function trie() {
  if (huffTrie) return huffTrie;
  const nodes = [[-1, -1, -1]];
  for (let s = 0; s < 256; s++) {
    let n = 0;
    for (let b = HUFF_LENS[s] - 1; b >= 0; b--) {
      const bit = Math.floor(HUFF_CODES[s] / Math.pow(2, b)) % 2;
      if (nodes[n][bit] < 0) { nodes.push([-1, -1, -1]); nodes[n][bit] = nodes.length - 1; }
      n = nodes[n][bit];
    }
    nodes[n][2] = s;
  }
  huffTrie = nodes;
  return nodes;
}

function huffDecode(buf) {
  const nodes = trie();
  const out = [];
  let n = 0, depth = 0, ones = true;
  for (let i = 0; i < buf.length; i++) {
    for (let b = 7; b >= 0; b--) {
      const bit = (buf[i] >> b) & 1;
      const nx = nodes[n][bit];
      if (nx < 0) throw h2err("ERR_HTTP2_COMPRESSION_ERROR", "invalid huffman code");
      n = nx;
      depth++;
      if (!bit) ones = false;
      if (nodes[n][2] >= 0) { out.push(nodes[n][2]); n = 0; depth = 0; ones = true; }
    }
  }
  if (depth > 7 || (depth > 0 && !ones)) throw h2err("ERR_HTTP2_COMPRESSION_ERROR", "invalid huffman padding");
  return Buffer.from(out);
}

function huffEncode(buf) {
  const out = [];
  let acc = 0, bits = 0;
  for (let i = 0; i < buf.length; i++) {
    acc = acc * Math.pow(2, HUFF_LENS[buf[i]]) + HUFF_CODES[buf[i]];
    bits += HUFF_LENS[buf[i]];
    while (bits >= 8) {
      bits -= 8;
      const p = Math.pow(2, bits);
      const top = Math.floor(acc / p);
      out.push(top);
      acc -= top * p;
    }
  }
  if (bits > 0) {
    const pad = Math.pow(2, 8 - bits);
    out.push(acc * pad + (pad - 1));
  }
  return Buffer.from(out);
}

function putInt(out, prefix, flags, value) {
  const max = (1 << prefix) - 1;
  if (value < max) { out.push(flags | value); return; }
  out.push(flags | max);
  value -= max;
  while (value >= 128) { out.push((value % 128) | 128); value = Math.floor(value / 128); }
  out.push(value);
}

function putStr(out, s) {
  const raw = Buffer.from(s, "latin1");
  const h = huffEncode(raw);
  if (h.length < raw.length) { putInt(out, 7, 0x80, h.length); for (const b of h) out.push(b); }
  else { putInt(out, 7, 0, raw.length); for (const b of raw) out.push(b); }
}

class HpackEncoder {
  constructor() {
    this.table = [];
    this.size = 0;
    this.max = 4096;
    this.limit = 4096;
    this.resize = -1;
  }
  setLimit(n) {
    this.limit = n;
    const m = Math.min(n, 4096);
    if (m !== this.max) { this.max = m; this.evict(); this.resize = m; }
  }
  evict() {
    while (this.size > this.max && this.table.length) {
      const e = this.table.pop();
      this.size -= e[0].length + e[1].length + 32;
    }
  }
  add(n, v) {
    const sz = n.length + v.length + 32;
    if (sz > this.max) { this.table.length = 0; this.size = 0; return; }
    this.table.unshift([n, v]);
    this.size += sz;
    this.evict();
  }
  encode(list) {
    const out = [];
    if (this.resize >= 0) { putInt(out, 5, 0x20, this.resize); this.resize = -1; }
    for (const [n, v, sensitive] of list) {
      const never = sensitive;
      let idx = never ? 0 : STATIC_FULL.get(n + "\0" + v) || 0;
      if (!idx && !never) {
        for (let i = 0; i < this.table.length; i++) if (this.table[i][0] === n && this.table[i][1] === v) { idx = 62 + i; break; }
      }
      if (idx) { putInt(out, 7, 0x80, idx); continue; }
      let ni = STATIC_NAME.get(n) || 0;
      if (!ni) for (let i = 0; i < this.table.length; i++) if (this.table[i][0] === n) { ni = 62 + i; break; }
      if (never) {
        putInt(out, 4, 0x10, ni);
        if (!ni) putStr(out, n);
        putStr(out, v);
      } else {
        putInt(out, 6, 0x40, ni);
        if (!ni) putStr(out, n);
        putStr(out, v);
        this.add(n, v);
      }
    }
    return Buffer.from(out);
  }
}

class HpackDecoder {
  constructor(cap) {
    this.table = [];
    this.size = 0;
    this.max = cap;
    this.cap = cap;
  }
  evict() {
    while (this.size > this.max && this.table.length) {
      const e = this.table.pop();
      this.size -= e[0].length + e[1].length + 32;
    }
  }
  add(n, v) {
    const sz = n.length + v.length + 32;
    if (sz > this.max) { this.table.length = 0; this.size = 0; return; }
    this.table.unshift([n, v]);
    this.size += sz;
    this.evict();
  }
  get(i) {
    if (i <= 0) throw h2err("ERR_HTTP2_COMPRESSION_ERROR", "invalid index");
    if (i <= 61) return STATIC[i - 1];
    const e = this.table[i - 62];
    if (!e) throw h2err("ERR_HTTP2_COMPRESSION_ERROR", "invalid index");
    return e;
  }
  decode(buf) {
    let p = 0;
    const out = [];
    let field = false;
    const int = (prefix) => {
      const max = (1 << prefix) - 1;
      let v = buf[p++] & max;
      if (v < max) return v;
      let m = 0;
      for (;;) {
        if (p >= buf.length) throw h2err("ERR_HTTP2_COMPRESSION_ERROR", "truncated integer");
        const b = buf[p++];
        v += (b & 127) * Math.pow(2, m);
        m += 7;
        if (!(b & 128)) break;
        if (m > 49) throw h2err("ERR_HTTP2_COMPRESSION_ERROR", "integer overflow");
      }
      return v;
    };
    const str = () => {
      if (p >= buf.length) throw h2err("ERR_HTTP2_COMPRESSION_ERROR", "truncated string");
      const huff = buf[p] & 0x80;
      const len = int(7);
      if (p + len > buf.length) throw h2err("ERR_HTTP2_COMPRESSION_ERROR", "truncated string");
      const s = buf.subarray(p, p + len);
      p += len;
      return (huff ? huffDecode(s) : s).toString("latin1");
    };
    while (p < buf.length) {
      const b = buf[p];
      if (b & 0x80) { const e = this.get(int(7)); out.push([e[0], e[1]]); field = true; }
      else if ((b & 0xc0) === 0x40) {
        const i = int(6);
        const n = i ? this.get(i)[0] : str();
        const v = str();
        this.add(n, v);
        out.push([n, v]);
        field = true;
      } else if ((b & 0xe0) === 0x20) {
        if (field) throw h2err("ERR_HTTP2_COMPRESSION_ERROR", "unexpected table size update");
        const n = int(5);
        if (n > this.cap) throw h2err("ERR_HTTP2_COMPRESSION_ERROR", "table size exceeds limit");
        this.max = n;
        this.evict();
      } else {
        const i = int(4);
        const n = i ? this.get(i)[0] : str();
        const v = str();
        out.push([n, v, (b & 0xf0) === 0x10]);
        field = true;
      }
    }
    return out;
  }
}

function frame(type, flags, sid, payload) {
  const b = Buffer.allocUnsafe(9 + payload.length);
  b.writeUIntBE(payload.length, 0, 3);
  b[3] = type;
  b[4] = flags;
  b.writeUInt32BE(sid >>> 0, 5);
  payload.copy(b, 9);
  return b;
}

const FORBIDDEN = new Set(["connection", "transfer-encoding", "keep-alive", "upgrade", "proxy-connection", "http2-settings"]);

function toList(headers, allowPseudo) {
  const pseudo = [];
  const regular = [];
  const sens = headers[kSensitive] || [];
  for (const key of Object.keys(headers)) {
    let v = headers[key];
    if (v === undefined || key === "") continue;
    const k = key.toLowerCase();
    if (FORBIDDEN.has(k) || (k === "te" && String(v) !== "trailers")) throw h2err("ERR_HTTP2_INVALID_CONNECTION_HEADERS", 'HTTP/1 Connection specific headers are forbidden: "' + k + '"', TypeError);
    if (k[0] === ":") { if (!allowPseudo) throw h2err("ERR_HTTP2_INVALID_PSEUDOHEADER", '"' + k + '" is an invalid pseudoheader or is used incorrectly', TypeError); }
    const sensitive = sens.includes(k);
    const push = (val) => (k[0] === ":" ? pseudo : regular).push([k, String(val), sensitive]);
    if (Array.isArray(v)) { if (k === "cookie") push(v.join("; ")); else for (const x of v) push(x); }
    else push(v);
  }
  return pseudo.concat(regular);
}

const FIRST_WINS = new Set(["content-length", "content-type", "user-agent", "referer", "host", "authorization", "location", "etag", "expires", "last-modified", "if-modified-since", "if-unmodified-since", "from", "max-forwards", "retry-after", "server", "age"]);

function toObject(list) {
  const h = {};
  const raw = [];
  for (const [n, v] of list) {
    raw.push(n, v);
    if (n === ":status") { h[n] = Number(v); continue; }
    if (h[n] === undefined) h[n] = n === "set-cookie" ? [v] : v;
    else if (n === "set-cookie") h[n].push(v);
    else if (n === "cookie") h[n] += "; " + v;
    else if (!FIRST_WINS.has(n)) h[n] += ", " + v;
  }
  return [h, raw];
}

class Http2Stream extends Duplex {
  constructor(session, id) {
    super({ allowHalfOpen: true, autoDestroy: false, emitClose: true, decodeStrings: true });
    this.session = session;
    this.id = id;
    this.rstCode = undefined;
    this.sentHeaders = undefined;
    this.sentInfoHeaders = [];
    this.sentTrailers = undefined;
    this.headersSent = false;
    this.endAfterHeaders = false;
    this._sendWin = session._remote.initialWindowSize;
    this._recvWin = session._local.initialWindowSize;
    this._credit = 0;
    this._outq = [];
    this._finalCb = null;
    this._localEnded = false;
    this._remoteEnded = false;
    this._closing = false;
    this._wantTrailers = false;
    this._trailersCb = null;
    this._endEmitted = false;
    this._didRead = false;
    this._aborted = false;
    this.once("end", () => { this._endEmitted = true; });
  }
  get pending() { return this.id === undefined; }
  get aborted() { return this._aborted; }
  get closed() { return this._closing; }
  get bufferSize() { return this.writableLength; }
  get state() {
    return { state: this._closing ? 0 : 1, weight: 16, sumDependencyWeight: 0, localClose: this._localEnded ? 1 : 0, remoteClose: this._remoteEnded ? 1 : 0, localWindowSize: this._recvWin };
  }
  setTimeout(ms, cb) { if (cb) this.once("timeout", cb); if (ms) { clearTimeout(this._timer); this._timer = setTimeout(() => this.emit("timeout"), ms); this._timer.unref && this._timer.unref(); } return this; }
  priority() {}
  sendTrailers(headers) {
    if (!this._wantTrailers || !this._trailersCb) throw h2err("ERR_HTTP2_TRAILERS_NOT_READY", "Trailing headers cannot be sent until after the wantTrailers event is emitted");
    const list = toList(headers, false);
    this.sentTrailers = headers;
    this.session._sendHeaders(this.id, list, F_END_STREAM);
    this._localEnded = true;
    this._wantTrailers = false;
    const cb = this._trailersCb;
    this._trailersCb = null;
    cb();
    this.session._afterEnd(this);
  }
  close(code, cb) {
    if (cb) this.once("close", cb);
    if (this._closing) return;
    const c = code === undefined ? EC.NO_ERROR : code;
    if (this.id !== undefined && !(this._localEnded && this._remoteEnded)) this.session._write(frame(FT.RST_STREAM, 0, this.id, u32(c)));
    this._shut(c);
  }
  _read() {
    this._didRead = true;
    if (this._credit > 0) this.session._creditStream(this);
  }
  _write(chunk, enc, cb) {
    if (this._closing) { cb(); return; }
    if (this._needsHeaders && !this.headersSent) { cb(h2err("ERR_HTTP2_HEADERS_BEFORE_RESPOND", "Headers must be sent before the response body")); return; }
    this._outq.push({ buf: chunk, off: 0, cb });
    this.session._flush(this);
  }
  _final(cb) {
    if (this._localEnded) { cb(); return; }
    this._finalCb = cb;
    this.session._flush(this);
  }
  _destroy(err, cb) {
    clearTimeout(this._timer);
    if (!this._closing) this._shut(err ? EC.INTERNAL_ERROR : EC.NO_ERROR, true);
    for (const o of this._outq) o.cb();
    this._outq.length = 0;
    cb(err);
  }
  _eofOnce() {
    if (this._eof) return;
    this._eof = true;
    this.push(null);
  }
  _onData(buf, end) {
    if (buf.length) {
      this._credit += buf.length;
      this.push(buf);
      if (this.readableLength <= this.readableHighWaterMark) this.session._creditStream(this);
    }
    if (end) {
      this._remoteEnded = true;
      this._eofOnce();
      this.session._afterEnd(this);
    }
  }
  _shut(code, fromDestroy) {
    if (this._closing) return;
    this._closing = true;
    this.rstCode = code;
    clearTimeout(this._timer);
    if (this.id !== undefined) this.session._streams.delete(this.id);
    this.session._streamClosed(this);
    if (fromDestroy) return;
    if (!this._remoteEnded && !this._endEmitted) { this._aborted = true; this.emit("aborted"); }
    let err;
    if (code !== EC.NO_ERROR && code !== EC.CANCEL) err = h2err("ERR_HTTP2_STREAM_ERROR", "Stream closed with error code " + (EC_NAME[code] || code));
    if (err || this._endEmitted) {
      this._eofOnce();
      const ws = this._writableState;
      if (!err && ws.ending && !ws.finished && !ws.destroyed) { this.once("finish", () => this.destroy()); return; }
      this.destroy(err);
      return;
    }
    this._eofOnce();
    this.once("end", () => setImmediate(() => this.destroy()));
    if (this.session._type === 0 && !this._didRead && this.readableFlowing === null) this.resume(); else this.read(0);
  }
}

function u32(n) {
  const b = Buffer.allocUnsafe(4);
  b.writeUInt32BE(n >>> 0, 0);
  return b;
}

class ClientHttp2Stream extends Http2Stream {}

class ServerHttp2Stream extends Http2Stream {
  constructor(session, id) {
    super(session, id);
    this._needsHeaders = true;
    this._parent = null;
  }
  get headersSent() { return this._hs; }
  set headersSent(v) { this._hs = v; }
  get headRequest() { return !!this._head; }
  get pushAllowed() { return this.session._remote.enablePush && this.session._type === 0 && !this.session._closedFlag; }
  respond(headers, options) {
    if (this._closing) throw h2err("ERR_HTTP2_INVALID_STREAM", "The stream has been destroyed");
    if (this.headersSent) throw h2err("ERR_HTTP2_HEADERS_SENT", "Response has already been initiated.");
    options = options || {};
    headers = Object.assign({}, headers);
    if (headers[":status"] === undefined) headers[":status"] = 200;
    const status = Number(headers[":status"]);
    if (!(status >= 100 && status <= 999)) throw h2err("ERR_HTTP2_STATUS_INVALID", "Invalid status code: " + headers[":status"], RangeError);
    const list = toList(headers, true);
    this.sentHeaders = headers;
    this.headersSent = true;
    const end = !!options.endStream || status === 204 || status === 205 || status === 304 || this._head;
    this._wantTrailers = !!options.waitForTrailers;
    this.session._sendHeaders(this.id, list, end ? F_END_STREAM : 0);
    if (end) {
      this._localEnded = true;
      this.endAfterHeaders = true;
      this.end();
      this.session._afterEnd(this);
    }
  }
  additionalHeaders(headers) {
    if (this.headersSent && !this.sentInfoHeaders) throw h2err("ERR_HTTP2_HEADERS_AFTER_RESPOND", "Cannot specify additional headers after response initiated");
    const h = Object.assign({}, headers);
    const status = h[":status"];
    if (status !== undefined && (Number(status) < 100 || Number(status) > 199)) throw h2err("ERR_HTTP2_INVALID_INFO_STATUS", "Invalid informational status code: " + status, RangeError);
    if (status === undefined) h[":status"] = 103;
    this.sentInfoHeaders.push(h);
    this.session._sendHeaders(this.id, toList(h, true), 0);
  }
  pushStream(headers, options, callback) {
    if (typeof options === "function") { callback = options; options = {}; }
    options = options || {};
    if (typeof callback !== "function") throw h2err("ERR_INVALID_ARG_TYPE", 'The "callback" argument must be of type function.', TypeError);
    if (!this.pushAllowed) throw h2err("ERR_HTTP2_PUSH_DISABLED", "HTTP/2 client has disabled push streams");
    const s = this.session;
    const req = Object.assign({}, headers);
    if (req[":method"] === undefined) req[":method"] = "GET";
    if (req[":scheme"] === undefined) req[":scheme"] = this.sentHeaders ? this.sentHeaders[":scheme"] || (this._reqHeaders && this._reqHeaders[":scheme"]) || "http" : "http";
    if (req[":authority"] === undefined && this._reqHeaders) req[":authority"] = this._reqHeaders[":authority"];
    const id = s._nextId;
    s._nextId += 2;
    const ps = new ServerHttp2Stream(s, id);
    ps._remoteEnded = true;
    ps._reqHeaders = req;
    ps._eofOnce();
    s._streams.set(id, ps);
    const blockList = toList(req, true);
    const block = s._enc.encode(blockList);
    const payload = Buffer.concat([u32(id), block]);
    s._writeBlock(FT.PUSH_PROMISE, 0, this.id, payload, s._remote.maxFrameSize);
    process.nextTick(() => callback(null, ps, req));
  }
  respondWithFile(path, headers, options) {
    options = options || {};
    const fs = require("node:fs");
    fs.stat(path, (err, st) => {
      if (err) { if (options.onError) options.onError(err); else { this.destroy(err); } return; }
      if (options.statCheck && options.statCheck(st, headers = Object.assign({}, headers), { offset: options.offset || 0, length: options.length ?? st.size }) === false) return;
      const h = Object.assign({}, headers);
      const off = options.offset || 0;
      const len = options.length !== undefined && options.length >= 0 ? Math.min(options.length, st.size - off) : st.size - off;
      if (h["content-length"] === undefined) h["content-length"] = len;
      if (h["last-modified"] === undefined) h["last-modified"] = st.mtime.toUTCString();
      fs.readFile(path, (e2, data) => {
        if (e2) { if (options.onError) options.onError(e2); else this.destroy(e2); return; }
        this.respond(h, { endStream: false, waitForTrailers: options.waitForTrailers });
        this.end(data.subarray(off, off + len));
      });
    });
  }
  respondWithFD(fd, headers, options) {
    const fs = require("node:fs");
    if (typeof fd === "object" && fd !== null && fd.fd !== undefined) fd = fd.fd;
    const st = fs.fstatSync(fd);
    const h = Object.assign({}, headers);
    if (h["content-length"] === undefined) h["content-length"] = st.size;
    const buf = Buffer.alloc(st.size);
    fs.readSync(fd, buf, 0, st.size, 0);
    this.respond(h, options);
    this.end(buf);
  }
}

class Http2Session extends EventEmitter {
  constructor(type, socket, options) {
    super();
    this._type = type;
    this._socket = socket;
    this._opts = options || {};
    const initial = checkSettings(this._opts.settings);
    this._local = Object.assign(defaultSettings(), initial);
    this._remote = { headerTableSize: 4096, enablePush: true, initialWindowSize: 65535, maxFrameSize: 16384, maxConcurrentStreams: 4294967295, maxHeaderListSize: 65535, maxHeaderSize: 65535, enableConnectProtocol: false };
    this._remoteSeen = false;
    this._streams = new Map();
    this._nextId = type === 1 ? 1 : 2;
    this._lastPeer = 0;
    this._sendWin = 65535;
    this._recvWin = 65535;
    this._recvCredit = 0;
    this._enc = new HpackEncoder();
    this._dec = new HpackDecoder(this._local.headerTableSize);
    this._buf = Buffer.alloc(0);
    this._prefaceOk = type === 1;
    this._cont = null;
    this._closedFlag = false;
    this.destroyed = false;
    this._acks = [];
    this._pings = [];
    this._goawaySent = false;
    this._goawayRecv = false;
    this._connectEmitted = false;
    this._flushing = false;
    this._closeCb = [];
    this._pendingAcks = 0;
    this._timeoutMs = 0;
    socket.on("data", (d) => this._onData(d));
    socket.on("error", (e) => this._onSocketError(e));
    socket.on("close", () => this._onSocketClose());
    socket.on("end", () => { if (!this.destroyed) this.close(); });
    socket.on("timeout", () => this.emit("timeout"));
    if (type === 1) this._write(PREFACE);
    this._sendSettings(initial, true);
  }
  get type() { return this._type; }
  get socket() { return this._socket; }
  get encrypted() { return !!this._socket.encrypted; }
  get alpnProtocol() { return this._socket.encrypted ? this._socket.alpnProtocol || undefined : "h2c"; }
  get closed() { return this._closedFlag; }
  get connecting() { return !!this._socket.connecting; }
  get pendingSettingsAck() { return this._acks.length > 0; }
  get localSettings() { return Object.assign({}, this._local); }
  get remoteSettings() { return Object.assign({}, this._remote); }
  get originSet() { return undefined; }
  get state() {
    return { effectiveLocalWindowSize: this._recvWin, effectiveRecvDataLength: 0, nextStreamID: this._nextId, localWindowSize: this._recvWin, lastProcStreamID: this._lastPeer, remoteWindowSize: this._sendWin, outboundQueueSize: 1, deflateDynamicTableSize: this._enc.size, inflateDynamicTableSize: this._dec.size };
  }
  setLocalWindowSize(n) {
    if (n < this._recvWin) return;
    const inc = n - this._recvWin;
    if (inc > 0) { this._recvWin += inc; this._write(frame(FT.WINDOW_UPDATE, 0, 0, u32(inc))); }
  }
  setTimeout(ms, cb) { if (cb) this.once("timeout", cb); this._socket.setTimeout(ms); return this; }
  ref() { this._socket.ref(); }
  unref() { this._socket.unref(); }
  _write(buf) { if (!this._socket.destroyed) this._socket.write(buf); }
  _writeBlock(type, flags, sid, payload, max) {
    if (payload.length <= max) { this._write(frame(type, flags | F_END_HEADERS, sid, payload)); return; }
    let off = 0;
    let first = true;
    while (off < payload.length) {
      const n = Math.min(max, payload.length - off);
      const last = off + n >= payload.length;
      this._write(frame(first ? type : FT.CONTINUATION, (first ? flags : 0) | (last ? F_END_HEADERS : 0), sid, payload.subarray(off, off + n)));
      off += n;
      first = false;
    }
  }
  _sendHeaders(sid, list, flags) {
    const block = this._enc.encode(list);
    this._writeBlock(FT.HEADERS, flags, sid, block, this._remote.maxFrameSize);
  }
  _sendSettings(obj, initial) {
    const parts = [];
    for (const k of Object.keys(obj)) {
      if (k === "maxHeaderSize") continue;
      const id = SETTING_ID[k];
      let v = obj[k];
      if (typeof v === "boolean") v = v ? 1 : 0;
      const b = Buffer.allocUnsafe(6);
      b.writeUInt16BE(id, 0);
      b.writeUInt32BE(v, 2);
      parts.push(b);
    }
    this._write(frame(FT.SETTINGS, 0, 0, Buffer.concat(parts)));
    this._acks.push({ obj, cb: initial ? null : this._pendingSettingsCb, t: Date.now() });
    this._pendingSettingsCb = null;
  }
  settings(obj, cb) {
    if (this.destroyed || this._closedFlag) throw h2err("ERR_HTTP2_INVALID_SESSION", "The session has been destroyed");
    if (cb !== undefined && typeof cb !== "function") throw h2err("ERR_INVALID_ARG_TYPE", 'The "callback" argument must be of type function.', TypeError);
    const s = checkSettings(obj);
    this._pendingSettingsCb = cb || null;
    this._sendSettings(s, false);
  }
  ping(payload, cb) {
    if (typeof payload === "function") { cb = payload; payload = undefined; }
    if (typeof cb !== "function") throw h2err("ERR_INVALID_ARG_TYPE", 'The "callback" argument must be of type function.', TypeError);
    if (this.destroyed) throw h2err("ERR_HTTP2_INVALID_SESSION", "The session has been destroyed");
    if (payload === undefined) payload = Buffer.alloc(8, 0x2a);
    else if (!ArrayBuffer.isView(payload) || payload.byteLength !== 8) throw h2err("ERR_HTTP2_PING_LENGTH", "HTTP2 ping payload must be 8 bytes", RangeError);
    const p = Buffer.from(payload.buffer, payload.byteOffset, payload.byteLength);
    this._pings.push({ payload: Buffer.from(p), cb, t: Date.now() });
    this._write(frame(FT.PING, 0, 0, p));
    return true;
  }
  goaway(code, lastStreamID, opaque) {
    const o = opaque ? Buffer.from(opaque.buffer ? Buffer.from(opaque.buffer, opaque.byteOffset, opaque.byteLength) : opaque) : Buffer.alloc(0);
    this._goawaySent = true;
    this._write(frame(FT.GOAWAY, 0, 0, Buffer.concat([u32(lastStreamID === undefined ? this._lastPeer : lastStreamID), u32(code || 0), o])));
  }
  close(cb) {
    if (cb) this.once("close", cb);
    if (this._closedFlag) return;
    this._closedFlag = true;
    if (!this._goawaySent) this.goaway(EC.NO_ERROR);
    this._maybeFinish();
  }
  _maybeFinish() {
    if (this._closedFlag && !this.destroyed && this._streams.size === 0) {
      this.destroyed = true;
      this._socket.end();
      this._socket.destroy();
      this._finishClose();
    }
  }
  destroy(err, code) {
    if (this.destroyed) return;
    this.destroyed = true;
    this._closedFlag = true;
    if (typeof err === "number") { code = err; err = undefined; }
    if (!this._goawaySent && !this._socket.destroyed) this.goaway(code === undefined ? (err ? EC.INTERNAL_ERROR : EC.NO_ERROR) : code);
    for (const s of [...this._streams.values()]) {
      s._shut(err ? EC.INTERNAL_ERROR : EC.CANCEL, true);
      s.destroy(err && s.listenerCount("error") ? err : undefined);
    }
    this._streams.clear();
    this._socket.destroy();
    if (err) process.nextTick(() => this.emit("error", err));
    this._finishClose();
  }
  _finishClose() {
    if (this._closeEmitted) return;
    this._closeEmitted = true;
    for (const p of this._pings.splice(0)) p.cb(h2err("ERR_HTTP2_PING_CANCEL", "HTTP2 ping cancelled"));
    process.nextTick(() => this.emit("close"));
  }
  _onSocketError(e) {
    if (this.destroyed) return;
    this.destroy(e);
  }
  _onSocketClose() {
    if (this.destroyed) { this._finishClose(); return; }
    this.destroyed = true;
    this._closedFlag = true;
    for (const s of [...this._streams.values()]) { s._shut(EC.CANCEL, true); s.destroy(); }
    this._streams.clear();
    this._finishClose();
  }
  _streamClosed() {
    this._maybeFinish();
  }
  _afterEnd(stream) {
    if (stream._localEnded && stream._remoteEnded && !stream._closing) stream._shut(EC.NO_ERROR);
  }
  _connError(code, msg) {
    const err = h2err("ERR_HTTP2_ERROR", msg || "Protocol error");
    this.goaway(code);
    this.destroy(err, code);
  }
  _rst(sid, code) {
    this._write(frame(FT.RST_STREAM, 0, sid, u32(code)));
  }
  _creditStream(stream) {
    const n = stream._credit;
    if (!n || stream._closing) { stream._credit = 0; return; }
    stream._credit = 0;
    stream._recvWin += n;
    if (!stream._remoteEnded) this._write(frame(FT.WINDOW_UPDATE, 0, stream.id, u32(n)));
  }
  _creditConn(n) {
    this._recvCredit += n;
    if (this._recvCredit >= 16384 || this._recvCredit >= this._recvWin / 2) {
      const inc = this._recvCredit;
      this._recvCredit = 0;
      this._recvWin += inc;
      this._write(frame(FT.WINDOW_UPDATE, 0, 0, u32(inc)));
    }
  }
  _flush(stream) {
    if (this._flushing) { this._again = true; return; }
    this._flushing = true;
    try {
      do {
        this._again = false;
        if (stream && !stream._closing) this._flushStream(stream);
        for (const s of [...this._streams.values()]) if (s !== stream) this._flushStream(s);
      } while (this._again);
    } finally { this._flushing = false; }
  }
  _flushStream(s) {
    if (s._closing || s.id === undefined) return;
    while (s._outq.length) {
      const head = s._outq[0];
      const left = head.buf.length - head.off;
      if (left === 0) { s._outq.shift(); head.cb(); continue; }
      const n = Math.min(left, s._sendWin, this._sendWin, this._remote.maxFrameSize);
      if (n <= 0) return;
      const last = head.off + n >= head.buf.length;
      this._write(frame(FT.DATA, 0, s.id, head.buf.subarray(head.off, head.off + n)));
      head.off += n;
      s._sendWin -= n;
      this._sendWin -= n;
      if (last) { s._outq.shift(); head.cb(); }
    }
    if (s._finalCb && !s._localEnded) {
      if (s._wantTrailers) {
        s._trailersCb = s._finalCb;
        s._finalCb = null;
        process.nextTick(() => { if (!s._closing) s.emit("wantTrailers"); });
        return;
      }
      s._localEnded = true;
      this._write(frame(FT.DATA, F_END_STREAM, s.id, Buffer.alloc(0)));
      const cb = s._finalCb;
      s._finalCb = null;
      cb();
      this._afterEnd(s);
    }
  }
  _onData(chunk) {
    this._buf = this._buf.length ? Buffer.concat([this._buf, chunk]) : chunk;
    try { this._parse(); } catch (e) { if (!this.destroyed) this._connError(e.h2code || EC.PROTOCOL_ERROR, e.message); }
  }
  _parse() {
    if (!this._prefaceOk) {
      if (this._buf.length < PREFACE.length) {
        if (!PREFACE.subarray(0, this._buf.length).equals(this._buf)) throw this._pe("invalid connection preface");
        return;
      }
      if (!this._buf.subarray(0, PREFACE.length).equals(PREFACE)) throw this._pe("invalid connection preface");
      this._buf = this._buf.subarray(PREFACE.length);
      this._prefaceOk = true;
    }
    for (;;) {
      if (this.destroyed) return;
      if (this._buf.length < 9) return;
      const len = this._buf.readUIntBE(0, 3);
      if (len > this._local.maxFrameSize) { const e = this._pe("frame too large"); e.h2code = EC.FRAME_SIZE_ERROR; throw e; }
      if (this._buf.length < 9 + len) return;
      const type = this._buf[3], flags = this._buf[4], sid = this._buf.readUInt32BE(5) & 0x7fffffff;
      const payload = this._buf.subarray(9, 9 + len);
      this._buf = this._buf.subarray(9 + len);
      this._frame(type, flags, sid, payload);
    }
  }
  _pe(msg) {
    const e = new Error(msg);
    e.code = "ERR_HTTP2_ERROR";
    e.h2code = EC.PROTOCOL_ERROR;
    return e;
  }
  _frame(type, flags, sid, p) {
    if (this._cont && type !== FT.CONTINUATION) throw this._pe("expected CONTINUATION");
    switch (type) {
      case FT.DATA: return this._onDataFrame(flags, sid, p);
      case FT.HEADERS: return this._onHeadersFrame(flags, sid, p);
      case FT.PRIORITY: if (p.length !== 5) { const e = this._pe("bad priority"); e.h2code = EC.FRAME_SIZE_ERROR; throw e; } return;
      case FT.RST_STREAM: return this._onRst(sid, p);
      case FT.SETTINGS: return this._onSettings(flags, sid, p);
      case FT.PUSH_PROMISE: return this._onPushPromise(flags, sid, p);
      case FT.PING: return this._onPing(flags, sid, p);
      case FT.GOAWAY: return this._onGoaway(p);
      case FT.WINDOW_UPDATE: return this._onWindowUpdate(sid, p);
      case FT.CONTINUATION: return this._onContinuation(flags, sid, p);
      case FT.ALTSVC: return this._onAltsvc(sid, p);
      case FT.ORIGIN: return this._onOrigin(sid, p);
      default: return;
    }
  }
  _onAltsvc(sid, p) {
    if (this._type !== 1 || p.length < 2) return;
    const olen = p.readUInt16BE(0);
    if (p.length < 2 + olen) return;
    const origin = p.toString("latin1", 2, 2 + olen);
    if (sid === 0 && olen === 0) return;
    if (sid !== 0 && olen !== 0) return;
    this.emit("altsvc", p.toString("latin1", 2 + olen), origin, sid);
  }
  _onOrigin(sid, p) {
    if (this._type !== 1 || sid !== 0 || !this.encrypted) return;
    const list = [];
    for (let i = 0; i + 2 <= p.length;) {
      const n = p.readUInt16BE(i);
      if (i + 2 + n > p.length) break;
      list.push(p.toString("latin1", i + 2, i + 2 + n));
      i += 2 + n;
    }
    this._originSet = Array.from(new Set([...this.originSet, ...list]));
    this.emit("origin", list);
  }
  get originSet() { return this.encrypted ? (this._originSet || (this._originSet = this._authority ? [this._authority.origin] : [])).slice() : undefined; }
  _unpad(flags, p) {
    if (!(flags & F_PADDED)) return p;
    if (p.length < 1 || p[0] >= p.length) throw this._pe("bad padding");
    return p.subarray(1, p.length - p[0]);
  }
  _onDataFrame(flags, sid, p) {
    if (sid === 0) throw this._pe("DATA on stream 0");
    const total = p.length;
    if (total > this._recvWin) { const e = this._pe("flow control"); e.h2code = EC.FLOW_CONTROL_ERROR; throw e; }
    this._recvWin -= total;
    const body = this._unpad(flags, p);
    const s = this._streams.get(sid);
    if (!s || s._closing) {
      this._creditConn(total);
      if (sid > this._lastPeer && sid % 2 === (this._type === 0 ? 1 : 0)) throw this._pe("DATA on idle stream");
      if (!s) this._rst(sid, EC.STREAM_CLOSED);
      return;
    }
    if (s._remoteEnded) { this._creditConn(total); this._rst(sid, EC.STREAM_CLOSED); s._shut(EC.STREAM_CLOSED); return; }
    if (total > s._recvWin) { this._creditConn(total); this._rst(sid, EC.FLOW_CONTROL_ERROR); s._shut(EC.FLOW_CONTROL_ERROR); return; }
    s._recvWin -= total;
    this._creditConn(total);
    s._onData(Buffer.from(body), !!(flags & F_END_STREAM));
  }
  _onHeadersFrame(flags, sid, p) {
    if (sid === 0) throw this._pe("HEADERS on stream 0");
    let body = this._unpad(flags, p);
    if (flags & F_PRIORITY) { if (body.length < 5) throw this._pe("bad priority"); body = body.subarray(5); }
    if (flags & F_END_HEADERS) this._onBlock(sid, flags, [body], 0);
    else this._cont = { sid, flags, chunks: [body], promised: 0, kind: FT.HEADERS };
  }
  _onPushPromise(flags, sid, p) {
    if (this._type === 0) throw this._pe("PUSH_PROMISE from client");
    if (!this._local.enablePush) throw this._pe("push disabled");
    const body = this._unpad(flags, p);
    if (body.length < 4) throw this._pe("bad push promise");
    const promised = body.readUInt32BE(0) & 0x7fffffff;
    if (flags & F_END_HEADERS) this._onPromiseBlock(sid, promised, [body.subarray(4)]);
    else this._cont = { sid, flags, chunks: [body.subarray(4)], promised, kind: FT.PUSH_PROMISE };
  }
  _onContinuation(flags, sid, p) {
    const c = this._cont;
    if (!c || c.sid !== sid) throw this._pe("unexpected CONTINUATION");
    c.chunks.push(p);
    if (flags & F_END_HEADERS) {
      this._cont = null;
      if (c.kind === FT.PUSH_PROMISE) this._onPromiseBlock(sid, c.promised, c.chunks);
      else this._onBlock(sid, c.flags, c.chunks, 0);
    }
  }
  _decodeBlock(chunks) {
    try { return this._dec.decode(Buffer.concat(chunks)); }
    catch (e) { e.h2code = EC.COMPRESSION_ERROR; throw e; }
  }
  _onPromiseBlock(sid, promised, chunks) {
    const list = this._decodeBlock(chunks);
    const parent = this._streams.get(sid);
    if (promised % 2 !== 0 || promised <= this._lastPeer) throw this._pe("bad promised id");
    this._lastPeer = promised;
    if (!parent) { this._rst(promised, EC.REFUSED_STREAM); return; }
    const ps = new ClientHttp2Stream(this, promised);
    ps._localEnded = true;
    ps._pushed = true;
    this._streams.set(promised, ps);
    const [h, raw] = toObject(list);
    ps._reqHeaders = h;
    this.emit("stream", ps, h, 0, raw);
  }
  _onBlock(sid, flags, chunks) {
    const list = this._decodeBlock(chunks);
    const [h, raw] = toObject(list);
    const end = !!(flags & F_END_STREAM);
    let s = this._streams.get(sid);
    if (this._type === 0) {
      if (!s) {
        if (sid % 2 === 0 || sid <= this._lastPeer) throw this._pe("bad stream id");
        this._lastPeer = sid;
        if (this._closedFlag || this._goawaySent) { this._rst(sid, EC.REFUSED_STREAM); return; }
        if (this._streams.size >= this._local.maxConcurrentStreams) { this._rst(sid, EC.REFUSED_STREAM); return; }
        s = new ServerHttp2Stream(this, sid);
        s._reqHeaders = h;
        s._head = h[":method"] === "HEAD";
        this._streams.set(sid, s);
        if (end) { s._remoteEnded = true; s._eofOnce(); }
        this.emit("stream", s, h, end ? 1 : 0, raw);
        return;
      }
      if (s._remoteEnded) { this._rst(sid, EC.STREAM_CLOSED); return; }
      if (!end) throw this._pe("trailers without END_STREAM");
      s._remoteEnded = true;
      s.emit("trailers", h, 1, raw);
      s._eofOnce();
      this._afterEnd(s);
      return;
    }
    if (!s) { if (sid > this._lastPeer || sid >= this._nextId) throw this._pe("headers on idle stream"); return; }
    if (s._pushed && !s._gotResponse) {
      s._gotResponse = true;
      s.emit("push", h, end ? 1 : 0, raw);
      if (end) { s._remoteEnded = true; s._eofOnce(); this._afterEnd(s); }
      return;
    }
    if (!s._gotResponse) {
      const st = h[":status"];
      if (st >= 100 && st < 200) { s.emit("headers", h, 0, raw); return; }
      s._gotResponse = true;
      s.emit("response", h, end ? 1 : 0, raw);
      if (end) { s._remoteEnded = true; s._eofOnce(); this._afterEnd(s); }
      return;
    }
    if (!end) { s.emit("headers", h, 0, raw); return; }
    s._remoteEnded = true;
    s.emit("trailers", h, 1, raw);
    s._eofOnce();
    this._afterEnd(s);
  }
  _onRst(sid, p) {
    if (sid === 0) throw this._pe("RST_STREAM on stream 0");
    if (p.length !== 4) { const e = this._pe("bad rst"); e.h2code = EC.FRAME_SIZE_ERROR; throw e; }
    const s = this._streams.get(sid);
    if (!s) return;
    s._shut(p.readUInt32BE(0));
  }
  _onSettings(flags, sid, p) {
    if (sid !== 0) throw this._pe("SETTINGS on stream");
    if (flags & F_ACK) {
      if (p.length !== 0) { const e = this._pe("bad settings ack"); e.h2code = EC.FRAME_SIZE_ERROR; throw e; }
      const a = this._acks.shift();
      if (!a) return;
      for (const k of Object.keys(a.obj)) this._local[k] = a.obj[k];
      if (a.obj.headerTableSize !== undefined) this._dec.cap = a.obj.headerTableSize;
      this.emit("localSettings", this.localSettings);
      if (a.cb) a.cb(null, this.localSettings, Date.now() - a.t);
      return;
    }
    if (p.length % 6) { const e = this._pe("bad settings"); e.h2code = EC.FRAME_SIZE_ERROR; throw e; }
    for (let i = 0; i < p.length; i += 6) {
      const id = p.readUInt16BE(i), v = p.readUInt32BE(i + 2);
      const name = SETTING_NAME[id];
      if (!name) continue;
      if (id === 2) { if (v > 1) throw this._pe("bad enable_push"); this._remote.enablePush = !!v; }
      else if (id === 8) { if (v > 1) throw this._pe("bad enable_connect_protocol"); this._remote.enableConnectProtocol = !!v; }
      else if (id === 4) {
        if (v > MAX_WINDOW) { const e = this._pe("bad window"); e.h2code = EC.FLOW_CONTROL_ERROR; throw e; }
        const delta = v - this._remote.initialWindowSize;
        this._remote.initialWindowSize = v;
        for (const s of this._streams.values()) s._sendWin += delta;
      } else if (id === 5) {
        if (v < 16384 || v > 16777215) throw this._pe("bad max frame size");
        this._remote.maxFrameSize = v;
      } else if (id === 1) { this._remote.headerTableSize = v; this._enc.setLimit(v); }
      else this._remote[name] = v;
    }
    this._write(frame(FT.SETTINGS, F_ACK, 0, Buffer.alloc(0)));
    this._remoteSeen = true;
    this.emit("remoteSettings", this.remoteSettings);
    this._flush();
  }
  _onPing(flags, sid, p) {
    if (sid !== 0) throw this._pe("PING on stream");
    if (p.length !== 8) { const e = this._pe("bad ping"); e.h2code = EC.FRAME_SIZE_ERROR; throw e; }
    if (flags & F_ACK) {
      const i = this._pings.findIndex((x) => x.payload.equals(p));
      if (i < 0) return;
      const [x] = this._pings.splice(i, 1);
      x.cb(null, Date.now() - x.t, Buffer.from(p));
      return;
    }
    this._write(frame(FT.PING, F_ACK, 0, p));
    this.emit("ping", Buffer.from(p));
  }
  _onGoaway(p) {
    if (p.length < 8) { const e = this._pe("bad goaway"); e.h2code = EC.FRAME_SIZE_ERROR; throw e; }
    const last = p.readUInt32BE(0) & 0x7fffffff, code = p.readUInt32BE(4);
    this._goawayRecv = true;
    this.emit("goaway", code, last, Buffer.from(p.subarray(8)));
    for (const s of [...this._streams.values()]) {
      if (s.id > last && s.id % 2 === (this._type === 1 ? 1 : 0)) { s._shut(EC.REFUSED_STREAM); }
    }
    if (!this._closedFlag) {
      this._closedFlag = true;
      this._maybeFinish();
    }
  }
  _onWindowUpdate(sid, p) {
    if (p.length !== 4) { const e = this._pe("bad window update"); e.h2code = EC.FRAME_SIZE_ERROR; throw e; }
    const inc = p.readUInt32BE(0) & 0x7fffffff;
    if (sid === 0) {
      if (inc === 0) throw this._pe("zero window increment");
      this._sendWin += inc;
      if (this._sendWin > MAX_WINDOW) { const e = this._pe("window overflow"); e.h2code = EC.FLOW_CONTROL_ERROR; throw e; }
      this._flush();
      return;
    }
    const s = this._streams.get(sid);
    if (!s) return;
    if (inc === 0) { this._rst(sid, EC.PROTOCOL_ERROR); s._shut(EC.PROTOCOL_ERROR); return; }
    s._sendWin += inc;
    if (s._sendWin > MAX_WINDOW) { this._rst(sid, EC.FLOW_CONTROL_ERROR); s._shut(EC.FLOW_CONTROL_ERROR); return; }
    this._flush(s);
  }
}

class ClientHttp2Session extends Http2Session {
  constructor(options, socket, authority) {
    super(1, socket, options);
    this._authority = authority;
    this._scheme = authority ? authority.protocol.replace(":", "") : "http";
    const ready = () => {
      if (this._connectEmitted) return;
      this._connectEmitted = true;
      this.emit("connect", this, socket);
    };
    if (socket.connecting === false && socket._h !== null) process.nextTick(ready);
    else socket.once(authority && authority.protocol === "http:" ? "connect" : "secureConnect", ready);
  }
  request(headers, options) {
    if (this.destroyed) throw h2err("ERR_HTTP2_INVALID_SESSION", "The session has been destroyed");
    if (this._closedFlag) throw h2err("ERR_HTTP2_GOAWAY_SESSION", "New streams cannot be created after receiving a GOAWAY");
    options = Object.assign({}, options);
    headers = Object.assign({}, headers);
    if (headers[":method"] === undefined) headers[":method"] = "GET";
    if (headers[":path"] === undefined) headers[":path"] = "/";
    if (headers[":scheme"] === undefined) headers[":scheme"] = this._scheme;
    if (headers[":authority"] === undefined && this._authority) headers[":authority"] = this._authority.host;
    const method = String(headers[":method"]);
    if (options.endStream === undefined) options.endStream = method === "GET" || method === "HEAD" || method === "DELETE";
    if (this._streams.size >= this._remote.maxConcurrentStreams) throw h2err("ERR_HTTP2_OUT_OF_STREAMS", "No stream ID is available because maximum stream ID has been reached");
    const list = toList(headers, true);
    const id = this._nextId;
    this._nextId += 2;
    const s = new ClientHttp2Stream(this, id);
    s.sentHeaders = headers;
    s._wantTrailers = !!options.waitForTrailers;
    this._streams.set(id, s);
    this._sendHeaders(id, list, options.endStream ? F_END_STREAM : 0);
    s.headersSent = true;
    if (options.endStream) { s._localEnded = true; s.endAfterHeaders = true; s.end(); }
    if (options.signal) {
      const abort = () => s.destroy(Object.assign(new Error("The operation was aborted"), { name: "AbortError", code: "ABORT_ERR" }));
      if (options.signal.aborted) process.nextTick(abort); else options.signal.addEventListener("abort", abort, { once: true });
    }
    return s;
  }
}

class ServerHttp2Session extends Http2Session {
  constructor(options, socket, server) {
    super(0, socket, options);
    this.server = server;
  }
  altsvc(alt, originOrStream) {
    if (this.destroyed) throw h2err("ERR_HTTP2_INVALID_SESSION", "The session has been destroyed");
    if (typeof alt !== "string") throw h2err("ERR_INVALID_ARG_TYPE", 'The "alt" argument must be of type string.', TypeError);
    let origin = "";
    let sid = 0;
    if (typeof originOrStream === "number") {
      if (!Number.isInteger(originOrStream) || originOrStream <= 0 || originOrStream > 0xffffffff) throw h2err("ERR_OUT_OF_RANGE", 'The value of "originOrStream" is out of range. It must be > 0 && < 4294967296. Received ' + originOrStream, RangeError);
      sid = originOrStream;
    } else if (typeof originOrStream === "string" || (originOrStream && typeof originOrStream === "object")) {
      let o = typeof originOrStream === "string" ? originOrStream : originOrStream.origin;
      if (typeof o !== "string") throw h2err("ERR_INVALID_ARG_TYPE", 'The "originOrStream" argument must be of type string, number or object with an origin.', TypeError);
      origin = new URL(o).origin;
      if (origin === "null") throw h2err("ERR_HTTP2_ALTSVC_INVALID_ORIGIN", "HTTP/2 ALTSVC frames require a valid origin", TypeError);
    } else if (originOrStream !== undefined) throw h2err("ERR_INVALID_ARG_TYPE", 'The "originOrStream" argument must be of type string or number.', TypeError);
    if (Buffer.byteLength(alt) + Buffer.byteLength(origin) > 16382) throw h2err("ERR_HTTP2_ALTSVC_LENGTH", "HTTP/2 ALTSVC frames are limited to 16382 bytes", TypeError);
    const o = Buffer.from(origin, "latin1");
    const head = Buffer.alloc(2);
    head.writeUInt16BE(o.length);
    this._write(frame(FT.ALTSVC, 0, sid, Buffer.concat([head, o, Buffer.from(alt, "latin1")])));
  }
  origin(...origins) {
    if (this.destroyed) throw h2err("ERR_HTTP2_INVALID_SESSION", "The session has been destroyed");
    if (origins.length === 0) return;
    const parts = [];
    for (const item of origins) {
      let o = typeof item === "string" ? item : item && typeof item === "object" ? item.origin : undefined;
      if (typeof o !== "string") throw h2err("ERR_INVALID_ARG_TYPE", 'The "origin" argument must be of type string or an object with an origin.', TypeError);
      let u;
      try { u = new URL(o); } catch { throw h2err("ERR_HTTP2_INVALID_ORIGIN", "HTTP/2 ORIGIN frames require a valid origin", TypeError); }
      if (u.origin === "null") throw h2err("ERR_HTTP2_INVALID_ORIGIN", "HTTP/2 ORIGIN frames require a valid origin", TypeError);
      const b = Buffer.from(u.origin, "latin1");
      const head = Buffer.alloc(2);
      head.writeUInt16BE(b.length);
      parts.push(head, b);
    }
    const payload = Buffer.concat(parts);
    if (payload.length > 16384) throw h2err("ERR_HTTP2_ORIGIN_LENGTH", "HTTP/2 ORIGIN frames are limited to 16382 bytes", TypeError);
    if (this.encrypted) this._write(frame(FT.ORIGIN, 0, 0, payload));
  }
}

function getDefaultSettings() { return defaultSettings(); }

function getPackedSettings(settings) {
  const s = checkSettings(settings);
  const parts = [];
  for (const k of Object.keys(s)) {
    if (k === "maxHeaderSize") continue;
    const b = Buffer.allocUnsafe(6);
    b.writeUInt16BE(SETTING_ID[k], 0);
    b.writeUInt32BE(typeof s[k] === "boolean" ? (s[k] ? 1 : 0) : s[k], 2);
    parts.push(b);
  }
  return Buffer.concat(parts);
}

function getUnpackedSettings(buf) {
  if (!ArrayBuffer.isView(buf)) throw h2err("ERR_INVALID_ARG_TYPE", 'The "buf" argument must be an instance of Buffer, TypedArray, or DataView.', TypeError);
  const b = Buffer.from(buf.buffer, buf.byteOffset, buf.byteLength);
  if (b.length % 6) throw h2err("ERR_HTTP2_INVALID_PACKED_SETTINGS_LENGTH", "Packed settings length must be a multiple of six", RangeError);
  const out = {};
  for (let i = 0; i < b.length; i += 6) {
    const name = SETTING_NAME[b.readUInt16BE(i)];
    if (!name) continue;
    const v = b.readUInt32BE(i + 2);
    out[name] = name === "enablePush" || name === "enableConnectProtocol" ? !!v : v;
  }
  return out;
}

class Http2ServerRequest extends Readable {
  constructor(stream, headers, options, rawHeaders) {
    super({ highWaterMark: options && options.highWaterMark });
    this._stream = stream;
    this.headers = headers;
    this.rawHeaders = rawHeaders;
    this.trailers = {};
    this.rawTrailers = [];
    this.aborted = false;
    this.complete = false;
    this.httpVersion = "2.0";
    this.httpVersionMajor = 2;
    this.httpVersionMinor = 0;
    this._pending = false;
    stream.on("data", (c) => { if (!this.push(c)) stream.pause(); });
    stream.on("end", () => { this.complete = true; this.push(null); });
    stream.on("trailers", (t, f, raw) => { this.trailers = t; this.rawTrailers = raw; });
    stream.on("aborted", () => { this.aborted = true; this.emit("aborted"); });
    stream.on("close", () => this.emit("close"));
    stream.on("error", (e) => this.emit("error", e));
  }
  get stream() { return this._stream; }
  get socket() { return this._stream.session.socket; }
  get connection() { return this._stream.session.socket; }
  get method() { return this.headers[":method"]; }
  set method(v) { this.headers[":method"] = v; }
  get authority() { return this.headers[":authority"]; }
  get scheme() { return this.headers[":scheme"]; }
  get url() { return this._url !== undefined ? this._url : this.headers[":path"]; }
  set url(v) { this._url = v; }
  get headersDistinct() { const o = {}; for (const [k, v] of Object.entries(this.headers)) o[k] = Array.isArray(v) ? v : [v]; return o; }
  get trailersDistinct() { const o = {}; for (const [k, v] of Object.entries(this.trailers)) o[k] = Array.isArray(v) ? v : [v]; return o; }
  setTimeout(ms, cb) { this._stream.setTimeout(ms, cb); return this; }
  _read() { this._stream.resume(); }
}

class Http2ServerResponse extends Writable {
  constructor(stream, options) {
    super({ decodeStrings: false, autoDestroy: false, emitClose: false });
    this._stream = stream;
    this._headers = {};
    this._trailers = null;
    this.statusCode = 200;
    this.statusMessage = "";
    this.sendDate = !options || options.sendDate !== false;
    this._ended = false;
    this._closedRes = false;
    stream.on("close", () => {
      if (this._closedRes) return;
      this._closedRes = true;
      this.emit("finish");
      this.emit("close");
    });
    stream.on("drain", () => this.emit("drain"));
    stream.on("error", (e) => this.emit("error", e));
    stream.on("wantTrailers", () => { stream.sendTrailers(this._trailers || {}); });
  }
  get finished() { return this._ended; }
  set finished(v) {}
  get writable() { return !this._ended && !this._stream.destroyed; }
  set writable(v) {}
  get writableFinished() { return this._closedRes; }
  get stream() { return this._stream; }
  get socket() { return this._stream.session.socket; }
  get connection() { return this._stream.session.socket; }
  get headersSent() { return this._stream.headersSent; }
  get writableEnded() { return this._ended; }
  get req() { return this._req; }
  setHeader(n, v) {
    if (this.headersSent) throw h2err("ERR_HTTP2_HEADERS_SENT", "Response has already been initiated.");
    this._headers[String(n).toLowerCase()] = v;
    return this;
  }
  appendHeader(n, v) {
    const k = String(n).toLowerCase();
    const cur = this._headers[k];
    if (cur === undefined) this._headers[k] = v;
    else this._headers[k] = (Array.isArray(cur) ? cur : [cur]).concat(v);
    return this;
  }
  getHeader(n) { return this._headers[String(n).toLowerCase()]; }
  getHeaders() { return Object.assign(Object.create(null), this._headers); }
  getHeaderNames() { return Object.keys(this._headers); }
  hasHeader(n) { return String(n).toLowerCase() in this._headers; }
  removeHeader(n) {
    if (this.headersSent) throw h2err("ERR_HTTP2_HEADERS_SENT", "Response has already been initiated.");
    delete this._headers[String(n).toLowerCase()];
  }
  addTrailers(t) { this._trailers = Object.assign(this._trailers || {}, Object.fromEntries(Object.entries(t).map(([k, v]) => [k.toLowerCase(), v]))); }
  writeHead(status, msg, headers) {
    if (typeof msg !== "string") { headers = msg; msg = undefined; }
    if (this.headersSent) throw h2err("ERR_HTTP2_HEADERS_SENT", "Response has already been initiated.");
    this.statusCode = status;
    if (msg !== undefined) this.statusMessage = msg;
    if (headers) {
      if (Array.isArray(headers)) for (let i = 0; i < headers.length; i += 2) this.setHeader(headers[i], headers[i + 1]);
      else for (const k of Object.keys(headers)) this.setHeader(k, headers[k]);
    }
    return this;
  }
  writeContinue() { this._stream.additionalHeaders({ ":status": 100 }); }
  writeEarlyHints(hints) {
    const h = { ":status": 103 };
    if (hints && hints.link) h.link = hints.link;
    this._stream.additionalHeaders(h);
  }
  flushHeaders() { this._sendHead(false); }
  _sendHead(end) {
    if (this._stream.headersSent || this._stream.destroyed || this._stream.closed) return;
    const h = Object.assign({}, this._headers);
    h[":status"] = this.statusCode;
    if (this.sendDate && h.date === undefined) h.date = new Date().toUTCString();
    this._stream.respond(h, { endStream: end, waitForTrailers: !!this._trailers });
  }
  write(chunk, enc, cb) {
    if (typeof enc === "function") { cb = enc; enc = undefined; }
    const stream = this._stream;
    if (this._ended) {
      const e = h2err("ERR_STREAM_WRITE_AFTER_END", "write after end");
      if (typeof cb === "function") process.nextTick(cb, e);
      process.nextTick(() => this.emit("error", e));
      return false;
    }
    if (this._closedRes || stream.destroyed || stream.closed) {
      if (typeof cb === "function") process.nextTick(cb, h2err("ERR_HTTP2_INVALID_STREAM", "The stream has been destroyed"));
      return false;
    }
    this._sendHead(false);
    if (stream._head) { if (typeof cb === "function") process.nextTick(cb); return true; }
    return stream.write(chunk, enc, cb);
  }
  end(chunk, enc, cb) {
    if (typeof chunk === "function") { cb = chunk; chunk = null; enc = null; }
    else if (typeof enc === "function") { cb = enc; enc = null; }
    const stream = this._stream;
    if (this._ended || this._closedRes) { if (typeof cb === "function") process.nextTick(cb); return this; }
    if (chunk !== null && chunk !== undefined) this.write(chunk, enc);
    this._ended = true;
    if (typeof cb === "function") stream.once("finish", cb);
    if (this._closedRes || stream.destroyed || stream.closed) {
      if (!this._closedRes) { this._closedRes = true; this.emit("finish"); this.emit("close"); }
      return this;
    }
    if (!stream.headersSent) {
      if (this._trailers) { this._sendHead(false); stream._wantTrailers = true; }
      else { this._sendHead(true); return this; }
    } else if (this._trailers) stream._wantTrailers = true;
    stream.end();
    return this;
  }
  setTimeout(ms, cb) { this._stream.setTimeout(ms, cb); return this; }
  createPushResponse(headers, cb) {
    this._stream.pushStream(headers, {}, (err, ps) => {
      if (err) { cb(err); return; }
      cb(null, new Http2ServerResponse(ps));
    });
  }
}

function onServerStream(server, stream, headers, flags, rawHeaders) {
  const req = new Http2ServerRequest(stream, headers, undefined, rawHeaders);
  const res = new Http2ServerResponse(stream, server._h2opts);
  res._req = req;
  if (headers[":method"] === "HEAD") stream._head = true;
  if (headers.expect !== undefined) {
    if (/^100-continue$/i.test(headers.expect)) {
      if (server.listenerCount("checkContinue")) { server.emit("checkContinue", req, res); return; }
      res.writeContinue();
    } else if (server.listenerCount("checkExpectation")) { server.emit("checkExpectation", req, res); return; }
    else { res.statusCode = 417; res.end(); return; }
  }
  server.emit("request", req, res);
}

function wireServer(server, session) {
  session.on("stream", (stream, headers, flags, raw) => {
    if (server.listenerCount("stream")) server.emit("stream", stream, headers, flags, raw);
    else if (server.listenerCount("request")) onServerStream(server, stream, headers, flags, raw);
  });
  session.on("error", (e) => { if (server.listenerCount("sessionError")) server.emit("sessionError", e, session); });
  server.emit("session", session);
}

class Http2Server extends net.Server {
  constructor(options, onRequest) {
    if (typeof options === "function") { onRequest = options; options = {}; }
    options = options || {};
    super({ allowHalfOpen: true });
    this._h2opts = options;
    this.timeout = 0;
    this._sessions = new Set();
    if (onRequest) this.on("request", onRequest);
    this.on("connection", (socket) => {
      const session = new ServerHttp2Session(options, socket, this);
      this._sessions.add(session);
      session.once("close", () => this._sessions.delete(session));
      wireServer(this, session);
    });
  }
  setTimeout(ms, cb) { this.timeout = ms; if (cb) this.on("timeout", cb); return this; }
  updateSettings(s) { this._h2opts = Object.assign({}, this._h2opts, { settings: Object.assign({}, this._h2opts.settings, s) }); }
  close(cb) {
    for (const s of this._sessions) s.close();
    return super.close(cb);
  }
}

class Http2SecureServer extends require("node:tls").Server {
  constructor(options, onRequest) {
    if (typeof options === "function") { onRequest = options; options = {}; }
    options = Object.assign({}, options);
    options.ALPNProtocols = options.allowHTTP1 ? ["h2", "http/1.1"] : ["h2"];
    super(options);
    this._h2opts = options;
    this.timeout = 0;
    this._sessions = new Set();
    if (onRequest) this.on("request", onRequest);
    this.on("secureConnection", (socket) => {
      if (options.allowHTTP1 && socket.alpnProtocol !== "h2") { this._h1Server().emit("connection", socket); return; }
      const session = new ServerHttp2Session(options, socket, this);
      this._sessions.add(session);
      session.once("close", () => this._sessions.delete(session));
      wireServer(this, session);
    });
  }
  _h1Server() {
    if (!this._h1) {
      this._h1 = new (require("node:http").Server)();
      for (const ev of ["request", "checkContinue", "checkExpectation", "upgrade", "clientError"]) this._h1.on(ev, (...a) => this.emit(ev, ...a));
    }
    return this._h1;
  }
  setTimeout(ms, cb) { this.timeout = ms; if (cb) this.on("timeout", cb); return this; }
  close(cb) {
    for (const s of this._sessions) s.close();
    return super.close(cb);
  }
}

function createServer(options, onRequest) { return new Http2Server(options, onRequest); }
function createSecureServer(options, onRequest) { return new Http2SecureServer(options, onRequest); }

function connect(authority, options, listener) {
  if (typeof options === "function") { listener = options; options = undefined; }
  options = Object.assign({}, options);
  if (typeof authority === "string") authority = new URL(authority);
  else if (!(authority instanceof URL)) authority = new URL(authority.href || String(authority));
  const protocol = authority.protocol || options.protocol || "https:";
  const port = Number(authority.port) || (protocol === "http:" ? 80 : 443);
  let host = authority.hostname || "localhost";
  if (host.startsWith("[")) host = host.slice(1, -1);
  let socket;
  if (options.createConnection) socket = options.createConnection(authority, options);
  else if (options.socket) socket = options.socket;
  else if (protocol === "http:") socket = net.connect({ host, port });
  else socket = require("node:tls").connect({ host, port, servername: options.servername || (net.isIP(host) ? undefined : host), ALPNProtocols: ["h2"], rejectUnauthorized: options.rejectUnauthorized !== false, ca: options.ca });
  const session = new ClientHttp2Session(options, socket, authority);
  if (listener) session.once("connect", listener);
  return session;
}

const constants = {
  NGHTTP2_SESSION_SERVER: 0, NGHTTP2_SESSION_CLIENT: 1,
  NGHTTP2_STREAM_STATE_IDLE: 1, NGHTTP2_STREAM_STATE_OPEN: 2, NGHTTP2_STREAM_STATE_RESERVED_LOCAL: 3, NGHTTP2_STREAM_STATE_RESERVED_REMOTE: 4,
  NGHTTP2_STREAM_STATE_HALF_CLOSED_LOCAL: 5, NGHTTP2_STREAM_STATE_HALF_CLOSED_REMOTE: 6, NGHTTP2_STREAM_STATE_CLOSED: 7,
  NGHTTP2_FLAG_NONE: 0, NGHTTP2_FLAG_END_STREAM: 1, NGHTTP2_FLAG_END_HEADERS: 4, NGHTTP2_FLAG_ACK: 1, NGHTTP2_FLAG_PADDED: 8, NGHTTP2_FLAG_PRIORITY: 32,
  DEFAULT_SETTINGS_HEADER_TABLE_SIZE: 4096, DEFAULT_SETTINGS_ENABLE_PUSH: 1, DEFAULT_SETTINGS_MAX_CONCURRENT_STREAMS: 4294967295,
  DEFAULT_SETTINGS_INITIAL_WINDOW_SIZE: 65535, DEFAULT_SETTINGS_MAX_FRAME_SIZE: 16384, DEFAULT_SETTINGS_MAX_HEADER_LIST_SIZE: 65535,
  DEFAULT_SETTINGS_ENABLE_CONNECT_PROTOCOL: 0,
  MAX_MAX_FRAME_SIZE: 16777215, MIN_MAX_FRAME_SIZE: 16384, MAX_INITIAL_WINDOW_SIZE: 2147483647,
  NGHTTP2_SETTINGS_HEADER_TABLE_SIZE: 1, NGHTTP2_SETTINGS_ENABLE_PUSH: 2, NGHTTP2_SETTINGS_MAX_CONCURRENT_STREAMS: 3,
  NGHTTP2_SETTINGS_INITIAL_WINDOW_SIZE: 4, NGHTTP2_SETTINGS_MAX_FRAME_SIZE: 5, NGHTTP2_SETTINGS_MAX_HEADER_LIST_SIZE: 6, NGHTTP2_SETTINGS_ENABLE_CONNECT_PROTOCOL: 8,
  PADDING_STRATEGY_NONE: 0, PADDING_STRATEGY_ALIGNED: 1, PADDING_STRATEGY_MAX: 2, PADDING_STRATEGY_CALLBACK: 1,
};
for (const [k, v] of Object.entries(EC)) constants["NGHTTP2_" + k] = v;
for (const n of [":authority", ":method", ":path", ":scheme", ":status", "accept-encoding", "accept-language", "accept-ranges", "accept", "access-control-allow-credentials", "access-control-allow-headers", "access-control-allow-methods", "access-control-allow-origin", "access-control-expose-headers", "access-control-request-headers", "access-control-request-method", "age", "authorization", "cache-control", "connection", "content-disposition", "content-encoding", "content-length", "content-type", "cookie", "date", "dnt", "etag", "expect", "expires", "forwarded", "host", "if-match", "if-modified-since", "if-none-match", "if-range", "if-unmodified-since", "last-modified", "link", "location", "max-forwards", "origin", "pragma", "proxy-authorization", "range", "referer", "retry-after", "server", "set-cookie", "strict-transport-security", "te", "trailer", "transfer-encoding", "upgrade-insecure-requests", "upgrade", "user-agent", "vary", "via", "x-content-type-options", "x-frame-options", "x-xss-protection", "keep-alive", "proxy-connection", "http2-settings", "content-language", "content-location", "content-range", "last-event-id"]) {
  constants["HTTP2_HEADER_" + n.replace(/^:/, "").toUpperCase().replace(/-/g, "_")] = n;
}
for (const m of ["ACL", "BASELINE-CONTROL", "BIND", "CHECKIN", "CHECKOUT", "CONNECT", "COPY", "DELETE", "GET", "HEAD", "LABEL", "LINK", "LOCK", "MERGE", "MKACTIVITY", "MKCALENDAR", "MKCOL", "MKREDIRECTREF", "MKWORKSPACE", "MOVE", "OPTIONS", "ORDERPATCH", "PATCH", "POST", "PRI", "PROPFIND", "PROPPATCH", "PUT", "REBIND", "REPORT", "SEARCH", "TRACE", "UNBIND", "UNCHECKOUT", "UNLINK", "UNLOCK", "UPDATE", "UPDATEREDIRECTREF", "VERSION-CONTROL"]) {
  constants["HTTP2_METHOD_" + m.replace(/-/g, "_")] = m;
}
for (const [code, text] of Object.entries(require("node:http").STATUS_CODES)) {
  constants["HTTP_STATUS_" + (code === "418" ? "TEAPOT" : text.replace(/'/g, "").toUpperCase().replace(/[^A-Z0-9]+/g, "_").replace(/^_|_$/g, ""))] = Number(code);
}

module.exports = {
  connect, createServer, createSecureServer, getDefaultSettings, getPackedSettings, getUnpackedSettings, constants,
  sensitiveHeaders: kSensitive, Http2ServerRequest, Http2ServerResponse,
  Http2Session, ClientHttp2Session, ServerHttp2Session, Http2Stream, ClientHttp2Stream, ServerHttp2Stream, Http2Server, Http2SecureServer,
};
