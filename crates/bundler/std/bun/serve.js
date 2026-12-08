"use strict";
const http = require("node:http");
const https = require("node:https");
const { ReadableStream } = require("overture:streams");
const { WSConn, acceptKey } = require("overture:ws");

function compileRoute(pattern) {
  const keys = [];
  let re = "^";
  for (const seg of pattern.split("/").slice(1)) {
    if (seg === "*") { re += "/(.*)"; keys.push("*"); }
    else if (seg.startsWith(":")) { re += "/([^/]+)"; keys.push(seg.slice(1)); }
    else re += "/" + seg.replace(/[.+^${}()|[\]\\]/g, "\\$&");
  }
  if (pattern === "/") re = "^/";
  return { re: new RegExp(re + "/?$"), keys, wild: pattern.endsWith("/*") };
}

class ServerWebSocket {
  constructor(conn, data, server, remote) {
    this._c = conn; this.data = data; this._server = server; this.readyState = 1; this.binaryType = "nodebuffer";
    this.remoteAddress = remote || ""; this._topics = new Set();
  }
  send(d, compress) { return this.readyState === 1 ? (this._c.send(d, typeof d !== "string") ? 1 : 0) : 0; }
  sendText(d) { return this.send(String(d)); }
  sendBinary(d) { return this._c.send(d, true) ? 1 : 0; }
  close(code, reason) { this.readyState = 2; this._c.close(code, reason); }
  terminate() { this._c.terminate(); }
  ping(d) { this._c.ping(d); }
  pong(d) { this._c.pong(d); }
  subscribe(t) { this._topics.add(t); this._server._topics(t).add(this); }
  unsubscribe(t) { this._topics.delete(t); this._server._topics(t).delete(this); }
  isSubscribed(t) { return this._topics.has(t); }
  publish(t, d) { this._server.publish(t, d, this); }
  publishText(t, d) { this.publish(t, String(d)); }
  publishBinary(t, d) { this.publish(t, d); }
  cork(cb) { return cb(this); }
  getBufferedAmount() { return 0; }
}

function toRequest(req, base, https) {
  const host = req.headers.host || base;
  const url = (https ? "https://" : "http://") + host + req.url;
  const method = req.method;
  const headers = new Headers();
  for (let i = 0; i < req.rawHeaders.length; i += 2) headers.append(req.rawHeaders[i], req.rawHeaders[i + 1]);
  let body = null;
  if (method !== "GET" && method !== "HEAD") {
    const hasBody = req.headers["content-length"] !== "0" && (req.headers["content-length"] !== undefined || req.headers["transfer-encoding"] !== undefined);
    if (hasBody) {
      body = new ReadableStream({
        start(c) {
          req.on("data", (d) => { c.enqueue(new Uint8Array(d.buffer, d.byteOffset, d.length)); if (c.desiredSize <= 0) req.pause(); });
          req.on("end", () => { try { c.close(); } catch {} });
          req.on("error", (e) => { try { c.error(e); } catch {} });
        },
        pull() { req.resume(); },
        cancel() { req.destroy(); },
      }, { highWaterMark: 4 });
    }
  }
  const r = new Request(url, { method, headers, body, duplex: "half" });
  return r;
}

async function sendResponse(res, response, method) {
  if (!(response instanceof Response)) {
    if (response === undefined || response === null) { res.statusCode = 204; res.end(); return; }
    response = new Response(String(response));
  }
  res.statusCode = response.status;
  if (response.statusText) res.statusMessage = response.statusText;
  const cookies = response.headers.getSetCookie();
  for (const [k, v] of response.headers) if (k !== "set-cookie") res.setHeader(k, v);
  if (cookies.length) res.setHeader("set-cookie", cookies);
  if (method === "HEAD" || response.status === 204 || response.status === 304 || response._none) {
    if (response._none && !res.hasHeader("content-length") && response.status !== 204 && response.status !== 304) res.setHeader("content-length", "0");
    res.end();
    return;
  }
  const bytes = response._bytes || (response._blob && response._blob._bytes);
  if (bytes && !response._stream) {
    res.setHeader("content-length", String(bytes.length));
    res.end(Buffer.from(bytes.buffer, bytes.byteOffset, bytes.length));
    return;
  }
  const reader = response.body.getReader();
  try {
    for (;;) {
      const { value, done } = await reader.read();
      if (done) break;
      const chunk = typeof value === "string" ? Buffer.from(value) : Buffer.from(value.buffer, value.byteOffset, value.byteLength);
      if (!res.write(chunk)) await new Promise((r) => res.once("drain", r));
      if (res.destroyed) { reader.cancel().catch(() => {}); return; }
    }
    res.end();
  } catch (e) { res.destroy(e); }
}

function serve(options) {
  let opts = { ...options };
  const isTls = !!opts.tls;
  const port = opts.port === undefined ? Number(process.env.PORT || process.env.BUN_PORT || 3000) : Number(opts.port);
  const hostname = opts.hostname || opts.host || "0.0.0.0";
  let routes = null;
  const compileRoutes = () => {
    routes = opts.routes ? Object.entries(opts.routes).map(([p, h]) => ({ pattern: p, h, ...compileRoute(p) })) : null;
    if (routes) routes.sort((a, b) => (a.wild - b.wild) || (b.keys.length - a.keys.length) * -1);
  };
  compileRoutes();
  const sockets = new Set();
  const topics = new Map();
  let pending = 0, pendingWs = 0;
  let upgradeSlot = null;

  const server = {
    port, hostname, development: opts.development !== false && process.env.NODE_ENV !== "production", id: "",
    get url() { return new URL((isTls ? "https://" : "http://") + (hostname === "0.0.0.0" || hostname === "::" ? "localhost" : hostname) + ":" + server.port + "/"); },
    get pendingRequests() { return pending; },
    get pendingWebSockets() { return pendingWs; },
    _topics(t) { let s = topics.get(t); if (!s) topics.set(t, (s = new Set())); return s; },
    publish(topic, data, except) {
      const s = topics.get(topic); let n = 0;
      if (s) for (const w of s) if (w !== except) { w.send(data); n += typeof data === "string" ? Buffer.byteLength(data) : data.byteLength; }
      return n;
    },
    subscriberCount(t) { const s = topics.get(t); return s ? s.size : 0; },
    stop(force) { return new Promise((resolve) => { hs.close(() => resolve()); if (force) { hs.closeAllConnections(); for (const w of sockets) w._c.terminate(); } }); },
    reload(o) { opts = { ...opts, ...o }; compileRoutes(); return server; },
    ref() {}, unref() {},
    requestIP(req) { const a = req._peer; return a || null; },
    timeout() {},
    upgrade(req, o = {}) {
      if (!req._upgradeable || req.headers.get("upgrade") === null) return false;
      upgradeSlot = { data: o.data, headers: o.headers };
      return true;
    },
    fetch(req) { return handle(typeof req === "string" ? new Request(req) : req); },
    async [Symbol.asyncDispose]() { await server.stop(true); },
  };

  async function handle(request, extra) {
    if (routes) {
      const u = new URL(request.url);
      for (const r of routes) {
        const m = r.re.exec(u.pathname);
        if (!m) continue;
        let h = r.h;
        if (h && typeof h === "object" && !(h instanceof Response)) h = h[request.method] || h.ALL;
        if (h === undefined) continue;
        if (h instanceof Response) return h.clone();
        if (h === false) return new Response("Not Found", { status: 404 });
        const params = {};
        r.keys.forEach((k, i) => { params[k] = decodeURIComponent(m[i + 1] || ""); });
        request.params = params;
        return h(request, server);
      }
    }
    if (opts.fetch) return opts.fetch(request, server);
    return new Response("Not Found", { status: 404 });
  }

  async function dispatch(request, res, method) {
    pending++;
    try {
      let response;
      try { response = await handle(request); }
      catch (e) {
        if (opts.error) response = await opts.error(e);
        else { console.error(e); response = new Response(server.development ? String(e && e.stack || e) : "Internal Server Error", { status: 500 }); }
      }
      await sendResponse(res, response, method);
    } finally { pending--; }
  }

  const lib = isTls ? https : http;
  const hs = isTls ? lib.createServer({ cert: opts.tls.cert, key: opts.tls.key }) : lib.createServer();
  hs.on("request", (req, res) => {
    const request = toRequest(req, hostname + ":" + port, isTls);
    request._peer = { address: req.socket.remoteAddress, family: req.socket.remoteFamily, port: req.socket.remotePort };
    if (opts.maxRequestBodySize && Number(req.headers["content-length"]) > opts.maxRequestBodySize) { res.statusCode = 413; res.end(); return; }
    dispatch(request, res, req.method);
  });
  hs.on("upgrade", async (req, socket, head) => {
    const request = toRequest(req, hostname + ":" + port, isTls);
    request._upgradeable = !!opts.websocket;
    request._peer = { address: socket.remoteAddress, family: socket.remoteFamily, port: socket.remotePort };
    upgradeSlot = null;
    let response;
    try { response = await handle(request); } catch (e) { response = new Response("Internal Server Error", { status: 500 }); }
    if (!upgradeSlot) { socket.end("HTTP/1.1 " + (response ? response.status : 400) + " " + (response && response.statusText || "Bad Request") + "\r\nConnection: close\r\nContent-Length: 0\r\n\r\n"); return; }
    const slot = upgradeSlot; upgradeSlot = null;
    const key = req.headers["sec-websocket-key"];
    let extra = "";
    for (const [k, v] of Object.entries(slot.headers || {})) extra += k + ": " + v + "\r\n";
    const want = (req.headers["sec-websocket-protocol"] || "").split(",").map((s) => s.trim()).filter(Boolean);
    if (want.length) extra += "Sec-WebSocket-Protocol: " + want[0] + "\r\n";
    socket.write("HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: " + acceptKey(key) + "\r\n" + extra + "\r\n");
    const wsOpts = opts.websocket;
    let ws;
    const conn = new WSConn(socket, {
      isClient: false, initial: head,
      onMessage(data, isBin) { if (wsOpts.message) { try { const r = wsOpts.message(ws, isBin ? (ws.binaryType === "arraybuffer" ? data.buffer.slice(data.byteOffset, data.byteOffset + data.length) : data) : data); if (r && r.catch) r.catch((e) => console.error(e)); } catch (e) { console.error(e); } } },
      onClose(code, reason) { pendingWs--; sockets.delete(ws); for (const t of ws._topics) server._topics(t).delete(ws); ws.readyState = 3; if (wsOpts.close) { try { wsOpts.close(ws, code, reason); } catch (e) { console.error(e); } } },
      onPing(d) { if (wsOpts.ping) wsOpts.ping(ws, d); },
      onPong(d) { if (wsOpts.pong) wsOpts.pong(ws, d); },
    });
    ws = new ServerWebSocket(conn, slot.data, server, socket.remoteAddress);
    pendingWs++;
    sockets.add(ws);
    if (wsOpts.open) { try { await wsOpts.open(ws); } catch (e) { console.error(e); } }
  });
  hs.listen(port, hostname === "0.0.0.0" ? "0.0.0.0" : hostname);
  const addr = hs.address();
  if (addr) server.port = addr.port;
  return server;
}

module.exports = { serve };
