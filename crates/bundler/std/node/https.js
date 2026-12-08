"use strict";
const http = require("node:http");
const tls = require("node:tls");
const net = require("node:net");

class Agent extends http.Agent {
  constructor(o) { super(o); this.defaultPort = 443; this.protocol = "https:"; }
}
const globalAgent = new Agent({ keepAlive: true });

class Server extends tls.Server {
  constructor(options, listener) {
    if (typeof options === "function") { listener = options; options = {}; }
    super(options);
    if (listener) this.on("request", listener);
    this.timeout = 0; this.keepAliveTimeout = 5000;
    this.on("secureConnection", (s) => http.Server.prototype._onConnection.call(this, s));
  }
  setTimeout(ms, cb) { this.timeout = ms; if (cb) this.on("timeout", cb); return this; }
  closeAllConnections() { for (const s of this._conns) s.destroy(); }
  closeIdleConnections() { for (const s of this._conns) if (s._idle) s.destroy(); }
}

function createServer(options, listener) { return new Server(options, listener); }
function request(input, options, cb) {
  const [opts, c] = http._normalizeRequestArgs(input, options, cb, "https:");
  if (opts.protocol !== "https:") throw Object.assign(new TypeError('Protocol "' + opts.protocol + '" not supported. Expected "https:"'), { code: "ERR_INVALID_PROTOCOL" });
  return new http._ClientRequest(opts, c);
}
function get(input, options, cb) { const r = request(input, options, cb); r.end(); return r; }

module.exports = { Agent, globalAgent, Server, createServer, request, get };
