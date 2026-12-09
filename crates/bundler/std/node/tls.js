"use strict";
const H = __host;
const net = require("node:net");
const tlsConnectOp = H.opAsync("net.tlsConnect");
const tlsServerOp = H.opAsync("net.tlsServer");

function pemText(v) {
  if (v === undefined || v === null) return "";
  if (Array.isArray(v)) return v.map(pemText).join("\n");
  return typeof v === "string" ? v : Buffer.from(v).toString();
}

class TLSSocket extends net.Socket {
  constructor(socket, options = {}) {
    super({ ...options, _blocking: true });
    this.encrypted = true;
    this.authorized = false;
    this.authorizationError = null;
    this.alpnProtocol = false;
    this.servername = options.servername;
    this._tlsOptions = options;
    this._protocol = null;
  }
  connect(...args) {
    const [opts, cb] = [typeof args[0] === "object" ? args[0] : { port: args[0], host: args[1] }, typeof args[args.length - 1] === "function" ? args[args.length - 1] : null];
    if (cb) this.once("secureConnect", cb);
    this.connecting = true;
    const host = opts.host || "localhost";
    tlsConnectOp(host, opts.port, opts.servername || (net.isIP(host) ? "" : host), opts.rejectUnauthorized !== false, pemText(opts.ca), opts.ALPNProtocols || []).then(([h, local, peer, proto, alpn]) => {
      this.connecting = false;
      if (this.destroyed) { H.op("net.close")(h); return; }
      this._attach(h, local, peer);
      this._protocol = proto;
      this.alpnProtocol = alpn || false;
      this.authorized = opts.rejectUnauthorized !== false;
      this.emit("connect");
      this.emit("secureConnect");
      this.emit("ready");
      if (this._pendingRead) { this._pendingRead = false; this._read(); }
    }, (e) => { this.connecting = false; e.host = host; e.port = opts.port; this.destroy(e); });
    return this;
  }
  getProtocol() { return this._protocol; }
  getPeerCertificate() { return {}; }
  getCipher() { return { name: "TLS_AES_128_GCM_SHA256", standardName: "TLS_AES_128_GCM_SHA256", version: this._protocol || "TLSv1.3" }; }
  getSession() { return undefined; }
  isSessionReused() { return false; }
  setServername(n) { this.servername = n; }
  setMaxSendFragment() { return true; }
  renegotiate(o, cb) { if (cb) process.nextTick(cb); return true; }
}

function connect(...args) {
  let opts = typeof args[0] === "object" && args[0] !== null ? { ...args[0] } : { port: args[0], host: typeof args[1] === "string" ? args[1] : undefined, ...(typeof args[1] === "object" ? args[1] : {}) };
  const cb = typeof args[args.length - 1] === "function" ? args[args.length - 1] : null;
  const s = new TLSSocket(null, opts);
  return s.connect(opts, cb);
}

class Server extends net.Server {
  constructor(options, listener) {
    if (typeof options === "function") { listener = options; options = {}; }
    super({ allowHalfOpen: false }, undefined);
    this._tls = options || {};
    if (listener) this.on("secureConnection", listener);
  }
  setSecureContext(o) { Object.assign(this._tls, o); }
  _acceptLoop() {
    const h = this._h;
    const op = H.opAsync("net.accept");
    const next = () => {
      op(h).then((r) => {
        if (r === undefined || this._h !== h) return;
        next();
        tlsServerOp(r[0], pemText(this._tls.cert), pemText(this._tls.key), this._tls.ALPNProtocols || []).then(([sid, alpn]) => {
          const s = new TLSSocket(null, { _handle: sid, _peer: r[1], _local: r[2] });
          s.alpnProtocol = alpn || false;
          s.authorized = false;
          this._conns.add(s);
          s.once("close", () => { this._conns.delete(s); this._maybeClosed(); });
          this.emit("connection", s);
          this.emit("secureConnection", s);
        }, (e) => { H.op("net.close")(r[0]); this.emit("tlsClientError", e); });
      }, (e) => { if (this._h === h) this.emit("error", e); });
    };
    next();
  }
}

function createServer(options, listener) { return new Server(options, listener); }

module.exports = {
  TLSSocket, Server, createServer, connect, createSecureContext: (o) => ({ context: o || {} }), rootCertificates: [], getCiphers: () => ["tls_aes_128_gcm_sha256", "tls_aes_256_gcm_sha384", "tls_chacha20_poly1305_sha256"],
  checkServerIdentity: () => undefined, DEFAULT_MIN_VERSION: "TLSv1.2", DEFAULT_MAX_VERSION: "TLSv1.3", DEFAULT_ECDH_CURVE: "auto", CLIENT_RENEG_LIMIT: 3, CLIENT_RENEG_WINDOW: 600,
};
