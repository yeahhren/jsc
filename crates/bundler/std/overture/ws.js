"use strict";
const crypto = require("node:crypto");
const { EventTarget, Event } = require("overture:web");

const GUID = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";
const acceptKey = (key) => crypto.createHash("sha1").update(key + GUID).digest("base64");

class WSConn {
  constructor(socket, opts) {
    this.socket = socket;
    this.isClient = !!opts.isClient;
    this.h = opts;
    this.buf = Buffer.alloc(0);
    this.frag = null;
    this.fragBinary = false;
    this.closed = false;
    this.closeSent = false;
    socket.on("data", (d) => this._feed(d));
    socket.on("close", () => this._onSocketClose());
    socket.on("error", () => {});
    if (opts.initial && opts.initial.length) setImmediate(() => this._feed(opts.initial));
  }
  _onSocketClose() {
    if (this.closed) return;
    this.closed = true;
    this.h.onClose(this._peerCode === undefined ? 1006 : this._peerCode, this._peerReason || "");
  }
  _feed(d) {
    this.buf = this.buf.length ? Buffer.concat([this.buf, d]) : d;
    for (;;) {
      const b = this.buf;
      if (b.length < 2) return;
      const fin = (b[0] & 0x80) !== 0, op = b[0] & 0x0f, masked = (b[1] & 0x80) !== 0;
      let len = b[1] & 0x7f, off = 2;
      if (len === 126) { if (b.length < 4) return; len = b.readUInt16BE(2); off = 4; }
      else if (len === 127) { if (b.length < 10) return; len = Number(b.readBigUInt64BE(2)); off = 10; }
      let mask = null;
      if (masked) { if (b.length < off + 4) return; mask = b.subarray(off, off + 4); off += 4; }
      if (b.length < off + len) return;
      let payload = Buffer.from(b.subarray(off, off + len));
      this.buf = b.subarray(off + len);
      if (mask) for (let i = 0; i < payload.length; i++) payload[i] ^= mask[i & 3];
      this._frame(fin, op, payload);
    }
  }
  _frame(fin, op, payload) {
    if (op === 0x8) {
      this._peerCode = payload.length >= 2 ? payload.readUInt16BE(0) : 1005;
      this._peerReason = payload.length > 2 ? payload.subarray(2).toString() : "";
      if (!this.closeSent) this._write(0x8, payload.length >= 2 ? payload.subarray(0, 2) : Buffer.alloc(0));
      this.closeSent = true;
      this.socket.end();
      return;
    }
    if (op === 0x9) { this._write(0xa, payload); if (this.h.onPing) this.h.onPing(payload); return; }
    if (op === 0xa) { if (this.h.onPong) this.h.onPong(payload); return; }
    if (op === 0x1 || op === 0x2) { this.frag = [payload]; this.fragBinary = op === 0x2; }
    else if (op === 0x0 && this.frag) this.frag.push(payload);
    else return;
    if (fin) {
      const all = Buffer.concat(this.frag);
      this.frag = null;
      this.h.onMessage(this.fragBinary ? all : all.toString("utf8"), this.fragBinary);
    }
  }
  _write(op, payload) {
    if (this.socket.destroyed || !this.socket.writable) return false;
    const n = payload.length;
    let head;
    const maskBit = this.isClient ? 0x80 : 0;
    if (n < 126) head = Buffer.from([0x80 | op, maskBit | n]);
    else if (n < 65536) { head = Buffer.alloc(4); head[0] = 0x80 | op; head[1] = maskBit | 126; head.writeUInt16BE(n, 2); }
    else { head = Buffer.alloc(10); head[0] = 0x80 | op; head[1] = maskBit | 127; head.writeBigUInt64BE(BigInt(n), 2); }
    if (this.isClient) {
      const mask = crypto.randomBytes(4);
      const body = Buffer.from(payload);
      for (let i = 0; i < n; i++) body[i] ^= mask[i & 3];
      return this.socket.write(Buffer.concat([head, mask, body]));
    }
    return this.socket.write(n ? Buffer.concat([head, payload]) : head);
  }
  send(data, binary) {
    const payload = typeof data === "string" ? Buffer.from(data) : Buffer.isBuffer(data) ? data : data instanceof ArrayBuffer ? Buffer.from(data) : Buffer.from(data.buffer, data.byteOffset, data.byteLength);
    return this._write(typeof data === "string" && !binary ? 0x1 : 0x2, payload);
  }
  ping(d) { this._write(0x9, d ? Buffer.from(d) : Buffer.alloc(0)); }
  pong(d) { this._write(0xa, d ? Buffer.from(d) : Buffer.alloc(0)); }
  close(code = 1000, reason = "") {
    if (this.closeSent) return;
    this.closeSent = true;
    const r = Buffer.from(String(reason));
    const p = Buffer.alloc(2 + r.length);
    p.writeUInt16BE(code, 0); r.copy(p, 2);
    this._write(0x8, p);
    setTimeout(() => { if (!this.socket.destroyed) this.socket.end(); }, 50);
  }
  terminate() { this.socket.destroy(); }
}

class MessageEvent extends Event {
  constructor(type, init = {}) { super(type, init); this.data = init.data; this.origin = init.origin || ""; this.lastEventId = ""; this.source = null; this.ports = []; }
}
class CloseEvent extends Event {
  constructor(type, init = {}) { super(type, init); this.code = init.code || 0; this.reason = init.reason || ""; this.wasClean = !!init.wasClean; }
}

class WebSocket extends EventTarget {
  constructor(url, protocols, options) {
    super();
    const u = new URL(String(url));
    if (u.protocol === "http:") u.protocol = "ws:"; else if (u.protocol === "https:") u.protocol = "wss:";
    if (u.protocol !== "ws:" && u.protocol !== "wss:") throw Object.assign(new SyntaxError("The URL's scheme must be either 'ws' or 'wss'. '" + u.protocol + "' is not allowed."), { name: "SyntaxError" });
    this.url = u.href;
    this.readyState = 0;
    this.protocol = "";
    this.extensions = "";
    this.binaryType = "blob";
    this.bufferedAmount = 0;
    this.onopen = this.onmessage = this.onclose = this.onerror = null;
    const protos = protocols === undefined ? [] : typeof protocols === "string" ? [protocols] : Array.isArray(protocols) ? protocols : (options = protocols, protocols.protocols ? [].concat(protocols.protocols) : []);
    options = options || (protocols && !Array.isArray(protocols) && typeof protocols === "object" ? protocols : {});
    const key = crypto.randomBytes(16).toString("base64");
    const lib = u.protocol === "wss:" ? require("node:https") : require("node:http");
    const headers = { Connection: "Upgrade", Upgrade: "websocket", "Sec-WebSocket-Key": key, "Sec-WebSocket-Version": "13", ...(options.headers || {}) };
    if (protos.length) headers["Sec-WebSocket-Protocol"] = protos.join(", ");
    const req = lib.request({ protocol: u.protocol === "wss:" ? "https:" : "http:", hostname: u.hostname.replace(/^\[|\]$/g, ""), port: u.port || undefined, path: u.pathname + u.search, headers, agent: false });
    req.on("upgrade", (res, socket, head) => {
      if (res.headers["sec-websocket-accept"] !== acceptKey(key)) { this._fail("Invalid Sec-WebSocket-Accept"); socket.destroy(); return; }
      this.protocol = res.headers["sec-websocket-protocol"] || "";
      this._conn = new WSConn(socket, {
        isClient: true, initial: head,
        onMessage: (data, isBin) => this._emit(new MessageEvent("message", { data: isBin ? (this.binaryType === "arraybuffer" ? data.buffer.slice(data.byteOffset, data.byteOffset + data.length) : this.binaryType === "nodebuffer" ? data : new (require("overture:blob").Blob)([data])) : data })),
        onClose: (code, reason) => { this.readyState = 3; this._emit(new CloseEvent("close", { code, reason, wasClean: code !== 1006 })); },
      });
      this.readyState = 1;
      this._emit(new Event("open"));
    });
    req.on("response", (res) => { this._fail("Expected 101 status code, got " + res.statusCode); res.resume(); });
    req.on("error", (e) => { this._fail(e.message); });
    req.end();
    this._req = req;
  }
  _emit(ev) {
    const h = this["on" + ev.type];
    if (typeof h === "function") { try { h.call(this, ev); } catch (e) { process.nextTick(() => { throw e; }); } }
    this.dispatchEvent(ev);
  }
  _fail(msg) {
    if (this.readyState === 3) return;
    this.readyState = 3;
    const err = new Event("error"); err.message = msg;
    this._emit(err);
    this._emit(new CloseEvent("close", { code: 1006, reason: "", wasClean: false }));
  }
  send(data) {
    if (this.readyState === 0) throw Object.assign(new Error("WebSocket is not open: readyState 0 (CONNECTING)"), { name: "InvalidStateError" });
    if (this.readyState !== 1) return;
    if (typeof Blob !== "undefined" && data instanceof Blob) { data.arrayBuffer().then((b) => this._conn.send(Buffer.from(b), true)); return; }
    this._conn.send(data, typeof data !== "string");
  }
  ping(d) { if (this._conn) this._conn.ping(d); }
  pong(d) { if (this._conn) this._conn.pong(d); }
  close(code = 1000, reason = "") {
    if (this.readyState >= 2) return;
    if (this.readyState === 0) { this.readyState = 3; if (this._req) this._req.destroy(); this._emit(new CloseEvent("close", { code: 1006 })); return; }
    this.readyState = 2;
    this._conn.close(code, reason);
  }
  terminate() { if (this._conn) this._conn.terminate(); }
  get [Symbol.toStringTag]() { return "WebSocket"; }
}
WebSocket.CONNECTING = 0; WebSocket.OPEN = 1; WebSocket.CLOSING = 2; WebSocket.CLOSED = 3;
WebSocket.prototype.CONNECTING = 0; WebSocket.prototype.OPEN = 1; WebSocket.prototype.CLOSING = 2; WebSocket.prototype.CLOSED = 3;

module.exports = { WSConn, WebSocket, MessageEvent, CloseEvent, acceptKey };
