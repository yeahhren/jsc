"use strict";
const net = require("node:net");
const dgram = require("node:dgram");
const dnsm = require("node:dns");

function wrapSocket(socket, handlers, data) {
  const s = {
    data, readyState: "open", remoteAddress: socket.remoteAddress, localPort: socket.localPort,
    write(d, off, len) { const b = typeof d === "string" ? Buffer.from(d) : Buffer.from(d.buffer ? d.buffer : d, d.byteOffset || 0, d.byteLength); return socket.write(off !== undefined ? b.subarray(off, off + len) : b) ? b.length : 0; },
    end(d) { socket.end(d); }, flush() {}, terminate() { socket.destroy(); }, shutdown() { socket.end(); },
    ref() {}, unref() {}, setKeepAlive() {}, setNoDelay(v) { socket.setNoDelay(v); }, timeout(s) { socket.setTimeout(s * 1000); },
    reload(h) { Object.assign(handlers, h); },
  };
  socket.on("data", (d) => handlers.data && handlers.data(s, d));
  socket.on("end", () => handlers.end && handlers.end(s));
  socket.on("close", () => { s.readyState = "closed"; handlers.close && handlers.close(s); });
  socket.on("error", (e) => handlers.error && handlers.error(s, e));
  socket.on("drain", () => handlers.drain && handlers.drain(s));
  return s;
}

function connect(opts) {
  const h = opts.socket || {};
  return new Promise((resolve, reject) => {
    const sock = opts.tls ? require("node:tls").connect({ host: opts.hostname, port: opts.port, servername: opts.hostname }) : net.connect({ host: opts.hostname || "localhost", port: opts.port });
    const w = wrapSocket(sock, h, opts.data);
    sock.once(opts.tls ? "secureConnect" : "connect", () => { if (h.open) h.open(w); resolve(w); });
    sock.once("error", (e) => { if (h.connectError) h.connectError(w, e); reject(e); });
  });
}

function listen(opts) {
  const h = opts.socket || {};
  const srv = net.createServer((sock) => { const w = wrapSocket(sock, h, opts.data); if (h.open) h.open(w); });
  srv.listen(opts.port || 0, opts.hostname || "0.0.0.0");
  const addr = srv.address();
  return { port: addr.port, hostname: opts.hostname || "0.0.0.0", stop() { srv.close(); }, ref() {}, unref() {}, reload() {}, data: opts.data };
}

async function udpSocket(opts = {}) {
  const sock = dgram.createSocket("udp4");
  const h = opts.socket || {};
  sock.on("message", (msg, rinfo) => h.data && h.data(wrapped, msg, rinfo.port, rinfo.address));
  await new Promise((r) => sock.bind(opts.port || 0, opts.hostname || "0.0.0.0", r));
  const wrapped = {
    port: sock.address().port, hostname: opts.hostname || "0.0.0.0",
    send(data, port, host) { sock.send(data, port, host); return true; }, close() { sock.close(); }, ref() {}, unref() {},
  };
  return wrapped;
}

const dns = { lookup: (host, o) => dnsm.promises.lookup(host, { all: true, ...(o || {}) }), prefetch() {}, getCacheStats: () => ({ cacheHitsCompleted: 0, cacheHitsInflight: 0, cacheMisses: 0, size: 0, errors: 0, totalCount: 0 }) };

module.exports = { connect, listen, udpSocket, dns };
