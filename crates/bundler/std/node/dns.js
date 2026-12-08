"use strict";
const H = __host;
const lookupOp = H.opAsync("net.lookup");

function dnsError(host, e) {
  const err = new Error("getaddrinfo ENOTFOUND " + host);
  err.code = "ENOTFOUND"; err.errno = -3008; err.syscall = "getaddrinfo"; err.hostname = host;
  return err;
}

function toEntries(list, family) {
  const out = list.map(([address, , fam]) => ({ address, family: fam === "IPv4" ? 4 : 6 }));
  return family ? out.filter((e) => e.family === family) : out;
}

function lookupAsync(host, options) {
  if (typeof options === "number") options = { family: options };
  options = options || {};
  const fam = options.family === "IPv4" ? 4 : options.family === "IPv6" ? 6 : options.family || 0;
  const net = require("node:net");
  if (net.isIP(host)) return Promise.resolve(options.all ? [{ address: host, family: net.isIP(host) }] : { address: host, family: net.isIP(host) });
  return lookupOp(host).then((l) => {
    const entries = toEntries(l, fam);
    if (!entries.length) throw dnsError(host);
    if (options.verbatim === false) entries.sort((a, b) => a.family - b.family);
    return options.all ? entries : entries[0];
  }, () => { throw dnsError(host); });
}

function lookup(host, options, cb) {
  if (typeof options === "function") { cb = options; options = {}; }
  lookupAsync(host, options).then((r) => {
    if (options && options.all) cb(null, r); else cb(null, r.address, r.family);
  }, (e) => cb(e));
}

const resolveIp = (family) => (host, cb) => {
  lookupAsync(host, { all: true, family }).then((r) => cb(null, r.map((e) => e.address)), (e) => cb(e));
};
const resolve4 = resolveIp(4);
const resolve6 = resolveIp(6);

const promises = {
  lookup: lookupAsync,
  resolve4: (h) => lookupAsync(h, { all: true, family: 4 }).then((r) => r.map((e) => e.address)),
  resolve6: (h) => lookupAsync(h, { all: true, family: 6 }).then((r) => r.map((e) => e.address)),
  resolve: (h) => lookupAsync(h, { all: true }).then((r) => r.map((e) => e.address)),
  getServers: () => [],
  setServers() {},
  Resolver: class Resolver {},
};

module.exports = {
  lookup, resolve4, resolve6, resolve: resolve4, promises, getServers: () => [], setServers() {}, setDefaultResultOrder() {}, getDefaultResultOrder: () => "verbatim",
  Resolver: class Resolver { resolve4(h, cb) { resolve4(h, cb); } resolve6(h, cb) { resolve6(h, cb); } getServers() { return []; } setServers() {} cancel() {} },
  ADDRCONFIG: 1024, V4MAPPED: 2048, ALL: 256,
  NODATA: "ENODATA", FORMERR: "EFORMERR", SERVFAIL: "ESERVFAIL", NOTFOUND: "ENOTFOUND", NOTIMP: "ENOTIMP", REFUSED: "EREFUSED", BADQUERY: "EBADQUERY", BADNAME: "EBADNAME", BADFAMILY: "EBADFAMILY", BADRESP: "EBADRESP", CONNREFUSED: "ECONNREFUSED", TIMEOUT: "ETIMEOUT", EOF: "EOF", FILE: "EFILE", NOMEM: "ENOMEM", DESTRUCTION: "EDESTRUCTION", BADSTR: "EBADSTR", BADFLAGS: "EBADFLAGS", NONAME: "ENONAME", BADHINTS: "EBADHINTS", NOTINITIALIZED: "ENOTINITIALIZED", LOADIPHLPAPI: "ELOADIPHLPAPI", ADDRGETNETWORKPARAMS: "EADDRGETNETWORKPARAMS", CANCELLED: "ECANCELLED",
};
