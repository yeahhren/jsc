"use strict";
const H = __host;
const EventEmitter = require("node:events");
const bind = H.op("net.udpBind");
const send = H.opAsync("net.udpSend");
const recv = H.opAsync("net.udpRecv");
const close = H.op("net.udpClose");

class Socket extends EventEmitter {
  constructor(type, listener) {
    super();
    this.type = typeof type === "object" ? type.type : type;
    this._h = null; this._addr = null; this._closed = false;
    if (listener) this.on("message", listener);
  }
  bind(port, address, cb) {
    if (typeof port === "object") { cb = address; address = port.address; port = port.port; }
    if (typeof address === "function") { cb = address; address = undefined; }
    const [h, a] = bind(address || (this.type === "udp6" ? "::" : "0.0.0.0"), port || 0);
    this._h = h; this._addr = a;
    if (cb) this.once("listening", cb);
    process.nextTick(() => { this.emit("listening"); this._loop(); });
    return this;
  }
  _loop() {
    if (this._closed || this._h === null) return;
    recv(this._h).then(([data, from]) => {
      this.emit("message", Buffer.from(data), { address: from[0], family: from[2], port: from[1], size: data.length });
      this._loop();
    }, (e) => { if (!this._closed) this.emit("error", e); });
  }
  send(msg, ...args) {
    let cb = typeof args[args.length - 1] === "function" ? args.pop() : null;
    let offset, length, port, address;
    if (typeof args[0] === "number" && typeof args[1] === "number") [offset, length, port, address] = args; else [port, address] = args;
    let buf = Array.isArray(msg) ? Buffer.concat(msg.map((m) => Buffer.from(m))) : Buffer.from(msg);
    if (offset !== undefined) buf = buf.subarray(offset, offset + length);
    if (this._h === null) this.bind(0);
    send(this._h, buf, address || "127.0.0.1", port).then((n) => cb && cb(null, n), (e) => (cb ? cb(e) : this.emit("error", e)));
  }
  address() { return { address: this._addr[0], family: this._addr[2], port: this._addr[1] }; }
  close(cb) { this._closed = true; if (this._h !== null) close(this._h); if (cb) this.once("close", cb); process.nextTick(() => this.emit("close")); return this; }
  ref() { return this; } unref() { return this; }
  setBroadcast() {} setTTL() {} setMulticastTTL() {} setMulticastLoopback() {} addMembership() {} dropMembership() {} setRecvBufferSize() {} setSendBufferSize() {}
}

module.exports = { Socket, createSocket: (t, l) => new Socket(t, l) };
