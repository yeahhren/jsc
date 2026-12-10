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
      this.upgraded = true;
      this.h.onUpgrade(this.buf);
      this.buf = EMPTY;
      return false;
    }
    if (noBody || skip) { this._end(); return true; }
    if (chunked) { this.state = "chunked"; this.chunkState = "size"; }
    else if (cl >= 0) { this.state = "length"; this.remaining = cl; }
    else if (this.kind === "request") { this._end(); }
    else this.state = "eof";
    return true;
  }
}

let dateAt = 0, dateStr = "";
function httpDate() {
  const now = Date.now();
  if (now - dateAt >= 1000) { dateAt = now; dateStr = new Date(now).toUTCString(); }
  return dateStr;
}
function sockWrite(sock, data) {
  if (!sock._writeNow(data)) sock.write(data);
}

function hasEndListeners(r) {
  const e = r._events;
  return e !== undefined && (e.end !== undefined || e.close !== undefined || e.data !== undefined || e.readable !== undefined);
}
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
    this._deferEnd = false; this._bodied = false; this._rsDone = false; this._deadEnd = false;
  }
  get _readableState() {
    const s = stream.makeReadableState(IM_STATE);
    if (this._deadEnd) { s.ended = true; s.endEmitted = true; s.destroyed = true; s.closed = true; }
    this._rsDone = true;
    Object.defineProperty(this, "_readableState", { value: s, writable: true, configurable: true, enumerable: true });
    return s;
  }
  set _readableState(v) { this._rsDone = true; Object.defineProperty(this, "_readableState", { value: v, writable: true, configurable: true, enumerable: true }); }
  get connection() { return this.socket; }
  _flushEnd() { if (this._deferEnd) { this._deferEnd = false; this.push(null); } }
  _dumpDeferred() {
    if (!this._deferEnd) return;
    this._deferEnd = false;
    this.readable = false;
    if (!this._rsDone) { this._deadEnd = true; return; }
    const s = this._readableState;
    s.ended = true; s.endEmitted = true; s.destroyed = true; s.closed = true;
  }
  on(ev, fn) { if (this._deferEnd && DEFER_EVENTS.has(ev)) this._flushEnd(); return super.on(ev, fn); }
  addListener(ev, fn) { if (this._deferEnd && DEFER_EVENTS.has(ev)) this._flushEnd(); return super.addListener(ev, fn); }
  prependListener(ev, fn) { if (this._deferEnd && DEFER_EVENTS.has(ev)) this._flushEnd(); return super.prependListener(ev, fn); }
  once(ev, fn) { if (this._deferEnd && DEFER_EVENTS.has(ev)) this._flushEnd(); return super.once(ev, fn); }
  prependOnceListener(ev, fn) { if (this._deferEnd && DEFER_EVENTS.has(ev)) this._flushEnd(); return super.prependOnceListener(ev, fn); }
  read(n) { if (this._deferEnd) this._flushEnd(); return super.read(n); }
  resume() { if (this._deferEnd) this._flushEnd(); return super.resume(); }
  pipe(d, o) { if (this._deferEnd) this._flushEnd(); return super.pipe(d, o); }
  [Symbol.asyncIterator]() { if (this._deferEnd) this._flushEnd(); return super[Symbol.asyncIterator](); }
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
IncomingMessage.prototype.statusMessage = null;
IncomingMessage.prototype.aborted = false;

class OutgoingMessage extends Writable {
  constructor() {
    super(OW_LAZY);
    this._lw = 1;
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
    if (this._lw === 2) { s.ending = true; s.finalCalled = true; s.finished = true; }
    this._lw = 0;
    Object.defineProperty(this, "_writableState", { value: s, writable: true, configurable: true, enumerable: true });
    return s;
  }
  set _writableState(v) { this._lw = 0; Object.defineProperty(this, "_writableState", { value: v, writable: true, configurable: true, enumerable: true }); }
  _mat() {
    const snap = this._hsnap;
    if (snap !== null) {
      this._hsnap = null;
      const a = snap[2];
      if (this._headers === EMPTY_MAP) this._headers = new Map();
      for (let i = 0; i < a.length; i += 3) this._headers.set(a[i + 1], [a[i], a[i + 2]]);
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

class ServerResponse extends OutgoingMessage {
  constructor(req, server) {
    super();
    this.req = req;
    this._server = server;
    this.statusCode = 200;
    this.statusMessage = undefined;
    this.socket = req.socket;
    this._noBody = req.method === "HEAD";
    this._http10 = req.httpVersionMinor === 0 && req.httpVersionMajor === 1;
    this._keepAlive = true;
  }
  assignSocket(s) { this.socket = s; }
  writeHead(status, reason, headers) {
    if (this._headerSent) throw Object.assign(new Error("Cannot write headers after they are sent to the client"), { code: "ERR_HTTP_HEADERS_SENT" });
    if (typeof reason !== "string") { headers = reason; reason = undefined; }
    this.statusCode = status | 0;
    if (this.statusCode < 100 || this.statusCode > 999) throw Object.assign(new RangeError("Invalid status code: " + status), { code: "ERR_HTTP_INVALID_STATUS_CODE" });
    if (reason) this.statusMessage = reason;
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
    return this;
  }
  writeContinue() { this._writeRaw("HTTP/1.1 100 Continue\r\n\r\n"); }
  writeProcessing() { this._writeRaw("HTTP/1.1 102 Processing\r\n\r\n"); }
  writeEarlyHints() {}
  _autoLength(len) { if (!this._noBody && !this._headerSent && this.statusCode >= 200 && this.statusCode !== 204 && this.statusCode !== 304) this.setHeader("Content-Length", len); }
  _headText() {
    if (this._hsnap !== null) this._mat();
    this._headerSent = true;
    const code = this.statusCode;
    const noBodyStatus = code === 204 || code === 304 || (code >= 100 && code < 200);
    if (noBodyStatus) this._noBody = true;
    const hs = this._headers;
    const hasLen = hs.has("content-length");
    const hasTE = hs.has("transfer-encoding");
    if (!this._noBody && !hasLen && !hasTE) {
      if (this._http10) this._keepAlive = false; else this._chunked = true;
    } else if (hasTE) this._chunked = /chunked/i.test(String(this.getHeader("transfer-encoding")));
    const ch = hs.get("connection");
    const connHdr = ch === undefined ? undefined : ch[1];
    const reqConn = this.req.headers.connection;
    if ((reqConn !== undefined && String(reqConn).toLowerCase() === "close") || (this._http10 && (reqConn === undefined || String(reqConn).toLowerCase() !== "keep-alive")) || this._server._closing) this._keepAlive = false;
    if (connHdr !== undefined && /close/i.test(String(connHdr))) this._keepAlive = false;
    let extra = "";
    if (this.sendDate && !hs.has("date")) extra += "Date: " + httpDate() + "\r\n";
    if (connHdr === undefined) extra += this._keepAlive ? "Connection: keep-alive\r\n" : "Connection: close\r\n";
    if (this._chunked && !hasTE) extra += "Transfer-Encoding: chunked\r\n";
    const text = this.statusMessage || STATUS_CODES[code] || "unknown";
    return "HTTP/1.1 " + code + " " + text + "\r\n" + this._headerLines(extra) + "\r\n";
  }
  _sendHead() {
    if (this._headerSent) return;
    this._writeRaw(this._headText());
  }
  end(chunk, enc, cb) {
    if (typeof chunk === "function") { cb = chunk; chunk = null; enc = null; }
    else if (typeof enc === "function") { cb = enc; enc = null; }
    const lazy = this._lw === 1;
    const s = lazy ? null : this._writableState;
    const sock = this.socket;
    if (this._headerSent || (!lazy && (s.ending || s.writing || s.corked || s.destroyed || s.queue.length !== 0)) || sock === null || sock.destroyed || typeof sock._writeNow !== "function") return super.end(chunk, enc, cb);
    let snap = this._hsnap;
    if (snap !== null && snap[1] !== 0) { this._mat(); snap = null; }
    const hs = this._headers;
    const isStr = typeof chunk === "string";
    const fcode = this.statusCode;
    if (!this._noBody && fcode >= 200 && fcode !== 204 && fcode !== 304 && this.sendDate && (chunk == null || (isStr ? !enc || enc === "utf8" || enc === "utf-8" : chunk instanceof Uint8Array)) && (hs === EMPTY_MAP || !(hs.has("content-length") || hs.has("transfer-encoding") || hs.has("connection") || hs.has("date")))) {
      const len = chunk == null ? 0 : isStr ? utf8LenOp(chunk) : chunk.length;
      const reqConn = this.req.headers.connection;
      let ka = this._keepAlive;
      if ((reqConn !== undefined && String(reqConn).toLowerCase() === "close") || (this._http10 && (reqConn === undefined || String(reqConn).toLowerCase() !== "keep-alive")) || this._server._closing) ka = false;
      this._keepAlive = ka;
      this._headerSent = true;
      this._fastLen = len;
      const lines = snap !== null ? snap[0] : hs === EMPTY_MAP ? "" : this._headerLines("");
      const head = "HTTP/1.1 " + fcode + " " + (this.statusMessage || STATUS_CODES[fcode] || "unknown") + "\r\n" + lines + "Content-Length: " + len + "\r\nDate: " + httpDate() + (ka ? "\r\nConnection: keep-alive\r\n\r\n" : "\r\nConnection: close\r\n\r\n");
      if (len === 0) sockWrite(sock, head);
      else if (isStr) sockWrite(sock, head + chunk);
      else if (len < 16384) sockWrite(sock, Buffer.concat([Buffer.from(head), chunk]));
      else { sockWrite(sock, head); sockWrite(sock, chunk); }
      if (lazy) this._lw = 2; else { s.ending = true; s.finalCalled = true; s.finished = true; }
      this.writable = false;
      this.finished = true;
      if (typeof cb === "function") this.once("finish", cb);
      this._afterFinish();
      process.nextTick(() => this.emit("finish"));
      return this;
    }
    if (snap !== null) this._mat();
    if ((chunk != null && (isStr ? enc && enc !== "utf8" && enc !== "utf-8" : !(chunk instanceof Uint8Array))) || this._headers.has("transfer-encoding")) return super.end(chunk, enc, cb);
    const code = this.statusCode;
    const bodyless = this._noBody || code === 204 || code === 304 || (code >= 100 && code < 200);
    if (!bodyless && !this._headers.has("content-length")) {
      if (code < 200) return super.end(chunk, enc, cb);
      this.setHeader("Content-Length", chunk == null ? 0 : isStr ? utf8LenOp(chunk) : chunk.length);
    }
    const head = this._headText();
    if (bodyless || chunk == null || chunk.length === 0) sockWrite(sock, head);
    else if (isStr) sockWrite(sock, head + chunk);
    else if (chunk.length < 16384) sockWrite(sock, Buffer.concat([Buffer.from(head), chunk]));
    else { sockWrite(sock, head); sockWrite(sock, chunk); }
    if (lazy) this._lw = 2; else { s.ending = true; s.finalCalled = true; s.finished = true; }
    this.writable = false;
    this.finished = true;
    if (typeof cb === "function") this.once("finish", cb);
    this._afterFinish();
    process.nextTick(() => this.emit("finish"));
    return this;
  }
  _afterFinish() {
    const rq = this.req;
    if (rq._deferEnd) rq._dumpDeferred();
    const f = this._done;
    if (f !== undefined) { this._done = undefined; f(this._keepAlive); }
  }
}

const eeInit = EventEmitter.init;
const IM_PROTO = IncomingMessage.prototype;
const SR_PROTO = ServerResponse.prototype;
function newIncoming(sock) {
  if (EventEmitter.init !== eeInit) return new IncomingMessage(sock);
  return {
    __proto__: IM_PROTO, _events: { __proto__: null }, _eventsCount: 0, _maxListeners: undefined, readable: true,
    socket: sock, httpVersion: "1.1", httpVersionMajor: 1, httpVersionMinor: 1, complete: false, headers: {}, rawHeaders: [],
    url: "", method: null, _deferEnd: false, _bodied: false, _rsDone: false, _deadEnd: false,
  };
}
function newServerResponse(req, server) {
  if (EventEmitter.init !== eeInit) return new ServerResponse(req, server);
  return {
    __proto__: SR_PROTO, _events: { __proto__: null }, _eventsCount: 0, _maxListeners: undefined, writable: true,
    _lw: 1, _headers: EMPTY_MAP, _fastLen: -1, _headerSent: false, _chunked: false, finished: false, socket: req.socket,
    _ended: false, sendDate: true, useChunkedEncodingByDefault: true, req, _server: server, statusCode: 200, statusMessage: undefined,
    _noBody: req.method === "HEAD", _http10: req.httpVersionMinor === 0 && req.httpVersionMajor === 1, _keepAlive: true,
  };
}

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

class Server extends net.Server {
  constructor(options, listener) {
    if (typeof options === "function") { listener = options; options = {}; }
    super({ allowHalfOpen: true });
    this._http = options || {};
    this.timeout = 0; this.keepAliveTimeout = 5000; this.headersTimeout = 60000; this.requestTimeout = 300000; this.maxHeadersCount = null;
    if (listener) this.on("request", listener);
    this.on("connection", (s) => this._onConnection(s));
  }
  setTimeout(ms, cb) { this.timeout = ms; if (cb) this.on("timeout", cb); return this; }
  closeAllConnections() { for (const s of this._conns) s.destroy(); }
  closeIdleConnections() { for (const s of this._conns) if (s._idle) s.destroy(); }
  close(cb) { this._closing = true; this.closeIdleConnections(); return super.close(cb); }
  _onConnection(sock) {
    const server = this;
    let req = null, res = null;
    const queue = [];
    let busy = false;
    sock._idle = true;
    const next = () => {
      if (busy || !queue.length) return;
      busy = true;
      sock._idle = false;
      const pair = queue.shift();
      const rq = pair[0], rs = pair[1];
      rs._done = (keep) => {
        busy = false;
        if (!keep) { sock.end(); return; }
        sock._idle = queue.length === 0;
        if (server._closing && sock._idle) sock.destroy();
        next();
      };
      rs._onClose = () => { if (busy && !rs.finished) { busy = false; } };
      const expect = rq.headers.expect;
      if (expect !== undefined && /100-continue/i.test(expect) && server.listenerCount("checkContinue")) server.emit("checkContinue", rq, rs);
      else {
        const evs = server._events;
        const l = evs === undefined ? undefined : evs.request;
        if (typeof l === "function") l.call(server, rq, rs); else server.emit("request", rq, rs);
      }
    };
    const parser = new Parser("request", {
      onHead(info) {
        req = newIncoming(sock);
        req.httpVersionMajor = info.major; req.httpVersionMinor = info.minor; req.httpVersion = info.major + "." + info.minor;
        req.method = info.method; req.url = info.url;
        req._setHeaders(info.headers, info.lower);
        if (info.upgrade) return false;
        res = newServerResponse(req, server);
        req.res = res;
        queue.push([req, res]);
        next();
        return false;
      },
      onBody(chunk) { req._bodied = true; if (!req.push(chunk)) { sock._rawPaused = true; req._resume = () => sock._rawResume(); } },
      onEnd() {
        req.complete = true;
        if (req._bodied || req._rsDone || hasEndListeners(req)) { req.push(null); return; }
        req._deferEnd = true;
        const rs = req.res;
        if (rs !== undefined && rs.finished) req._dumpDeferred();
      },
      onUpgrade(rest) {
        if (server.listenerCount("upgrade")) { sock._raw = null; sock.removeAllListeners("data"); server.emit("upgrade", req, sock, rest); }
        else sock.destroy();
      },
      onError(e) {
        if (server.listenerCount("clientError")) server.emit("clientError", e, sock);
        else if (!sock.destroyed) { sock.end("HTTP/1.1 400 Bad Request\r\nConnection: close\r\n\r\n"); sock.destroy(); }
      },
    });
    sock.on("end", () => { if (!busy) sock.end(); });
    sock.on("error", () => {});
    sock.on("close", () => { if (req && !req.complete) { req.aborted = true; req.destroy(); } if (res && !res.finished) { if (res._onClose) res._onClose(); res.emit("close"); } });
    if (server.timeout) sock.setTimeout(server.timeout, () => { if (!server.emit("timeout", sock)) sock.destroy(); });
    else sock.setTimeout(server.keepAliveTimeout + 60000, () => { if (sock._idle) sock.destroy(); });
    if (typeof sock._setRaw === "function") sock._setRaw((d) => parser.feed(d));
    else sock.on("data", (d) => parser.feed(d));
  }
}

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
