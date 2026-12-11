"use strict";
const H = __host;
const { Duplex } = require("node:stream");
require("node:buffer");
const EventEmitter = require("node:events");

const READ_SIZE = 65536;
const WRITE_SIZE = 262144;
const IO_READ = 1, IO_WRITE = 2, IO_EOF = 4, IO_FAIL = 8, IO_DONE = 32;
const ioWatch = H.watch, ioInterest = H.interest, ioUnwatch = H.unwatch, ioRef = H.watchRef, ioRx = H.watchRx, outFlush = H.outFlush, ioDefer = H.ioDefer, sockWrite = H.sockWrite, httpMode = H.httpMode;
const tick1 = H.tick1;

const op = {
  connect: H.opAsync("net.connect"),
  listen: H.op("net.listen"),
  accept: H.opAsync("net.accept"),
  read: H.opAsync("net.read"),
  write: H.opAsync("net.write"),
  tryAccept: H.op("net.tryAccept"),
  shutdown: H.op("net.shutdown"),
  close: H.op("net.close"),
  noDelay: H.op("net.setNoDelay"),
};

function isIPv4(s) { return typeof s === "string" && /^(25[0-5]|2[0-4]\d|1?\d?\d)(\.(25[0-5]|2[0-4]\d|1?\d?\d)){3}$/.test(s); }
function isIPv6(s) {
  if (typeof s !== "string" || !s.includes(":")) return false;
  try { return new URL("http://[" + s.replace(/%.*$/, "") + "]/").hostname.length > 0; } catch { return false; }
}
function isIP(s) { return isIPv4(s) ? 4 : isIPv6(s) ? 6 : 0; }

function normalizeArgs(args) {
  let a = args[0];
  let cb = typeof args[args.length - 1] === "function" ? args[args.length - 1] : null;
  let opts;
  if (a !== null && typeof a === "object") opts = { ...a };
  else if (typeof a === "string" && isNaN(Number(a))) opts = { path: a };
  else {
    opts = { port: Number(a) };
    if (typeof args[1] === "string") opts.host = args[1];
  }
  return [opts, cb];
}

function emitSockClose(s, hadError) { s.emit("close", hadError); }
function onReadableStreamEnd() {
  if (this.allowHalfOpen) return;
  this.write = writeAfterFIN;
  if (!this.writableEnded) process.nextTick(endAfterFIN, this);
}
function endAfterFIN(s) { if (!s.writableEnded) s.end(); }
function writeAfterFIN(chunk, encoding, cb) {
  if (!this.writableEnded) return Duplex.prototype.write.call(this, chunk, encoding, cb);
  if (typeof encoding === "function") cb = encoding;
  const er = Object.assign(new Error("This socket has been ended by the other party"), { code: "EPIPE" });
  if (typeof cb === "function") process.nextTick(cb, er);
  this.destroy(er);
  return false;
}

class Socket extends Duplex {
  constructor(options = {}) {
    super(options._handle !== undefined ? { allowHalfOpen: true, autoDestroy: true, emitClose: false } : { ...options, allowHalfOpen: true, autoDestroy: true, emitClose: false });
    this._h = null;
    this._raw = null;
    this._rawPaused = false;
    this._blocking = options._blocking === true;
    this._reading = false;
    this._pendingConnect = false;
    this.connecting = false;
    this._bytesRead = 0;
    this._bytesWritten = 0;
    this.remoteAddress = undefined; this.remotePort = undefined; this.remoteFamily = undefined;
    this.localAddress = undefined; this.localPort = undefined; this.localFamily = undefined;
    this._timeout = 0; this._timer = null; this._last = 0;
    this._wk = -1; this._io = 0; this._wb = null; this._wo = 0; this._wcb = null; this._http = null; this._onFlushed = null; this._due = 0;
    this.allowHalfOpen = !!options.allowHalfOpen;
    this.on("end", onReadableStreamEnd);
    if (options._handle !== undefined) this._attach(options._handle, options._local, options._peer);
  }
  _attach(h, local, peer) {
    this._h = h;
    if (!this._blocking) {
      this._wk = ioWatch(h, (f, a) => this._onIo(f, a), true);
      if (this._refed === false) ioRef(this._wk, false);
    }
    if (local) { this.localAddress = local[0]; this.localPort = local[1]; this.localFamily = local[2]; }
    if (peer) { this.remoteAddress = peer[0]; this.remotePort = peer[1]; this.remoteFamily = peer[2]; }
  }
  get bytesRead() { return this._wk >= 0 ? this._bytesRead + ioRx(this._wk) : this._bytesRead; }
  get bytesWritten() { return this._bytesWritten; }
  get readyState() { return this.connecting ? "opening" : this.readable && this.writable ? "open" : this.readable ? "readOnly" : this.writable ? "writeOnly" : "closed"; }
  get pending() { return this._h === null; }
  connect(...args) {
    const [opts, cb] = normalizeArgs(args);
    if (cb) this.once("connect", cb);
    if (opts.path) { process.nextTick(() => this.destroy(Object.assign(new Error("connect ENOENT " + opts.path), { code: "ENOENT", syscall: "connect", address: opts.path }))); return this; }
    this.connecting = true;
    const host = opts.host || "localhost";
    const port = typeof opts.port === "string" && opts.port !== "" ? Number(opts.port) : opts.port;
    if (!(port >= 0 && port < 65536)) throw Object.assign(new RangeError('Port should be >= 0 and < 65536. Received ' + port + "."), { code: "ERR_SOCKET_BAD_PORT" });
    op.connect(host, port, opts.timeout || 0).then(([h, local, peer]) => {
      this.connecting = false;
      if (this.destroyed) { op.close(h); return; }
      this._attach(h, local, peer);
      this.emit("connect");
      this.emit("ready");
      if (this._pendingRead) { this._pendingRead = false; this._read(); }
    }, (e) => {
      this.connecting = false;
      e.address = host; e.port = port;
      this.destroy(e);
    });
    return this;
  }
  _read() {
    if (this._h === null) { this._pendingRead = true; return; }
    if (this._reading) return;
    this._reading = true;
    if (this._blocking) this._readBlocking(); else this._setIo(this._io | IO_READ);
  }
  _setIo(m) {
    if (this._io === m || this._wk < 0) return;
    this._io = m;
    ioInterest(this._wk, m);
  }
  _stopRead() {
    this._reading = false;
    this._setIo(this._io & ~IO_READ);
  }
  _onIo(f, x) {
    if (f === IO_READ) {
      if (this.destroyed) { this._stopRead(); return; }
      this._touch();
      if (this._raw !== null) {
        const wk = this._wk;
        this._raw(x);
        if (this._wk !== wk || this._rawPaused) this._stopRead();
      } else if (!this.push(x)) this._stopRead();
    } else if (f === IO_WRITE) this._flushPending();
    else if (f === IO_EOF) { this._stopRead(); this.push(null); }
    else if (f === IO_FAIL) { this._stopRead(); if (!this.destroyed) this.destroy(x); }
    else if (f === IO_DONE) { const w = this._outWait; if (w !== null) { this._outWait = null; w(); } }
  }
  _setRaw(fn) { this._raw = fn; this._rawPaused = false; this._read(); }
  _rawResume() { this._rawPaused = false; this._read(); }
  _rawPause() { this._rawPaused = true; this._stopRead(); }
  _setHttp(fn, ctx) {
    if (this._wk < 0 || this._blocking || this.constructor !== Socket) return false;
    this._http = fn;
    httpMode(this._wk, true, fn, ctx);
    this._rawPaused = false;
    this._read();
    return true;
  }
  _httpOff() {
    if (this._http === null) return;
    this._http = null;
    if (this._wk >= 0) httpMode(this._wk, false);
  }
  _whenFlushed(fn) {
    if (this._wb === null && this.writableLength === 0) fn();
    else this._onFlushed = fn;
  }
  _writeNow(x) {
    const s = this._writableState;
    if (this._wk < 0 || s.writing || s.corked || s.ending || s.destroyed || s.queue.length !== 0) return false;
    let n;
    try { n = sockWrite(this._wk, x); } catch { return false; }
    this._touch();
    if (typeof x === "string") {
      if (n < 0) { this._bytesWritten += -n - 1; return true; }
      this._bytesWritten += n;
      super.write(Buffer.from(x).subarray(n));
      return true;
    }
    this._bytesWritten += n;
    if (n < x.length) super.write(x.subarray(n));
    return true;
  }
  write(chunk, encoding, cb) {
    if (encoding === undefined && cb === undefined) {
      if (typeof chunk === "string" ? this._writeNow(chunk) : chunk instanceof Uint8Array && this._writeNow(chunk)) return true;
    }
    return super.write(chunk, encoding, cb);
  }
  _readBlocking() {
    const h = this._h;
    const rp = this._rp = op.read(h, READ_SIZE);
    if (this._refed === false) H.setRef(rp, false);
    rp.then((chunk) => {
      this._reading = false;
      if (this.destroyed) return;
      this._touch();
      if (chunk.length === 0) { this.push(null); return; }
      this._bytesRead += chunk.length;
      const b = Buffer.from(chunk.buffer, chunk.byteOffset, chunk.length);
      if (this._raw !== null) {
        this._raw(b);
        if (!this._rawPaused && !this.destroyed) this._read();
        return;
      }
      if (this.push(b)) this._read();
    }, (e) => {
      this._reading = false;
      if (this.destroyed) return;
      this.destroy(e);
    });
  }
  _write(chunk, encoding, cb) {
    if (this._h === null) { this.once("connect", () => this._write(chunk, encoding, cb)); return; }
    const b = typeof chunk === "string" ? Buffer.from(chunk, encoding) : chunk;
    this._touch();
    if (this._blocking) {
      this._bytesWritten += b.length;
      op.write(this._h, b).then(() => cb(), (e) => cb(e));
      return;
    }
    this._send(this._wk, b, cb);
  }
  _send(h, b, cb) {
    const len = b.length;
    let off = 0;
    while (off < len) {
      const want = Math.min(len - off, WRITE_SIZE);
      let n;
      try { n = sockWrite(h, off === 0 && want === len ? b : b.subarray(off, off + want)); } catch (e) { cb(e); return; }
      this._bytesWritten += n;
      off += n;
      if (n < want) break;
    }
    if (off >= len) { cb(); return; }
    this._wb = b; this._wo = off; this._wcb = cb;
    this._setIo(this._io | IO_WRITE);
  }
  _flushPending() {
    const b = this._wb;
    if (b === null) { this._setIo(this._io & ~IO_WRITE); const f = this._outWait; if (f !== null) { this._outWait = null; f(); } return; }
    const h = this._wk, len = b.length;
    let off = this._wo;
    while (off < len) {
      const want = Math.min(len - off, WRITE_SIZE);
      let n;
      try { n = sockWrite(h, b.subarray(off, off + want)); } catch (e) { const cb = this._wcb; this._wb = null; this._wcb = null; this._setIo(this._io & ~IO_WRITE); cb(e); return; }
      this._bytesWritten += n;
      off += n;
      if (n < want) break;
    }
    this._wo = off;
    if (off < len) return;
    const cb = this._wcb;
    this._wb = null; this._wcb = null;
    this._setIo(this._io & ~IO_WRITE);
    cb();
    if (this._onFlushed !== null && this._wb === null && this.writableLength === 0) { const f = this._onFlushed; this._onFlushed = null; f(); }
  }
  _final(cb) {
    if (this._h !== null) { this._afterOut(() => { if (this._h !== null) try { op.shutdown(this._h); } catch {} cb(); }); return; }
    this.once("connect", () => { try { op.shutdown(this._h); } catch {} cb(); });
  }
  _afterOut(fn) {
    const k = this._wk;
    if (k < 0) { fn(); return; }
    this._outWait = fn;
    if (outFlush(k) !== 0) this._setIo(this._io | IO_WRITE);
    else if (!ioDefer(k)) { this._outWait = null; fn(); }
  }
  cork() {
    if (this._wk >= 0) outFlush(this._wk);
    super.cork();
  }
  uncork() {
    super.uncork();
    if (this._wk >= 0 && this._writableState.corked === 0) outFlush(this._wk);
  }
  _destroy(err, cb) {
    if (this._timer) { clearTimeout(this._timer); this._timer = null; }
    if (this._wk >= 0) { this._bytesRead += ioUnwatch(this._wk); this._wk = -1; this._io = 0; }
    this._reading = false;
    if (this._wcb !== null) { const w = this._wcb; this._wb = null; this._wcb = null; tick1(w, Object.assign(new Error("Cannot call write after a stream was destroyed"), { code: "ERR_STREAM_DESTROYED" })); }
    if (this._h !== null) { const h = this._h; this._h = null; try { op.close(h); } catch {} }
    cb(err);
    setImmediate(emitSockClose, this, !!err);
  }
  _touch() {
    if (this._timeout > 0) {
      this._last = Date.now();
      if (this._timer === null) this._arm(this._timeout);
    }
  }
  _arm(ms) {
    this._due = Date.now() + ms;
    this._timer = setTimeout(() => {
      this._timer = null;
      if (this._timeout <= 0) return;
      const left = this._last + this._timeout - Date.now();
      if (left > 0) { this._arm(left); return; }
      this.emit("timeout");
    }, ms);
  }
  setTimeout(ms, cb) {
    this._timeout = ms;
    if (cb) this.once("timeout", cb);
    if (ms > 0) {
      const now = this._last = Date.now();
      if (this._timer !== null && now + ms < this._due) { clearTimeout(this._timer); this._timer = null; }
      if (this._timer === null) this._arm(ms);
    } else if (this._timer !== null) { clearTimeout(this._timer); this._timer = null; }
    return this;
  }
  setNoDelay(v = true) { if (this._h !== null) op.noDelay(this._h, !!v); return this; }
  setKeepAlive() { return this; }
  setEncoding(e) { return super.setEncoding(e); }
  address() { return this.localAddress ? { address: this.localAddress, family: this.localFamily, port: this.localPort } : {}; }
  ref() { this._refed = true; if (this._rp) H.setRef(this._rp, true); if (this._wk >= 0) ioRef(this._wk, true); return this; }
  unref() { this._refed = false; if (this._rp) H.setRef(this._rp, false); if (this._wk >= 0) ioRef(this._wk, false); return this; }
  resetAndDestroy() { return this.destroy(); }
}

class Server extends EventEmitter {
  constructor(options, listener) {
    super();
    if (typeof options === "function") { listener = options; options = {}; }
    this._opts = options || {};
    this._h = null;
    this._addr = null;
    this.listening = false;
    this._conns = new Set();
    this._wk = -1;
    this.maxConnections = undefined;
    if (listener) this.on("connection", listener);
  }
  listen(...args) {
    const [opts, cb] = normalizeArgs(args);
    if (cb) this.once("listening", cb);
    let r;
    try { r = op.listen(opts.host || "", opts.port === undefined ? 0 : Number(opts.port)); }
    catch (e) { process.nextTick(() => this.emit("error", e)); return this; }
    this._h = r[0];
    this._addr = r[1];
    this.listening = true;
    process.nextTick(() => { this.emit("listening"); this._acceptLoop(); });
    return this;
  }
  _acceptLoop() {
    const h = this._h;
    if (h === null) return;
    this._onAccept(h);
    if (this._h !== h) return;
    const k = this._wk = ioWatch(h, () => this._onAccept(h));
    if (this._refed === false) ioRef(k, false);
    ioInterest(k, IO_READ);
  }
  _onAccept(h) {
    for (let i = 0; i < 256; i++) {
      let r;
      try { r = op.tryAccept(h); } catch (e) { if (this._h === h) this.emit("error", e); return; }
      if (r === undefined) return;
      const s = new Socket({ _handle: r[0], _peer: r[1], _local: r[2], allowHalfOpen: !!this._opts.allowHalfOpen });
      this._conns.add(s);
      s.once("close", () => { this._conns.delete(s); this._maybeClosed(); });
      this.emit("connection", s);
      if (this._h !== h) return;
    }
  }
  address() { return this._addr ? { address: this._addr[0], family: this._addr[2], port: this._addr[1] } : null; }
  get connections() { return this._conns.size; }
  getConnections(cb) { process.nextTick(cb, null, this._conns.size); return this; }
  close(cb) {
    if (cb) this.once("close", cb);
    if (this._wk >= 0) { ioUnwatch(this._wk); this._wk = -1; }
    if (this._h !== null) { const h = this._h; this._h = null; this.listening = false; try { op.close(h); } catch {} }
    this._closing = true;
    this._maybeClosed();
    return this;
  }
  _maybeClosed() {
    if (this._closing && this._conns.size === 0 && !this._emittedClose) { this._emittedClose = true; process.nextTick(() => this.emit("close")); }
  }
  ref() { this._refed = true; if (this._wk >= 0) ioRef(this._wk, true); return this; }
  unref() { this._refed = false; if (this._wk >= 0) ioRef(this._wk, false); return this; }
  [Symbol.asyncDispose]() { return new Promise((res) => this.close(() => res())); }
}

function createServer(options, listener) { return new Server(options, listener); }
function connect(...args) {
  const [opts, cb] = normalizeArgs(args);
  const s = new Socket(opts);
  return s.connect(opts, cb);
}

class BlockList {
  #rules = [];
  addAddress(a) { this.#rules.push(["a", a]); }
  addRange(a, b) { this.#rules.push(["r", a, b]); }
  addSubnet(n, p) { this.#rules.push(["s", n, p]); }
  check(a) { return this.#rules.some((r) => (r[0] === "a" ? r[1] === a : false)); }
  get rules() { return this.#rules.map((r) => r.join(":")); }
}

Socket.prototype._outWait = null;

class SocketAddress {
  constructor({ address = "127.0.0.1", family = "ipv4", port = 0, flowlabel = 0 } = {}) { this.address = address; this.family = family; this.port = port; this.flowlabel = flowlabel; }
}

module.exports = {
  Socket, Server, Stream: Socket, createServer, connect, createConnection: connect, isIP, isIPv4, isIPv6, BlockList, SocketAddress,
  getDefaultAutoSelectFamily: () => true, setDefaultAutoSelectFamily() {}, getDefaultAutoSelectFamilyAttemptTimeout: () => 250, setDefaultAutoSelectFamilyAttemptTimeout() {},
};
