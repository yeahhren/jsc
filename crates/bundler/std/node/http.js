"use strict";
const EventEmitter = require("node:events");
const net = require("node:net");
const stream = require("node:stream");
const { Readable, Writable } = stream;

const METHODS = ["ACL", "BIND", "CHECKOUT", "CONNECT", "COPY", "DELETE", "GET", "HEAD", "LINK", "LOCK", "M-SEARCH", "MERGE", "MKACTIVITY", "MKCALENDAR", "MKCOL", "MOVE", "NOTIFY", "OPTIONS", "PATCH", "POST", "PROPFIND", "PROPPATCH", "PURGE", "PUT", "QUERY", "REBIND", "REPORT", "SEARCH", "SOURCE", "SUBSCRIBE", "TRACE", "UNBIND", "UNLINK", "UNLOCK", "UNSUBSCRIBE"];
const STATUS_CODES = { 100: "Continue", 101: "Switching Protocols", 102: "Processing", 103: "Early Hints", 200: "OK", 201: "Created", 202: "Accepted", 203: "Non-Authoritative Information", 204: "No Content", 205: "Reset Content", 206: "Partial Content", 207: "Multi-Status", 208: "Already Reported", 226: "IM Used", 300: "Multiple Choices", 301: "Moved Permanently", 302: "Found", 303: "See Other", 304: "Not Modified", 305: "Use Proxy", 307: "Temporary Redirect", 308: "Permanent Redirect", 400: "Bad Request", 401: "Unauthorized", 402: "Payment Required", 403: "Forbidden", 404: "Not Found", 405: "Method Not Allowed", 406: "Not Acceptable", 407: "Proxy Authentication Required", 408: "Request Timeout", 409: "Conflict", 410: "Gone", 411: "Length Required", 412: "Precondition Failed", 413: "Payload Too Large", 414: "URI Too Long", 415: "Unsupported Media Type", 416: "Range Not Satisfiable", 417: "Expectation Failed", 418: "I'm a Teapot", 421: "Misdirected Request", 422: "Unprocessable Entity", 423: "Locked", 424: "Failed Dependency", 425: "Too Early", 426: "Upgrade Required", 428: "Precondition Required", 429: "Too Many Requests", 431: "Request Header Fields Too Large", 451: "Unavailable For Legal Reasons", 500: "Internal Server Error", 501: "Not Implemented", 502: "Bad Gateway", 503: "Service Unavailable", 504: "Gateway Timeout", 505: "HTTP Version Not Supported", 506: "Variant Also Negotiates", 507: "Insufficient Storage", 508: "Loop Detected", 509: "Bandwidth Limit Exceeded", 510: "Not Extended", 511: "Network Authentication Required" };

const badNameOp = __host.fn("http.badName");
const badValueOp = __host.fn("http.badValue");
const utf8LenOp = __host.fn("http.utf8len");
const snapHeadersOp = __host.fn("http.snapHeaders");
const httpHeadersOp = __host.httpHeaders, httpRawHeadersOp = __host.httpRawHeaders;
function ownValue(o, k, v) { Object.defineProperty(o, k, { value: v, writable: true, configurable: true, enumerable: true }); }
function validateHeaderName(n) {
  if (typeof n !== "string" || badNameOp(n)) throw Object.assign(new TypeError('Header name must be a valid HTTP token ["' + n + '"]'), { code: "ERR_INVALID_HTTP_TOKEN" });
}
function validateHeaderValue(n, v) {
  if (v === undefined) throw Object.assign(new TypeError('Invalid value "undefined" for header "' + n + '"'), { code: "ERR_HTTP_INVALID_HEADER_VALUE" });
  if (badValueOp(typeof v === "string" ? v : String(v))) throw Object.assign(new TypeError('Invalid character in header content ["' + n + '"]'), { code: "ERR_INVALID_CHAR" });
}

const NAME_CACHE = new Map();
function lowerName(n) {
  let l = NAME_CACHE.get(n);
  if (l === undefined) {
    validateHeaderName(n);
    l = n.toLowerCase();
    if (NAME_CACHE.size < 512) NAME_CACHE.set(n, l);
  }
  return l;
}

const parseHeadOp = __host.fn("http.parseHead");
const EMPTY = Buffer.alloc(0);
const PARSE_ERRORS = { HPE_INVALID_HEADER_TOKEN: "Parse Error: Invalid header", HPE_INVALID_METHOD: "Parse Error: Invalid method encountered", HPE_INVALID_CONSTANT: "Parse Error: Expected HTTP/" };

class Parser {
  constructor(kind, handlers) {
    this.kind = kind;
    this.h = handlers;
    this.buf = EMPTY;
    this.state = "head";
    this.remaining = 0;
    this.chunkState = "size";
    this.headReq = false;
    this.upgraded = false;
    this.dropRest = false;
  }
  feed(data) {
    this.buf = this.buf.length ? Buffer.concat([this.buf, data]) : data;
    this._run();
  }
  _run() {
    for (;;) {
      if (this.upgraded) return;
      if (this.state === "head") {
        const r = parseHeadOp(this.buf, this.kind === "request");
        if (typeof r === "number") {
          if (this.buf.length > 80 * 1024) this.h.onError(Object.assign(new Error("Parse Error: Header overflow"), { code: "HPE_HEADER_OVERFLOW" }));
          return;
        }
        if (typeof r === "string") { this.h.onError(Object.assign(new Error(PARSE_ERRORS[r]), { code: r })); return; }
        this.buf = this.buf.subarray(r[0]);
        if (!this._parseHead(r)) return;
      } else if (this.state === "length") {
        if (this.remaining === 0) { this._end(); continue; }
        if (!this.buf.length) return;
        const n = Math.min(this.remaining, this.buf.length);
        const chunk = this.buf.subarray(0, n);
        this.buf = this.buf.subarray(n);
        this.remaining -= n;
        this.h.onBody(chunk);
        if (this.remaining === 0) this._end();
      } else if (this.state === "chunked") {
        if (!this._chunked()) return;
      } else if (this.state === "eof") {
        if (this.buf.length) { const c = this.buf; this.buf = EMPTY; this.h.onBody(c); }
        return;
      } else return;
    }
  }
  _chunked() {
    for (;;) {
      if (this.chunkState === "size") {
        const i = this.buf.indexOf("\r\n");
        if (i < 0) return false;
        const line = this.buf.toString("latin1", 0, i);
        this.buf = this.buf.subarray(i + 2);
        const n = parseInt(line.split(";")[0].trim(), 16);
        if (Number.isNaN(n)) { this.h.onError(Object.assign(new Error("Parse Error: Invalid chunk size"), { code: "HPE_INVALID_CHUNK_SIZE" })); return false; }
        if (n === 0) this.chunkState = "trailer";
        else { this.remaining = n; this.chunkState = "data"; }
      } else if (this.chunkState === "data") {
        if (!this.buf.length) return false;
        const n = Math.min(this.remaining, this.buf.length);
        const chunk = this.buf.subarray(0, n);
        this.buf = this.buf.subarray(n);
        this.remaining -= n;
        this.h.onBody(chunk);
        if (this.remaining === 0) this.chunkState = "crlf";
      } else if (this.chunkState === "crlf") {
        if (this.buf.length < 2) return false;
        this.buf = this.buf.subarray(2);
        this.chunkState = "size";
      } else if (this.chunkState === "trailer") {
        const i = this.buf.indexOf("\r\n");
        if (i < 0) return false;
        this.buf = this.buf.subarray(i + 2);
        if (i === 0) { this._end(); return true; }
      }
    }
  }
  _end() {
    this.state = "head";
    this.chunkState = "size";
    if (this.dropRest) { this.dropRest = false; this.buf = EMPTY; }
    this.h.onEnd();
  }
  finish() {
    if (this.state === "eof") { this.state = "head"; this.closeEnd = true; this.h.onEnd(); return true; }
    return this.state === "head" && this.buf.length === 0;
  }
  _parseHead(r) {
    const info = { headers: r[5], lower: r[9], major: r[3], minor: r[4], upgrade: r[8] };
    if (this.kind === "request") { info.method = r[1]; info.url = r[2]; } else { info.status = r[1]; info.statusText = r[2]; }
    const cl = r[6], chunked = r[7];
    if (this.kind === "response" && info.status >= 100 && info.status < 200 && info.status !== 101) {
      this.h.onInformational && this.h.onInformational(info);
      return true;
    }
    const noBody = this.kind === "response" && (this.headReq || info.status === 204 || info.status === 304 || info.status === 101);
    const skip = this.h.onHead(info);
    if (info.upgrade && (this.kind === "request" || info.status === 101)) {
      if (this.h.onUpgrade(this.buf) !== true) {
        this.upgraded = true;
        this.buf = EMPTY;
        return false;
      }
      this.dropRest = true;
    }
    if (noBody || skip) { this._end(); return true; }
    if (chunked) { this.state = "chunked"; this.chunkState = "size"; }
    else if (cl >= 0) { this.state = "length"; this.remaining = cl; }
    else if (this.kind === "request") { this._end(); }
    else this.state = "eof";
    return true;
  }
}

function hasEndListeners(r) {
  const e = r._events;
  return e !== undefined && (e.end !== undefined || e.close !== undefined || e.data !== undefined || e.readable !== undefined);
}
const Q_DEFER = 1, Q_BODIED = 2, Q_RSDONE = 4, Q_DEAD = 8;
const DEFER_EVENTS = new Set(["end", "data", "readable", "close"]);
const KEEP_FIRST = new Set(["age", "authorization", "content-length", "content-type", "etag", "expires", "from", "host", "if-modified-since", "if-unmodified-since", "last-modified", "location", "max-forwards", "proxy-authorization", "referer", "retry-after", "server", "user-agent"]);

const EMPTY_MAP = new Map();
const IM_LAZY = { autoDestroy: true, lazyState: true };
const IM_STATE = { autoDestroy: true };
const OW_LAZY = { decodeStrings: false, autoDestroy: false, emitClose: false, lazyState: true };
const OW_STATE = { decodeStrings: false, autoDestroy: false, emitClose: false };
class IncomingMessage extends Readable {
  constructor(socket) {
    super(IM_LAZY);
    this.socket = socket;
    this.httpVersion = "1.1"; this.httpVersionMajor = 1; this.httpVersionMinor = 1;
    this.complete = false;
    this.headers = {}; this.rawHeaders = [];
    this.url = ""; this.method = null;
    this._rqf = 0;
  }
  get _readableState() {
    const s = stream.makeReadableState(IM_STATE);
    const q = this._rqf;
    if ((q & Q_DEAD) !== 0) { s.ended = true; s.endEmitted = true; s.destroyed = true; s.closed = true; }
    this._rqf = q | Q_RSDONE;
    Object.defineProperty(this, "_readableState", { value: s, writable: true, configurable: true, enumerable: true });
    return s;
  }
  set _readableState(v) { this._rqf |= Q_RSDONE; Object.defineProperty(this, "_readableState", { value: v, writable: true, configurable: true, enumerable: true }); }
  get connection() { return this.socket; }
  get headers() { const c = this._hcap; const h = c === null ? {} : httpHeadersOp(c); ownValue(this, "headers", h); return h; }
  set headers(v) { ownValue(this, "headers", v); }
  get rawHeaders() { const c = this._hcap; const r = c === null ? [] : httpRawHeadersOp(c); ownValue(this, "rawHeaders", r); return r; }
  set rawHeaders(v) { ownValue(this, "rawHeaders", v); }
  _flushEnd() { const q = this._rqf; if ((q & Q_DEFER) !== 0) { this._rqf = q & ~Q_DEFER; this.push(null); } }
  _dumpDeferred() {
    const q = this._rqf;
    if ((q & Q_DEFER) === 0) return;
    this.readable = false;
    if ((q & Q_RSDONE) === 0) { this._rqf = (q & ~Q_DEFER) | Q_DEAD; return; }
    this._rqf = q & ~Q_DEFER;
    const s = this._readableState;
    s.ended = true; s.endEmitted = true; s.destroyed = true; s.closed = true;
  }
  on(ev, fn) { if ((this._rqf & Q_DEFER) !== 0 && DEFER_EVENTS.has(ev)) this._flushEnd(); return super.on(ev, fn); }
  addListener(ev, fn) { if ((this._rqf & Q_DEFER) !== 0 && DEFER_EVENTS.has(ev)) this._flushEnd(); return super.addListener(ev, fn); }
  prependListener(ev, fn) { if ((this._rqf & Q_DEFER) !== 0 && DEFER_EVENTS.has(ev)) this._flushEnd(); return super.prependListener(ev, fn); }
  once(ev, fn) { if ((this._rqf & Q_DEFER) !== 0 && DEFER_EVENTS.has(ev)) this._flushEnd(); return super.once(ev, fn); }
  prependOnceListener(ev, fn) { if ((this._rqf & Q_DEFER) !== 0 && DEFER_EVENTS.has(ev)) this._flushEnd(); return super.prependOnceListener(ev, fn); }
  read(n) { if ((this._rqf & Q_DEFER) !== 0) this._flushEnd(); return super.read(n); }
  resume() { if ((this._rqf & Q_DEFER) !== 0) this._flushEnd(); return super.resume(); }
  pipe(d, o) { if ((this._rqf & Q_DEFER) !== 0) this._flushEnd(); return super.pipe(d, o); }
  [Symbol.asyncIterator]() { if ((this._rqf & Q_DEFER) !== 0) this._flushEnd(); return super[Symbol.asyncIterator](); }
  get headersDistinct() {
    if (this._distinct === undefined) {
      const d = {}, raw = this.rawHeaders;
      for (let i = 0; i < raw.length; i += 2) {
        const k = raw[i].toLowerCase();
        (d[k] || (d[k] = [])).push(raw[i + 1]);
      }
      this._distinct = d;
    }
    return this._distinct;
  }
  set headersDistinct(v) { this._distinct = v; }
  get trailers() { return this._trailers === undefined ? (this._trailers = {}) : this._trailers; }
  set trailers(v) { this._trailers = v; }
  get rawTrailers() { return this._rawTrailers === undefined ? (this._rawTrailers = []) : this._rawTrailers; }
  set rawTrailers(v) { this._rawTrailers = v; }
  _read() { if (this._resume) { const f = this._resume; this._resume = null; f(); } }
  setTimeout(ms, cb) { if (this.socket) this.socket.setTimeout(ms, cb); return this; }
  _setHeaders(raw, lower) {
    this.rawHeaders = raw;
    const h = this.headers;
    for (let i = 0, j = 0; i < raw.length; i += 2, j++) {
      const k = lower[j], v = raw[i + 1];
      const cur = h[k];
      if (cur === undefined) h[k] = k === "set-cookie" ? [v] : v;
      else if (k === "set-cookie") cur.push(v);
      else if (!KEEP_FIRST.has(k)) h[k] = cur + (k === "cookie" ? "; " : ", ") + v;
    }
  }
}
IncomingMessage.prototype.statusCode = null;
IncomingMessage.prototype._hcap = null;
IncomingMessage.prototype.upgrade = false;
IncomingMessage.prototype.statusMessage = null;
IncomingMessage.prototype.aborted = false;

class OutgoingMessage extends Writable {
  constructor() {
    super(OW_LAZY);
    this._headers = EMPTY_MAP;
    this._fastLen = -1;
    this._headerSent = false;
    this._chunked = false;
    this.finished = false;
    this.socket = null;
    this._ended = false;
    this.sendDate = true;
    this.useChunkedEncodingByDefault = true;
  }
  get _writableState() {
    const s = stream.makeWritableState(OW_STATE);
    const f = this._hflags;
    if ((f & W_LEND) !== 0) { s.ending = true; s.finalCalled = true; s.finished = true; }
    this._hflags = (f & ~W_LEND) | W_MAT;
    Object.defineProperty(this, "_writableState", { value: s, writable: true, configurable: true, enumerable: true });
    return s;
  }
  set _writableState(v) { this._hflags = (this._hflags & ~W_LEND) | W_MAT; Object.defineProperty(this, "_writableState", { value: v, writable: true, configurable: true, enumerable: true }); }
  _mat() {
    const snap = this._hsnap;
    if (snap !== null) {
      const hf = this._hflags;
      if ((hf & S_LINES) === 0) {
        if ((hf & S_SNAPL) !== 0) { this._hsnap = snap[0]; this._hflags = (hf & ~S_SNAPL) | S_LINES; }
        else this._hsnap = null;
        const a = snap[2];
        if (this._headers === EMPTY_MAP) this._headers = new Map();
        for (let i = 0; i < a.length; i += 3) this._headers.set(a[i + 1], [a[i], a[i + 2]]);
      }
    }
    if (this._fastLen >= 0) {
      if (this._headers === EMPTY_MAP) this._headers = new Map();
      this._headers.set("content-length", ["Content-Length", this._fastLen]);
      this._fastLen = -1;
    }
  }
  get headersSent() { return this._headerSent; }
  get connection() { return this.socket; }
  setHeader(name, value) {
    const k = lowerName(name); validateHeaderValue(name, value);
    if (this._headerSent) throw Object.assign(new Error("Cannot set headers after they are sent to the client"), { code: "ERR_HTTP_HEADERS_SENT" });
    if (this._hsnap !== null) this._mat();
    if (this._headers === EMPTY_MAP) this._headers = new Map();
    this._headers.set(k, [name, value]);
    return this;
  }
  setHeaders(h) { for (const [k, v] of h instanceof Map || typeof h.entries === "function" ? h.entries() : Object.entries(h)) this.setHeader(k, v); return this; }
  appendHeader(name, value) {
    this._mat();
    const k = String(name).toLowerCase();
    const cur = this._headers.get(k);
    if (!cur) return this.setHeader(name, value);
    const arr = Array.isArray(cur[1]) ? cur[1] : [cur[1]];
    this._headers.set(k, [cur[0], arr.concat(value)]);
    return this;
  }
  getHeader(name) { if (this._fastLen >= 0 || this._hsnap !== null) this._mat(); const h = this._headers.get(String(name).toLowerCase()); return h ? h[1] : undefined; }
  getHeaders() { this._mat(); const o = Object.create(null); for (const [k, v] of this._headers) o[k] = v[1]; return o; }
  getHeaderNames() { this._mat(); return [...this._headers.keys()]; }
  getRawHeaderNames() { this._mat(); return [...this._headers.values()].map((v) => v[0]); }
  hasHeader(name) { if (this._fastLen >= 0 || this._hsnap !== null) this._mat(); return this._headers.has(String(name).toLowerCase()); }
  removeHeader(name) { this._mat(); if (this._headerSent) throw Object.assign(new Error("Cannot remove headers after they are sent to the client"), { code: "ERR_HTTP_HEADERS_SENT" }); this._headers.delete(String(name).toLowerCase()); }
  flushHeaders() { this._sendHead(); }
  setTimeout(ms, cb) { if (cb) this.once("timeout", cb); if (this.socket) this.socket.setTimeout(ms); return this; }
  addTrailers() {}
  _headerLines(extra) {
    let out = "";
    this._headers.forEach((e) => {
      const name = e[0], value = e[1];
      if (Array.isArray(value)) for (let i = 0; i < value.length; i++) out += name + ": " + value[i] + "\r\n";
      else out += name + ": " + value + "\r\n";
    });
    return extra ? out + extra : out;
  }
  _writeRaw(data, cb) {
    if (this.socket && !this.socket.destroyed) this.socket.write(data, cb); else if (cb) cb();
  }
  _write(chunk, enc, cb) {
    this._sendHead();
    const b = typeof chunk === "string" ? Buffer.from(chunk, enc) : chunk;
    if (this._noBody) { cb(); return; }
    if (this._chunked) {
      if (b.length === 0) { cb(); return; }
      this._writeRaw(Buffer.concat([Buffer.from(b.length.toString(16) + "\r\n"), b, Buffer.from("\r\n")]), cb);
    } else this._writeRaw(b, cb);
  }
  _final(cb) {
    this._sendHead();
    if (this._chunked && !this._noBody) this._writeRaw("0\r\n\r\n", () => { this.finished = true; cb(); this._afterFinish(); });
    else { this.finished = true; cb(); this._afterFinish(); }
  }
  _afterFinish() {}
  end(chunk, enc, cb) {
    if (typeof chunk === "function") { cb = chunk; chunk = null; enc = null; }
    else if (typeof enc === "function") { cb = enc; enc = null; }
    if (!this._headerSent && !this.hasHeader("content-length") && !this._hasTransferEncoding()) {
      const len = chunk == null ? 0 : typeof chunk === "string" ? Buffer.byteLength(chunk, enc || "utf8") : chunk.length;
      this._autoLength(len);
    }
    return super.end(chunk, enc, cb);
  }
  _hasTransferEncoding() { return this.hasHeader("transfer-encoding"); }
  _autoLength() {}
}
OutgoingMessage.prototype._hsnap = null;
OutgoingMessage.prototype._hflags = 0;

const F_DATE = 1, F_KA = 2, F_CLOSE = 4, F_CL = 8, F_TE = 16, F_FRAME = 32, F_NOBODY = 64, F_LAST = 128;
const B_HTTP10 = 1, B_CLOSE = 2, B_KEEPALIVE = 4, B_UPGRADE = 8, B_EXPECT = 16, B_BODY = 32, B_CONNECT = 64, B_HOST = 128, B_EXPECT_OTHER = 256, B_HTTP20 = 512, B_HTTP09 = 1024;
const B_LEGACY = B_HTTP10 | B_HTTP20 | B_HTTP09;
const EV_HEAD = 16, EV_BODY = 32, EV_END = 64, EV_ERROR = 128, EV_UPGRADE = 256;
const httpEndOp = __host.httpEnd;
const tick1 = __host.tick1, ticksIdle = __host.ticksIdle, tickFront1 = __host.tickFront1;

const S_KA = 256, S_FLUSHED = 512, S_CLOSED = 1024, S_SENT = 2048, W_MAT = 4096, W_LEND = 8192, S_QUEUED = 16384, S_HELDEND = 32768, S_LINES = 65536, S_SNAPL = 131072, F_RENDER = 255;
function linesOf(res, hf) { return (hf & S_LINES) !== 0 ? res._hsnap : (hf & S_SNAPL) !== 0 ? res._hsnap[0] : null; }
const eeEmit = EventEmitter.prototype.emit;

function finishNT(res) {
  const cb = res._endCb;
  if (cb !== null) { res._endCb = null; cb(); }
  const st = res._conn;
  if ((res._hflags & S_CLOSED) !== 0 || !ticksIdle()) {
    if ((res._hflags & S_CLOSED) === 0) tick1(emitCloseNT, res);
    if (st !== null && st.cur === res) advance(st, res);
    const ev = res._events;
    if (ev === undefined || ev.finish !== undefined || res.emit !== eeEmit) res.emit("finish");
    return;
  }
  let ok = false;
  try {
    if (st !== null && st.cur === res) advance(st, res);
    const ev = res._events;
    if (ev === undefined || ev.finish !== undefined || res.emit !== eeEmit) res.emit("finish");
    ok = true;
  } finally {
    if (ok && ticksIdle()) emitCloseNT(res); else tickFront1(emitCloseNT, res);
  }
}
function emitCloseNT(res) {
  const f = res._hflags;
  if ((f & S_CLOSED) !== 0) return;
  res._hflags = f | S_CLOSED;
  const ev = res._events;
  if (ev === undefined || ev.close !== undefined || res.emit !== eeEmit) res.emit("close");
}

class ServerResponse extends OutgoingMessage {
  constructor(req, server) {
    super();
    this.req = req;
    this._server = server;
    this._sk = undefined;
    this._noBody = req.method === "HEAD";
    const v10 = req.httpVersionMinor === 0 && req.httpVersionMajor === 1;
    this._hflags = (this._hflags & (W_MAT | W_LEND)) | (v10 ? 0 : S_KA);
    if (v10) this.useChunkedEncodingByDefault = false;
    this._conn = null;
  }
  get socket() { const sk = this._sk; if (sk !== undefined) return sk; const st = this._conn; return st !== null && st.cur === this ? st.sock : null; }
  set socket(v) { this._sk = v; }
  get _headerSent() { return (this._hflags & S_SENT) !== 0; }
  set _headerSent(v) { this._hflags = v ? this._hflags | S_SENT : this._hflags & ~S_SENT; }
  get _headFlushed() { return (this._hflags & S_FLUSHED) !== 0; }
  set _headFlushed(v) { this._hflags = v ? this._hflags | S_FLUSHED : this._hflags & ~S_FLUSHED; }
  get _keepAlive() { return (this._hflags & S_KA) !== 0; }
  set _keepAlive(v) { this._hflags = v ? this._hflags | S_KA : this._hflags & ~S_KA; }
  get _closed() { return (this._hflags & S_CLOSED) !== 0; }
  set _closed(v) { this._hflags = v ? this._hflags | S_CLOSED : this._hflags & ~S_CLOSED; }
  get _server() { const st = this._conn; return st !== null ? st.server : this._srv; }
  set _server(v) { this._srv = v; }
  assignSocket(s) { this.socket = s; }
  detachSocket() { this.socket = null; }
  writeHead(status, reason, headers) {
    if (this._headerSent) throw Object.assign(new Error("Cannot write headers after they are sent to the client"), { code: "ERR_HTTP_HEADERS_SENT" });
    if (typeof reason !== "string") { headers = reason; reason = undefined; }
    const code = status | 0;
    if (code < 100 || code > 999) throw Object.assign(new RangeError("Invalid status code: " + status), { code: "ERR_HTTP_INVALID_STATUS_CODE" });
    if (reason !== undefined) this.statusMessage = reason;
    else if (!this.statusMessage) this.statusMessage = STATUS_CODES[code] || "unknown";
    this.statusCode = code;
    if (headers) {
      if (Array.isArray(headers)) {
        if (Array.isArray(headers[0])) for (const [k, v] of headers) this.appendHeader(k, v);
        else for (let i = 0; i < headers.length; i += 2) this.appendHeader(headers[i], headers[i + 1]);
      } else if (this._headers === EMPTY_MAP && this._hsnap === null && this._fastLen < 0 && (this._hsnap = snapHeadersOp(headers)) !== undefined) {
      } else {
        this._hsnap = null;
        for (const k of Object.keys(headers)) this.setHeader(k, headers[k]);
      }
    }
    this._storeHeader(false);
    return this;
  }
  _implicitHead(known) {
    const status = this.statusCode, code = status | 0;
    if (code < 100 || code > 999) throw Object.assign(new RangeError("Invalid status code: " + status), { code: "ERR_HTTP_INVALID_STATUS_CODE" });
    if (!this.statusMessage) this.statusMessage = STATUS_CODES[code] || "unknown";
    this.statusCode = code;
    this._storeHeader(known);
  }
  writeContinue(cb) { this._writeRaw("HTTP/1.1 100 Continue\r\n\r\n", cb); }
  writeProcessing(cb) { this._writeRaw("HTTP/1.1 102 Processing\r\n\r\n", cb); }
  writeEarlyHints() {}
  _autoLength(len) { if (!this._noBody && !this._headerSent && this.statusCode >= 200 && this.statusCode !== 204 && this.statusCode !== 304) this.setHeader("Content-Length", len); }
  _storeHeader(known) {
    const code = this.statusCode;
    if (code === 204 || code === 304 || (code >= 100 && code < 200)) this._noBody = true;
    let lines = null, st = 0, teChunked = false, connClose = false, snapL = 0;
    const snap = this._hsnap;
    if (snap === null) {
      const h = this._headers;
      if (h !== EMPTY_MAP && h.size !== 0) {
        lines = [];
        h.forEach((e, k) => {
          const name = e[0], v = e[1];
          if (Array.isArray(v)) for (let i = 0; i < v.length; i++) lines.push(name, v[i]);
          else lines.push(name, v);
          if (k === "content-length") st |= 1;
          else if (k === "transfer-encoding") { st |= 2; if (/chunked/i.test(String(v))) teChunked = true; }
          else if (k === "connection") { st |= 4; if (/close/i.test(String(v))) connClose = true; }
          else if (k === "date") st |= 8;
        });
      }
    } else if ((snap[1] & 6) === 0) {
      lines = snap[0];
      st = snap[1];
      snapL = S_SNAPL;
    } else {
      this._mat();
      lines = [];
      this._headers.forEach((e, k) => {
        const name = e[0], v = e[1];
        if (Array.isArray(v)) for (let i = 0; i < v.length; i++) lines.push(name, v[i]);
        else lines.push(name, v);
        if (k === "content-length") st |= 1;
        else if (k === "transfer-encoding") { st |= 2; if (/chunked/i.test(String(v))) teChunked = true; }
        else if (k === "connection") { st |= 4; if (/close/i.test(String(v))) connClose = true; }
        else if (k === "date") st |= 8;
      });
    }
    let s = (this._hflags & ~(F_RENDER | S_LINES | S_SNAPL)) | snapL;
    let f = 0;
    if (this.sendDate && (st & 8) === 0) f |= F_DATE;
    const cn = this._conn;
    if ((cn !== null ? cn.server : this._srv)._closing) s &= ~S_KA;
    const chunkedDefault = this.useChunkedEncodingByDefault;
    if ((st & 4) === 0) {
      if ((s & S_KA) !== 0 && ((st & 1) !== 0 || chunkedDefault)) f |= F_KA;
      else { f |= F_CLOSE; s &= ~S_KA; }
    } else if (connClose) s &= ~S_KA;
    const hasBody = !this._noBody;
    if ((st & 3) === 0) {
      if (!hasBody) {}
      else if (!chunkedDefault) s &= ~S_KA;
      else if (known) f |= F_CL;
      else { f |= F_TE; this._chunked = true; }
    } else if ((st & 2) !== 0 && hasBody) this._chunked = teChunked;
    if (!hasBody) f |= F_NOBODY;
    else if (this._chunked && (f & F_TE) === 0) f |= F_FRAME;
    if ((s & S_SNAPL) === 0 && lines !== null) { this._hsnap = lines; s |= S_LINES; }
    this._hflags = s | f | S_SENT;
  }
  _kaSecs() { const t = this._server.keepAliveTimeout; return t ? Math.floor(t / 1000) : -1; }
  _sendHead() {
    if ((this._hflags & S_SENT) === 0) this._implicitHead(false);
    const hf = this._hflags;
    if ((hf & S_FLUSHED) !== 0) return;
    this._hflags = hf | S_FLUSHED;
    this._writeRaw(httpEndOp(-1, this.statusCode, this.statusMessage, linesOf(this, hf), null, hf & F_RENDER & ~(F_LAST | F_CL), this._kaSecs()));
  }
  _write(chunk, enc, cb) {
    if ((this._hflags & S_FLUSHED) !== 0) { super._write(chunk, enc, cb); return; }
    if ((this._hflags & S_SENT) === 0) this._implicitHead(false);
    const hf = this._hflags;
    this._hflags = hf | S_FLUSHED;
    const b = this._noBody ? null : typeof chunk === "string" ? Buffer.from(chunk, enc) : chunk;
    this._writeRaw(httpEndOp(-1, this.statusCode, this.statusMessage, linesOf(this, hf), b, hf & F_RENDER & ~(F_LAST | F_CL), this._kaSecs()), cb);
  }
  _writeRaw(data, cb) {
    if ((this._hflags & S_QUEUED) !== 0) { this._conn.held.get(this).push(data, cb); return; }
    const s = this.socket;
    if (s !== null && !s.destroyed && !s.writableEnded) { if (cb) s.write(data, cb); else s.write(data); } else if (cb) cb();
  }
  _final(cb) {
    this._sendHead();
    const done = () => { this.finished = true; cb(); this._afterFinish(); };
    if (this._chunked && !this._noBody) this._writeRaw("0\r\n\r\n", done); else done();
  }
  _afterFinish() {
    const st = this._conn;
    if (st !== null && st.cur === this) advance(st, this);
    if ((this._hflags & S_CLOSED) === 0) this.once("finish", () => tick1(emitCloseNT, this));
  }
  end(chunk, enc, cb) {
    let str = false;
    if (chunk != null) {
      const t = typeof chunk;
      if (t === "string") str = true;
      else if (t === "function") { cb = chunk; chunk = null; enc = null; }
    }
    if (enc != null && typeof enc === "function") { cb = enc; enc = null; }
    if (this.finished) {
      if (typeof cb === "function") this.once("finish", cb);
      return this;
    }
    const hf0 = this._hflags;
    const lazy = (hf0 & W_MAT) === 0;
    const s = lazy ? null : this._writableState;
    if ((hf0 & S_FLUSHED) !== 0 || (!lazy && (s.ending || s.writing || s.corked || s.destroyed || s.queue.length !== 0))) return this._endSlow(chunk, enc, cb);
    if (str) { if (enc && enc !== "utf8" && enc !== "utf-8") chunk = Buffer.from(chunk, enc); }
    else if (chunk != null && !(chunk instanceof Uint8Array)) return this._endSlow(chunk, enc, cb);
    if ((hf0 & S_SENT) === 0) this._implicitHead(true);
    const hf = this._hflags;
    this._hflags = lazy ? hf | S_FLUSHED | W_LEND : hf | S_FLUSHED;
    const lines = linesOf(this, hf);
    const flags = (hf & F_RENDER) | F_LAST;
    const st = this._conn;
    const server = st !== null ? st.server : this._srv;
    const kt = server.keepAliveTimeout;
    const ka = kt ? Math.floor(kt / 1000) : -1;
    this.finished = true;
    if (!lazy) { s.ending = true; s.finalCalled = true; s.finished = true; }
    if (typeof cb === "function") this._endCb = cb;
    if ((hf & S_QUEUED) !== 0) {
      st.held.get(this).push(httpEndOp(-1, this.statusCode, this.statusMessage, lines, chunk, flags, ka), null);
      this._hflags |= S_HELDEND;
      const ev = this._events;
      if (ev !== undefined && ev.prefinish !== undefined) this.emit("prefinish");
      return this;
    }
    const sk = this._sk;
    const sock = sk !== undefined ? sk : st !== null && st.cur === this ? st.sock : null;
    if (sock !== null) {
      if (st !== null && st.native) {
        const wk = sock._wk;
        if (wk >= 0) {
          const ws = sock._writableState;
          if (!ws.ending) {
            if (sock._wb === null && ws.length === 0) {
              let r;
              try { r = httpEndOp(wk, this.statusCode, this.statusMessage, lines, chunk, flags, ka); }
              catch (e) { sock.destroy(e); r = 0; }
              if (typeof r === "number") sock._bytesWritten += r;
              else { sock._bytesWritten += r[0]; sock.write(r[1]); }
            } else sock.write(httpEndOp(-1, this.statusCode, this.statusMessage, lines, chunk, flags, ka));
          }
        }
      } else if (!sock.destroyed && !sock.writableEnded) sock.write(httpEndOp(-1, this.statusCode, this.statusMessage, lines, chunk, flags, ka));
    }
    tick1(finishNT, this);
    const ev = this._events;
    if (ev !== undefined && ev.prefinish !== undefined) this.emit("prefinish");
    return this;
  }
  _endSlow(chunk, enc, cb) {
    super.end(chunk, enc, cb);
    this.writable = true;
    return this;
  }
}
ServerResponse.prototype._hflags = 0;
ServerResponse.prototype._sk = undefined;
ServerResponse.prototype._endCb = null;
ServerResponse.prototype._conn = null;
ServerResponse.prototype._srv = null;
ServerResponse.prototype._headers = EMPTY_MAP;
ServerResponse.prototype._fastLen = -1;
ServerResponse.prototype._chunked = false;
ServerResponse.prototype.finished = false;
ServerResponse.prototype._ended = false;
ServerResponse.prototype.sendDate = true;
ServerResponse.prototype.useChunkedEncodingByDefault = true;
ServerResponse.prototype.statusCode = 200;
ServerResponse.prototype.statusMessage = undefined;
ServerResponse.prototype._noBody = false;

const eeInit = EventEmitter.init;
const IM_PROTO = IncomingMessage.prototype;
const SR_PROTO = ServerResponse.prototype;
function newIncoming(sock, method, url, bits, cap) {
  let major = 1, minor = 1, ver = "1.1";
  if ((bits & B_LEGACY) !== 0) {
    if ((bits & B_HTTP10) !== 0) { minor = 0; ver = "1.0"; }
    else if ((bits & B_HTTP20) !== 0) { major = 2; minor = 0; ver = "2.0"; }
    else { major = 0; minor = 9; ver = "0.9"; }
  }
  if (EventEmitter.init !== eeInit) {
    const r = new IncomingMessage(sock);
    delete r.headers; delete r.rawHeaders;
    r._hcap = cap;
    r.method = method; r.url = url;
    r.httpVersion = ver; r.httpVersionMajor = major; r.httpVersionMinor = minor;
    return r;
  }
  return { __proto__: IM_PROTO, _events: { __proto__: null }, readable: true, socket: sock, httpVersionMajor: major, httpVersionMinor: minor, httpVersion: ver, complete: false, _hcap: cap, url, method, _rqf: 0 };
}
IM_PROTO.complete = false;
IM_PROTO._eventsCount = 0;
IM_PROTO._maxListeners = undefined;
IM_PROTO._rqf = 0;
function newServerResponse(req, server, bits, st) {
  const v10 = (bits & B_LEGACY) !== 0;
  const ka = v10 ? (bits & B_KEEPALIVE) !== 0 : (bits & B_CLOSE) === 0;
  if (EventEmitter.init !== eeInit) {
    const r = new ServerResponse(req, server);
    r._keepAlive = ka; r._conn = st; r.useChunkedEncodingByDefault = !v10;
    return r;
  }
  const r = { __proto__: SR_PROTO, _events: { __proto__: null }, writable: true, useChunkedEncodingByDefault: !v10, sendDate: true, finished: false, req, _conn: st, _hflags: ka ? S_KA : 0, _hsnap: null, _headers: EMPTY_MAP };
  if (req.method === "HEAD") r._noBody = true;
  return r;
}
SR_PROTO._eventsCount = 0;
SR_PROTO._maxListeners = undefined;

function connBits(info) {
  let bits = info.major === 1 && info.minor === 0 ? B_HTTP10 : info.major === 2 ? B_HTTP20 : info.major === 0 ? B_HTTP09 : 0;
  const h = info.headers;
  for (let i = 0; i < h.length; i += 2) {
    const k = info.lower[i >> 1], v = String(h[i + 1]);
    if (k === "connection") { if (/(^|,)\s*close\s*(,|$)/i.test(v)) bits |= B_CLOSE; if (/(^|,)\s*keep-alive\s*(,|$)/i.test(v)) bits |= B_KEEPALIVE; }
    else if (k === "host") bits |= B_HOST;
    else if (k === "expect") bits |= /100-continue/i.test(v) ? B_EXPECT : B_EXPECT_OTHER;
  }
  if (info.upgrade) bits |= B_UPGRADE;
  if (info.method === "CONNECT") bits |= B_CONNECT | B_UPGRADE;
  return bits;
}

function destroySoon(sock) {
  if (sock.writable) sock.end();
  if (sock.writableFinished) sock.destroy();
  else sock.once("finish", () => sock.destroy());
}

function advance(st, res) {
  st.cur = null;
  st.inflight--;
  const rq = res.req;
  const q = rq._rqf;
  if ((q & Q_DEFER) !== 0) {
    rq.readable = false;
    if ((q & Q_RSDONE) === 0) rq._rqf = (q & ~Q_DEFER) | Q_DEAD;
    else {
      rq._rqf = q & ~Q_DEFER;
      const s = rq._readableState;
      s.ended = true; s.endEmitted = true; s.destroyed = true; s.closed = true;
    }
  }
  if (res._sk !== undefined) res._sk = null;
  const sock = st.sock;
  if ((res._hflags & S_KA) === 0) { st.dead = true; destroySoon(sock); return; }
  const next = st.queue.length !== 0 ? st.queue.shift() : undefined;
  if (next !== undefined) { assign(st, next); return; }
  sock._idle = true;
  const server = st.server;
  if (server._closing) { sock.destroy(); return; }
  const kt = server.keepAliveTimeout;
  if (kt && (st.native ? sock._wk >= 0 : !sock.destroyed)) {
    if (sock._timeout === kt && sock._timer !== null) sock._last = Date.now();
    else sock.setTimeout(kt);
  }
}

function assign(st, res) {
  st.cur = res;
  const parts = st.held.get(res);
  st.held.delete(res);
  const f = res._hflags;
  res._hflags = f & ~(S_QUEUED | S_HELDEND);
  for (let i = 0; i < parts.length; i += 2) res._writeRaw(parts[i], parts[i + 1]);
  if ((f & S_HELDEND) !== 0) tick1(finishNT, res);
}

const PARSE_MESSAGES = {
  HPE_INVALID_METHOD: "Parse Error: Invalid method encountered", HPE_INVALID_URL: "Parse Error: Invalid URL", HPE_INVALID_CONSTANT: "Parse Error: Expected HTTP/",
  HPE_INVALID_VERSION: "Parse Error: Invalid HTTP version", HPE_INVALID_HEADER_TOKEN: "Parse Error: Invalid header value char", HPE_LF_EXPECTED: "Parse Error: Missing expected LF after header value",
  HPE_HEADER_OVERFLOW: "Parse Error: Header overflow", HPE_INVALID_CONTENT_LENGTH: "Parse Error: Invalid character in Content-Length", HPE_UNEXPECTED_CONTENT_LENGTH: "Parse Error: Content-Length can't be present with Transfer-Encoding",
  HPE_INVALID_TRANSFER_ENCODING: "Parse Error: Request has invalid `Transfer-Encoding`", HPE_INVALID_CHUNK_SIZE: "Parse Error: Invalid character in chunk size",
};

class Agent extends EventEmitter {
  constructor(options = {}) {
    super();
    this.options = Object.assign({ path: null }, options);
    this.keepAlive = !!options.keepAlive;
    this.keepAliveMsecs = options.keepAliveMsecs || 1000;
    this.maxSockets = options.maxSockets || Infinity;
    this.maxTotalSockets = options.maxTotalSockets || Infinity;
    this.maxFreeSockets = options.maxFreeSockets === undefined ? 256 : options.maxFreeSockets;
    this.scheduling = options.scheduling || "lifo";
    this.sockets = Object.create(null); this.freeSockets = Object.create(null); this.requests = Object.create(null);
    this.totalSocketCount = 0;
    this.defaultPort = 80; this.protocol = "http:";
  }
  getName(o) {
    let n = (o.host || "localhost") + ":" + (o.port || "") + ":" + (o.localAddress || "");
    if (o.family === 4 || o.family === 6) n += ":" + o.family;
    if (o.protocol === "https:") n += ":tls:" + (o.servername || "") + ":" + (o.rejectUnauthorized === false ? "0" : "1") + ":" + (typeof o.ca === "string" ? o.ca : "");
    return n;
  }
  createConnection(o) {
    if (o.protocol === "https:") return require("node:tls").connect({ host: o.host, port: o.port, servername: o.servername || o.host, rejectUnauthorized: o.rejectUnauthorized !== false, ca: o.ca });
    return net.connect({ host: o.host, port: o.port, localAddress: o.localAddress, family: o.family, timeout: 0 });
  }
  addRequest(req, o) {
    const name = this.getName(o);
    const free = this.freeSockets[name];
    while (free && free.length) {
      const s = this.scheduling === "fifo" ? free.shift() : free.pop();
      if (!free.length) delete this.freeSockets[name];
      if (s.destroyed) continue;
      this._unfree(s);
      s.ref();
      this._lease(req, s, name, true);
      return;
    }
    const used = this.sockets[name];
    if ((used ? used.length : 0) >= this.maxSockets || this.totalSocketCount >= this.maxTotalSockets) {
      (this.requests[name] || (this.requests[name] = [])).push([req, o]);
      return;
    }
    this._create(req, o, name);
  }
  _create(req, o, name) {
    const s = this.createConnection(o);
    s._agentName = name;
    (this.sockets[name] || (this.sockets[name] = [])).push(s);
    this.totalSocketCount++;
    s.once("close", () => this._forget(s, name));
    this._lease(req, s, name, false);
  }
  _lease(req, s, name, reused) {
    req.reusedSocket = reused;
    req._onSocket(s, reused, this, name);
  }
  _drop(map, name, s) {
    const l = map[name];
    if (!l) return false;
    const i = l.indexOf(s);
    if (i < 0) return false;
    l.splice(i, 1);
    if (!l.length) delete map[name];
    return true;
  }
  _forget(s, name) {
    const a = this._drop(this.sockets, name, s);
    const b = this._drop(this.freeSockets, name, s);
    if (a || b) this.totalSocketCount--;
    this._unfree(s);
    this._pump();
  }
  _pump() {
    for (const name of Object.keys(this.requests)) {
      const q = this.requests[name];
      while (q.length) {
        const used = this.sockets[name];
        if ((used ? used.length : 0) >= this.maxSockets || this.totalSocketCount >= this.maxTotalSockets) break;
        const [req, o] = q.shift();
        if (!req.destroyed) this._create(req, o, name);
      }
      if (!q.length) delete this.requests[name];
    }
  }
  _unfree(s) {
    if (s._onFreeData) { s.off("data", s._onFreeData); s._onFreeData = null; }
    if (s._onFreeError) { s.off("error", s._onFreeError); s._onFreeError = null; }
  }
  _release(s, name) {
    const q = this.requests[name];
    while (q && q.length) {
      const [req] = q.shift();
      if (!q.length) delete this.requests[name];
      if (req.destroyed) continue;
      this._lease(req, s, name, true);
      return;
    }
    const free = this.freeSockets[name];
    if (!this.keepAlive || s.destroyed || (free ? free.length : 0) >= this.maxFreeSockets) { s.destroy(); return; }
    this._drop(this.sockets, name, s);
    (free || (this.freeSockets[name] = [])).push(s);
    s.setKeepAlive(true, this.keepAliveMsecs);
    s.setTimeout(0);
    s.unref();
    s._onFreeData = () => s.destroy();
    s._onFreeError = () => s.destroy();
    s.on("data", s._onFreeData);
    s.on("error", s._onFreeError);
    this.emit("free", s, { name });
  }
  keepSocketAlive() { return true; }
  reuseSocket() {}
  destroy() {
    for (const map of [this.sockets, this.freeSockets]) for (const k of Object.keys(map)) for (const s of map[k].slice()) s.destroy();
  }
}
const globalAgent = new Agent({ keepAlive: true });

class ClientRequest extends OutgoingMessage {
  constructor(opts, cb) {
    super();
    this._opts = opts;
    this.method = (opts.method || "GET").toUpperCase();
    this.path = opts.path || "/";
    this.host = opts.hostname || opts.host || "localhost";
    this.protocol = opts.protocol || "http:";
    this.agent = opts.agent;
    this.aborted = false;
    this.reusedSocket = false;
    this.maxHeadersCount = null;
    this._noBody = false;
    this._socketReady = false;
    this._pendingWrites = [];
    if (cb) this.once("response", cb);
    if (opts.headers) {
      if (Array.isArray(opts.headers)) for (let i = 0; i < opts.headers.length; i += 2) this.setHeader(opts.headers[i], opts.headers[i + 1]);
      else for (const k of Object.keys(opts.headers)) if (opts.headers[k] !== undefined) this.setHeader(k, opts.headers[k]);
    }
    if (opts.auth && !this.hasHeader("authorization")) this.setHeader("Authorization", "Basic " + Buffer.from(opts.auth).toString("base64"));
    const port = opts.port || (this.protocol === "https:" ? 443 : 80);
    this._port = port;
    if (!this.hasHeader("host")) this.setHeader("Host", this.host.includes(":") && !this.host.startsWith("[") ? "[" + this.host + "]" : this.host + (port !== (this.protocol === "https:" ? 443 : 80) ? ":" + port : ""));
    if (opts.signal) {
      if (opts.signal.aborted) process.nextTick(() => this.destroy(Object.assign(new Error("The operation was aborted"), { name: "AbortError", code: "ABORT_ERR" })));
      else opts.signal.addEventListener("abort", () => this.destroy(Object.assign(new Error("The operation was aborted"), { name: "AbortError", code: "ABORT_ERR" })), { once: true });
    }
    this._connect();
    if (opts.timeout) this.setTimeout(opts.timeout);
  }
  setTimeout(ms, cb) {
    this._timeoutMs = ms;
    return super.setTimeout(ms, cb);
  }
  _connect() {
    const o = this._opts;
    if (o.createConnection) {
      this._agent = null;
      this._onSocket(o.createConnection(o, () => {}), false, null, null);
      return;
    }
    let agent = o.agent;
    if (agent === undefined) agent = this.protocol === "https:" ? require("node:https").globalAgent : globalAgent;
    else if (agent === false) agent = new Agent();
    this._agent = agent;
    agent.addRequest(this, { protocol: this.protocol, host: this.host, port: this._port, servername: o.servername, rejectUnauthorized: o.rejectUnauthorized, ca: o.ca, localAddress: o.localAddress, family: o.family });
  }
  _onSocket(sock, reused, agent, name) {
    this.socket = sock;
    this._agentName = name;
    this._sockReleased = false;
    this._buildParser(sock);
    const ready = () => {
      if (this.destroyed) return;
      this._socketReady = true;
      this.emit("socket", sock);
      const w = this._pendingWrites;
      this._pendingWrites = [];
      for (const f of w) f();
    };
    const onError = (e) => { if (this._responded) { return; } this.destroy(e); };
    const onClose = () => {
      if (this._parser && !this._parserDone && this._res) { const ok = this._parser.finish(); if (!ok) this._res.destroy(Object.assign(new Error("aborted"), { code: "ECONNRESET" })); }
      else if (!this._res && !this.destroyed) this.destroy(Object.assign(new Error("socket hang up"), { code: "ECONNRESET" }));
    };
    const onTimeout = () => this.emit("timeout");
    sock.on("error", onError);
    sock.on("close", onClose);
    sock.on("timeout", onTimeout);
    sock.on("data", this._onData);
    this._handlers = [["error", onError], ["close", onClose], ["timeout", onTimeout], ["data", this._onData]];
    if (this._timeoutMs) sock.setTimeout(this._timeoutMs);
    if (reused) process.nextTick(ready);
    else sock.once(this.protocol === "https:" ? "secureConnect" : "connect", ready);
  }
  _detach() {
    const sock = this.socket;
    if (!sock || !this._handlers) return;
    for (const [ev, fn] of this._handlers) sock.off(ev, fn);
    this._handlers = null;
    this._sockReleased = true;
  }
  _reusable(info) {
    const agent = this._agent;
    if (!agent || !agent.keepAlive || this.aborted || this.destroyed || !this.finished || this._parser.closeEnd) return false;
    const rc = this.getHeader("connection");
    if (rc !== undefined && /close/i.test(String(rc))) return false;
    let conn = "";
    for (let i = 0; i < info.headers.length; i += 2) if (info.headers[i].toLowerCase() === "connection") conn += info.headers[i + 1] + ",";
    if (info.major === 1 && info.minor === 0) return /keep-alive/i.test(conn);
    return !/close/i.test(conn);
  }
  _buildParser(sock) {
    const self = this;
    this._parser = new Parser("response", {
      onHead(info) {
        const res = new IncomingMessage(sock);
        self._res = res;
        res.httpVersionMajor = info.major; res.httpVersionMinor = info.minor; res.httpVersion = info.major + "." + info.minor;
        res.statusCode = info.status; res.statusMessage = info.statusText;
        res._setHeaders(info.headers, info.lower);
        res.req = self;
        self._info = info;
        self._responded = true;
        self._parser.headReq = self.method === "HEAD";
        if (info.status === 101) return false;
        if (self.listenerCount("response") === 0) res.resume();
        self.emit("response", res);
        return false;
      },
      onBody(chunk) {
        const res = self._res;
        if (!res.push(chunk)) { sock.pause(); res._resume = () => sock.resume(); }
      },
      onEnd() {
        const res = self._res;
        self._parserDone = true;
        res.complete = true;
        res.push(null);
        if (self._reusable(self._info)) {
          let settled = false;
          res.once("end", () => {
            if (settled) return;
            settled = true;
            self._detach();
            if (sock.destroyed) return;
            sock.setTimeout(0);
            self._agent._release(sock, self._agentName);
          });
          res.once("close", () => {
            if (settled) return;
            settled = true;
            if (!sock.destroyed) sock.destroy();
          });
          return;
        }
        sock.end();
        res.once("end", () => { if (!sock.destroyed) sock.destroy(); });
      },
      onUpgrade(rest) {
        self.emit("upgrade", self._res, sock, rest);
      },
      onError(e) { self.destroy(e); },
      onInformational(info) { self.emit("information", { statusCode: info.status, statusMessage: info.statusText, httpVersion: info.major + "." + info.minor, headers: {}, rawHeaders: info.headers }); },
    });
    this._parser.headReq = this.method === "HEAD";
    this._onData = (d) => this._parser.feed(d);
  }
  _autoLength(len) { if (!this._headerSent && this.method !== "GET" && this.method !== "HEAD" && this.method !== "DELETE" && this.method !== "OPTIONS" && this.method !== "TRACE" && this.method !== "CONNECT" || len > 0) this.setHeader("Content-Length", len); }
  _sendHead() {
    if (this._headerSent) return;
    this._headerSent = true;
    const hasLen = this.hasHeader("content-length");
    const hasTE = this.hasHeader("transfer-encoding");
    const needsBody = !(this.method === "GET" || this.method === "HEAD" || this.method === "DELETE" || this.method === "OPTIONS" || this.method === "TRACE" || this.method === "CONNECT");
    if (!hasLen && !hasTE && needsBody) this._chunked = true;
    else if (hasTE) this._chunked = /chunked/i.test(String(this.getHeader("transfer-encoding")));
    let extra = "";
    if (!this.hasHeader("connection")) extra += "Connection: " + (this._agent && this._agent.keepAlive ? "keep-alive" : "close") + "\r\n";
    if (this._chunked && !hasTE) extra += "Transfer-Encoding: chunked\r\n";
    this._writeRaw(this.method + " " + this.path + " HTTP/1.1\r\n" + this._headerLines(extra) + "\r\n");
  }
  _write(chunk, enc, cb) {
    if (this._socketReady) super._write(chunk, enc, cb);
    else this._pendingWrites.push(() => super._write(chunk, enc, cb));
  }
  _final(cb) {
    if (this._socketReady) super._final(cb);
    else this._pendingWrites.push(() => super._final(cb));
  }
  _destroy(err, cb) {
    this.aborted = true;
    if (this.socket && !this.socket.destroyed && !this._sockReleased) this.socket.destroy();
    if (err && !this._responded) process.nextTick(() => this.emit("error", err));
    else if (err && this._res && !this._res.destroyed) this._res.destroy(err);
    cb(null);
  }
  abort() { this.destroy(); }
  setNoDelay() {}
  setSocketKeepAlive() {}
}

function noop() {}

class HttpConn {
  constructor(server, sock) {
    this.server = server; this.sock = sock; this.cur = null; this.queue = []; this.held = null; this.res = null; this.inflight = 0; this.req = null; this.native = false; this.dead = false;
    this.onEnd = () => onSockEnd(this);
    this.onClose = () => onSockClose(this);
    this.onTimeout = () => onSockTimeout(this);
  }
}

function headCommon(st, req, bits) {
  const server = st.server, sock = st.sock;
  const res = newServerResponse(req, server, bits, st);
  st.req = req;
  st.res = res;
  st.inflight++;
  sock._idle = false;
  if (st.cur === null) st.cur = res;
  else { res._hflags |= S_QUEUED; (st.held === null ? (st.held = new Map()) : st.held).set(res, []); st.queue.push(res); }
  if (st.native && sock._wb !== null) { sock._rawPause(); sock._whenFlushed(() => { if (!sock.destroyed && !st.dead) sock._rawResume(); }); }
  if ((bits & (B_LEGACY | B_HOST)) === 0 && server.requireHostHeader !== false) { res.writeHead(400, ["Connection", "close"]); res.end(); return; }
  if ((bits & (B_EXPECT | B_EXPECT_OTHER)) !== 0 && (bits & B_LEGACY) === 0) {
    if ((bits & B_EXPECT) !== 0) {
      if (server.listenerCount("checkContinue") > 0) { server.emit("checkContinue", req, res); return; }
      res.writeContinue();
    } else {
      if (server.listenerCount("checkExpectation") > 0) server.emit("checkExpectation", req, res);
      else { res.writeHead(417); res.end(); }
      return;
    }
  }
  const evs = server._events;
  const l = evs === undefined ? undefined : evs.request;
  if (typeof l === "function") l.call(server, req, res); else server.emit("request", req, res);
}

function onBodyChunk(st, chunk) {
  const req = st.req;
  if (req === null) return;
  req._rqf |= Q_BODIED;
  if (!req.push(chunk)) {
    const sock = st.sock;
    if (st.native) sock._rawPause(); else sock._rawPaused = true;
    req._resume = () => sock._rawResume();
  }
}

function onBodyEnd(st) {
  const req = st.req;
  if (req === null) return;
  req.complete = true;
  const q = req._rqf;
  if ((q & (Q_BODIED | Q_RSDONE)) !== 0 || hasEndListeners(req)) { req.push(null); return; }
  req._rqf = q | Q_DEFER;
  const rs = st.res;
  if (rs !== null && rs.finished && st.cur !== rs) req._dumpDeferred();
}

function parseError(st, code) {
  const e = Object.assign(new Error(PARSE_MESSAGES[code] || "Parse Error: " + code), { code });
  const server = st.server, sock = st.sock;
  st.dead = true;
  if (server.listenerCount("clientError")) { server.emit("clientError", e, sock); return; }
  const cur = st.cur;
  if (sock.writable && (cur === null || !cur._headFlushed)) sock.write(code === "HPE_HEADER_OVERFLOW" ? "HTTP/1.1 431 Request Header Fields Too Large\r\nConnection: close\r\n\r\n" : "HTTP/1.1 400 Bad Request\r\nConnection: close\r\n\r\n");
  sock.destroy();
}

function detachConn(st) {
  const sock = st.sock;
  st.dead = true;
  sock.removeListener("end", st.onEnd);
  sock.removeListener("close", st.onClose);
  sock.removeListener("timeout", st.onTimeout);
  sock.removeListener("error", noop);
  sock.setTimeout(0);
  sock._httpOff();
  sock._raw = null;
}

function onUpgradeHead(st, req, bits, rest) {
  const server = st.server, sock = st.sock;
  req.upgrade = true;
  const connect = (bits & B_CONNECT) !== 0;
  const ev = connect ? "connect" : "upgrade";
  if (server.listenerCount(ev) > 0) {
    detachConn(st);
    server.emit(ev, req, sock, rest);
    return false;
  }
  if (connect) { sock.destroy(); return false; }
  req.upgrade = false;
  headCommon(st, req, bits & ~B_UPGRADE);
  if (st.native && (bits & B_BODY) === 0 && !st.dead) onBodyEnd(st);
  return true;
}

function onNativeHttp(f, a, b, c, d, e) {
  const st = this;
  if (st.dead) return;
  const sock = st.sock;
  if (sock._wk < 0) return;
  if (sock._timeout > 0) sock._touch();
  if (f === EV_HEAD) {
    const req = newIncoming(st.sock, a, b, c, d);
    headCommon(st, req, c);
    if ((c & B_BODY) === 0 && !st.dead) onBodyEnd(st);
    return;
  }
  if ((f & EV_BODY) !== 0) { onBodyChunk(st, a); if ((f & EV_END) !== 0) onBodyEnd(st); return; }
  if (f === EV_END) { onBodyEnd(st); return; }
  if (f === EV_UPGRADE) return onUpgradeHead(st, newIncoming(st.sock, a, b, c, d), c, e);
  if (f === EV_ERROR) parseError(st, a);
}

function makeParser(st) {
  const sock = st.sock;
  let upBits = 0;
  const parser = new Parser("request", {
    onHead(info) {
      if (st.dead) return true;
      const bits = connBits(info);
      const req = newIncoming(sock, info.method, info.url, bits, null);
      req.httpVersionMajor = info.major; req.httpVersionMinor = info.minor; req.httpVersion = info.major + "." + info.minor;
      req._setHeaders(info.headers, info.lower);
      if (info.upgrade) { st.req = req; upBits = bits; return false; }
      headCommon(st, req, bits);
      return false;
    },
    onBody(chunk) { onBodyChunk(st, chunk); },
    onEnd() { onBodyEnd(st); },
    onUpgrade(rest) { return onUpgradeHead(st, st.req, upBits, rest); },
    onError(e) { parseError(st, e.code); },
  });
  return parser;
}

function onSockEnd(st) {
  const sock = st.sock;
  if (st.inflight > 0) {
    const reqs = [];
    if (st.cur !== null) reqs.push(st.cur.req);
    for (const r of st.queue) reqs.push(r.req);
    for (const r of reqs) if (!r.complete) { r.aborted = true; r.emit("aborted"); }
  }
  if (sock.writable) sock.end();
}

function onSockClose(st) {
  st.dead = true;
  const req = st.req;
  if (req !== null && !req.complete) { req.aborted = true; req.destroy(); }
  const pending = [];
  if (st.cur !== null) pending.push(st.cur);
  for (const r of st.queue) pending.push(r);
  for (const r of pending) if (!r.finished) emitCloseNT(r);
}

function onSockTimeout(st) {
  const server = st.server, sock = st.sock;
  if (st.inflight > 0 && !server.timeout) return;
  const req = st.req !== null && !st.req.complete ? st.req : null;
  const reqT = req !== null && req.emit("timeout", sock);
  const res = st.cur;
  const resT = res !== null && res.emit("timeout", sock);
  const srvT = server.emit("timeout", sock);
  if (!reqT && !resT && !srvT) sock.destroy();
}

class Server extends net.Server {
  constructor(options, listener) {
    if (typeof options === "function") { listener = options; options = {}; }
    super({ allowHalfOpen: true });
    this._http = options || {};
    this.timeout = 0; this.keepAliveTimeout = 5000; this.headersTimeout = 60000; this.requestTimeout = 300000; this.maxHeadersCount = null;
    this.requireHostHeader = this._http.requireHostHeader !== false;
    if (listener) this.on("request", listener);
    this.on("connection", (s) => this._onConnection(s));
  }
  setTimeout(ms, cb) { this.timeout = ms; if (cb) this.on("timeout", cb); return this; }
  closeAllConnections() { for (const s of this._conns) s.destroy(); }
  closeIdleConnections() { for (const s of this._conns) if (s._idle) s.destroy(); }
  close(cb) { this._closing = true; this.closeIdleConnections(); return super.close(cb); }
  _onConnection(sock) {
    const st = new HttpConn(this, sock);
    sock._idle = true;
    sock.on("end", st.onEnd);
    sock.on("error", noop);
    sock.on("close", st.onClose);
    sock.on("timeout", st.onTimeout);
    sock.setTimeout(this.timeout || this.headersTimeout || 60000);
    if (typeof sock._setHttp === "function" && sock._setHttp(onNativeHttp, st)) { st.native = true; return; }
    const parser = makeParser(st);
    if (typeof sock._setRaw === "function") sock._setRaw((d) => parser.feed(d));
    else sock.on("data", (d) => parser.feed(d));
  }
}

Server.prototype._closing = false;
function createServer(options, listener) { return new Server(options, listener); }

function urlToOptions(u) {
  const o = { protocol: u.protocol, hostname: u.hostname.startsWith("[") ? u.hostname.slice(1, -1) : u.hostname, hash: u.hash, search: u.search, pathname: u.pathname, path: (u.pathname || "") + (u.search || ""), href: u.href };
  if (u.port !== "") o.port = Number(u.port);
  if (u.username || u.password) o.auth = decodeURIComponent(u.username) + ":" + decodeURIComponent(u.password);
  return o;
}

function normalizeRequestArgs(input, options, cb, defaultProtocol) {
  if (typeof input === "string") input = urlToOptions(new URL(input));
  else if (input instanceof URL) input = urlToOptions(input);
  else { cb = options; options = input; input = null; }
  if (typeof options === "function") { cb = options; options = input || {}; }
  else options = Object.assign(input || {}, options);
  if (!options.protocol) options.protocol = defaultProtocol;
  return [options, cb];
}

function request(input, options, cb) {
  const [opts, c] = normalizeRequestArgs(input, options, cb, "http:");
  if (opts.protocol !== "http:") throw Object.assign(new TypeError('Protocol "' + opts.protocol + '" not supported. Expected "http:"'), { code: "ERR_INVALID_PROTOCOL" });
  return new ClientRequest(opts, c);
}
function get(input, options, cb) { const r = request(input, options, cb); r.end(); return r; }

function validateInteger() {}

module.exports = {
  METHODS, STATUS_CODES, Agent, globalAgent, ClientRequest, IncomingMessage, OutgoingMessage, Server, ServerResponse, createServer, request, get,
  validateHeaderName, validateHeaderValue, maxHeaderSize: 16384, setMaxIdleHTTPParsers() {},
  _Parser: Parser, _normalizeRequestArgs: normalizeRequestArgs, _ClientRequest: ClientRequest, _globalAgent: globalAgent, _Agent: Agent,
};
