"use strict";
const special = { "http:": "80", "https:": "443", "ftp:": "21", "ws:": "80", "wss:": "443", "file:": "" };

function invalidUrl(input) {
  const e = new TypeError("Invalid URL");
  e.code = "ERR_INVALID_URL";
  e.input = input;
  return e;
}

const hexd = "0123456789ABCDEF";
function pct(str, keep) {
  let out = "";
  const bytes = __host.op("text.utf8encode")(str);
  for (let i = 0; i < bytes.length; i++) {
    const b = bytes[i];
    if (b < 128 && keep.test(String.fromCharCode(b))) out += String.fromCharCode(b);
    else out += "%" + hexd[b >> 4] + hexd[b & 15];
  }
  return out;
}
const userinfoKeep = /[A-Za-z0-9\-._~!$&'()*+,;=]/;
const pathKeep = /[A-Za-z0-9\-._~!$&'()*+,;=:@\/%\[\]|^]/;
const queryKeep = /[^\x00-\x20"#<>\u007f]/;
const specialQueryKeep = /[^\x00-\x20"#<>'\u007f]/;
const fragKeep = /[^\x00-\x20"<>`\u007f]/;

function normalizePath(path, isSpecial) {
  const segs = path.split(isSpecial ? /[\/\\]/ : "/");
  const out = [];
  for (let i = 0; i < segs.length; i++) {
    const s = segs[i];
    const low = s.toLowerCase();
    if (low === ".." || low === ".%2e" || low === "%2e." || low === "%2e%2e") {
      if (out.length > 1 || (out.length === 1 && out[0] !== "")) out.pop();
      if (i === segs.length - 1) out.push("");
    } else if (low === "." || low === "%2e") {
      if (i === segs.length - 1) out.push("");
    } else out.push(s);
  }
  return out.join("/");
}

function parseHost(h, isSpecial, input) {
  if (h.startsWith("[")) {
    if (!h.endsWith("]")) throw invalidUrl(input);
    return h.toLowerCase();
  }
  if (!isSpecial) return pct(h, /[^\x00-\x20#\/:<>?@\[\\\]^|%\u007f]/);
  let host;
  try { host = decodeURIComponent(h); } catch { throw invalidUrl(input); }
  host = host.toLowerCase();
  if (/[\x00-\x20#%\/:<>?@\[\\\]^|]/.test(host) || host === "") throw invalidUrl(input);
  if (/^[0-9.]+$/.test(host) && /\d$/.test(host.replace(/\.$/, ""))) {
    const parts = host.replace(/\.$/, "").split(".");
    if (parts.length <= 4 && parts.every((p) => /^\d+$/.test(p))) {
      let n = parts.map(Number);
      let v = 0;
      for (let i = 0; i < n.length - 1; i++) { if (n[i] > 255) throw invalidUrl(input); v = v * 256 + n[i]; }
      const last = n[n.length - 1];
      if (last >= 256 ** (5 - n.length)) throw invalidUrl(input);
      v = v * 256 ** (5 - n.length) + last;
      return [v >>> 24, (v >>> 16) & 255, (v >>> 8) & 255, v & 255].join(".");
    }
  }
  return host;
}

function parse(input, base) {
  input = String(input).replace(/^[\u0000- ]+|[\u0000- ]+$/g, "").replace(/[\t\n\r]/g, "");
  const m = /^([a-zA-Z][a-zA-Z0-9+.\-]*):/.exec(input);
  let rec = { protocol: "", username: "", password: "", hostname: "", port: "", pathname: "", search: "", hash: "", opaque: false };
  let rest;
  if (m) {
    rec.protocol = m[1].toLowerCase() + ":";
    rest = input.slice(m[0].length);
    const isSp = rec.protocol in special;
    if (isSp && base && base.protocol === rec.protocol && !/^[\/\\]/.test(rest) && rec.protocol !== "file:") {
      return resolveRelative(rest, base, input);
    }
    return parseAfterScheme(rec, rest, isSp, input);
  }
  if (!base) throw invalidUrl(input);
  return resolveRelative(input, base, input);
}

function splitFrag(s) {
  let hash = "";
  const hi = s.indexOf("#");
  if (hi >= 0) { hash = s.slice(hi); s = s.slice(0, hi); }
  let search = "";
  const qi = s.indexOf("?");
  if (qi >= 0) { search = s.slice(qi); s = s.slice(0, qi); }
  return [s, search, hash];
}

function fixTail(rec, search, hash, isSp) {
  rec.search = search.length > 1 ? pct(search, isSp ? specialQueryKeep : queryKeep) : "";
  rec.hash = hash.length > 1 ? "#" + pct(hash.slice(1), fragKeep) : "";
}

function parseAfterScheme(rec, rest, isSp, input) {
  let [body, search, hash] = splitFrag(rest);
  if (isSp) {
    body = body.replace(/\\/g, "/");
    if (rec.protocol === "file:") {
      body = body.replace(/^\/*/, "//").replace(/^\/\/([A-Za-z]:)/, "///$1");
    } else body = "//" + body.replace(/^\/*/, "");
  }
  if (body.startsWith("//")) {
    const after = body.slice(2);
    const slash = after.indexOf("/");
    const auth = slash >= 0 ? after.slice(0, slash) : after;
    let path = slash >= 0 ? after.slice(slash) : "";
    let hostport = auth;
    const at = auth.lastIndexOf("@");
    if (at >= 0) {
      const ui = auth.slice(0, at);
      hostport = auth.slice(at + 1);
      const ci = ui.indexOf(":");
      rec.username = pct(ci >= 0 ? ui.slice(0, ci) : ui, userinfoKeep);
      rec.password = ci >= 0 ? pct(ui.slice(ci + 1), userinfoKeep) : "";
    }
    let port = "";
    const pm = /:(\d*)$/.exec(hostport);
    if (pm && !hostport.endsWith("]")) { port = pm[1]; hostport = hostport.slice(0, pm.index); }
    else if (/:[^\]]*$/.test(hostport) && !hostport.startsWith("[")) throw invalidUrl(input);
    if (hostport === "" && isSp && rec.protocol !== "file:") throw invalidUrl(input);
    rec.hostname = hostport === "" ? "" : parseHost(hostport, isSp, input);
    if (port !== "") {
      const p = parseInt(port, 10);
      if (p > 65535) throw invalidUrl(input);
      port = String(p);
      if (special[rec.protocol] === port) port = "";
    }
    rec.port = port;
    if (rec.protocol === "file:" && rec.hostname === "localhost") rec.hostname = "";
    rec.pathname = path === "" ? (isSp ? "/" : "") : pct(normalizePath(path, isSp), pathKeep);
    if (isSp && rec.pathname === "") rec.pathname = "/";
  } else if (body.startsWith("/")) {
    rec.pathname = pct(normalizePath(body, isSp), pathKeep);
  } else {
    rec.opaque = true;
    rec.pathname = pct(body, /[^\x00-\x1f\u007f]/);
  }
  fixTail(rec, search, hash, isSp);
  return rec;
}

function resolveRelative(rest, base, input) {
  const isSp = base.protocol in special;
  if (base.opaque) {
    if (rest.startsWith("#")) {
      return { ...base, hash: rest.length > 1 ? "#" + pct(rest.slice(1), fragKeep) : "" };
    }
    throw invalidUrl(input);
  }
  let [body, search, hash] = splitFrag(rest);
  const rec = { ...base, hash: "", opaque: false };
  if (isSp) body = body.replace(/\\/g, "/");
  if (body.startsWith("//")) {
    return parseAfterScheme({ ...rec, username: "", password: "", hostname: "", port: "" }, rest, isSp, input);
  }
  if (body === "" ) {
    if (search === "" && !rest.includes("?")) search = base.search;
    rec.search = "";
    fixTail(rec, search, hash, isSp);
    if (rest.startsWith("#") || rest === "") { rec.search = rest === "" || rest.startsWith("#") ? base.search : rec.search; }
    return rec;
  }
  let path;
  if (body.startsWith("/")) path = body;
  else {
    const dir = base.pathname.slice(0, base.pathname.lastIndexOf("/") + 1);
    path = dir + body;
  }
  rec.pathname = pct(normalizePath(path, isSp), pathKeep);
  fixTail(rec, search, hash, isSp);
  return rec;
}

const searchSym = Symbol("searchParams");

class URLSearchParams {
  #list = [];
  #url = null;
  constructor(init) {
    if (init === undefined || init === null) return;
    if (typeof init === "string") this.#parse(init);
    else if (typeof init[Symbol.iterator] === "function") {
      for (const pair of init) {
        const p = [...pair];
        if (p.length !== 2) throw Object.assign(new TypeError("Each query pair must be an iterable [name, value] tuple"), { code: "ERR_INVALID_TUPLE" });
        this.#list.push([String(p[0]), String(p[1])]);
      }
    } else if (typeof init === "object") {
      for (const k of Object.keys(init)) this.#list.push([k, String(init[k])]);
    } else this.#parse(String(init));
  }
  #parse(s) {
    if (s.startsWith("?")) s = s.slice(1);
    this.#list = [];
    if (s === "") return;
    for (const part of s.split("&")) {
      if (part === "") continue;
      const i = part.indexOf("=");
      const k = i >= 0 ? part.slice(0, i) : part;
      const v = i >= 0 ? part.slice(i + 1) : "";
      this.#list.push([dec(k), dec(v)]);
    }
  }
  static _attach(sp, url) { sp.#url = url; }
  static _reset(sp, s) { sp.#parse(s); }
  #update() { if (this.#url) this.#url._setSearchFromParams(this.toString()); }
  get size() { return this.#list.length; }
  append(k, v) { this.#list.push([String(k), String(v)]); this.#update(); }
  delete(k, v) { this.#list = this.#list.filter(([a, b]) => !(a === String(k) && (v === undefined || b === String(v)))); this.#update(); }
  get(k) { const e = this.#list.find(([a]) => a === String(k)); return e ? e[1] : null; }
  getAll(k) { return this.#list.filter(([a]) => a === String(k)).map((e) => e[1]); }
  has(k, v) { return this.#list.some(([a, b]) => a === String(k) && (v === undefined || b === String(v))); }
  set(k, v) {
    k = String(k); v = String(v);
    const i = this.#list.findIndex(([a]) => a === k);
    if (i < 0) this.#list.push([k, v]);
    else { this.#list[i][1] = v; this.#list = this.#list.filter(([a], j) => a !== k || j === i); }
    this.#update();
  }
  sort() { this.#list.sort((a, b) => (a[0] < b[0] ? -1 : a[0] > b[0] ? 1 : 0)); this.#update(); }
  forEach(fn, thisArg) { for (const [k, v] of this.#list) fn.call(thisArg, v, k, this); }
  keys() { return this.#list.map((e) => e[0])[Symbol.iterator](); }
  values() { return this.#list.map((e) => e[1])[Symbol.iterator](); }
  entries() { return this.#list.map((e) => [e[0], e[1]])[Symbol.iterator](); }
  [Symbol.iterator]() { return this.entries(); }
  toString() { return this.#list.map(([k, v]) => enc(k) + "=" + enc(v)).join("&"); }
  get [Symbol.toStringTag]() { return "URLSearchParams"; }
  [Symbol.for("nodejs.util.inspect.custom")]() {
    if (this.#list.length === 0) return "URLSearchParams {}";
    return "URLSearchParams { " + this.#list.map(([k, v]) => "'" + k + "' => '" + v + "'").join(", ") + " }";
  }
}

function dec(s) {
  s = s.replace(/\+/g, " ");
  try { return decodeURIComponent(s); } catch {
    return s.replace(/%([0-9a-fA-F]{2})/g, (m, h) => String.fromCharCode(parseInt(h, 16)));
  }
}
function enc(s) {
  return pct(s, /[A-Za-z0-9*\-._]/).replace(/%20/g, "+");
}

class URL {
  #rec;
  #sp = null;
  constructor(input, base) {
    if (arguments.length === 0) throw Object.assign(new TypeError('The "url" argument must be specified'), { code: "ERR_MISSING_ARGS" });
    let b;
    if (base !== undefined) b = base instanceof URL ? base.#rec : parse(String(base));
    this.#rec = parse(input instanceof URL ? input.href : String(input), b);
  }
  static canParse(input, base) { try { new URL(input, base); return true; } catch { return false; } }
  static parse(input, base) { try { return new URL(input, base); } catch { return null; } }
  static createObjectURL() { throw new Error("URL.createObjectURL is not supported"); }
  static revokeObjectURL() {}
  _setSearchFromParams(s) { this.#rec.search = s ? "?" + s : ""; }
  get protocol() { return this.#rec.protocol; }
  set protocol(v) { v = String(v).replace(/:.*$/, "").toLowerCase() + ":"; if (/^[a-z][a-z0-9+.\-]*:$/.test(v) && (v in special) === (this.#rec.protocol in special)) { this.#rec.protocol = v; if (special[v] === this.#rec.port) this.#rec.port = ""; } }
  get username() { return this.#rec.username; }
  set username(v) { this.#rec.username = pct(String(v), userinfoKeep); }
  get password() { return this.#rec.password; }
  set password(v) { this.#rec.password = pct(String(v), userinfoKeep); }
  get hostname() { return this.#rec.hostname; }
  set hostname(v) { if (!this.#rec.opaque) this.#rec.hostname = parseHost(String(v), this.#rec.protocol in special, v); }
  get port() { return this.#rec.port; }
  set port(v) { v = String(v); if (v === "") { this.#rec.port = ""; return; } const n = parseInt(v, 10); if (n >= 0 && n <= 65535) this.#rec.port = special[this.#rec.protocol] === String(n) ? "" : String(n); }
  get host() { return this.#rec.hostname + (this.#rec.port ? ":" + this.#rec.port : ""); }
  set host(v) { const m = /^([^:]*|\[.*\])(?::(\d*))?$/.exec(String(v)); if (m) { this.hostname = m[1]; if (m[2] !== undefined) this.port = m[2]; } }
  get origin() {
    const r = this.#rec;
    if (r.protocol in special && r.protocol !== "file:") return r.protocol + "//" + this.host;
    if (r.protocol === "blob:") { try { return new URL(r.pathname).origin; } catch { return "null"; } }
    return "null";
  }
  get pathname() { return this.#rec.pathname; }
  set pathname(v) { if (!this.#rec.opaque) { const isSp = this.#rec.protocol in special; v = String(v); this.#rec.pathname = pct(normalizePath(v.startsWith("/") ? v : "/" + v, isSp), pathKeep); } }
  get search() { return this.#rec.search; }
  set search(v) { v = String(v); this.#rec.search = v === "" ? "" : pct(v.startsWith("?") ? v : "?" + v, this.#rec.protocol in special ? specialQueryKeep : queryKeep); if (this.#sp) URLSearchParams._reset(this.#sp, this.#rec.search); }
  get hash() { return this.#rec.hash; }
  set hash(v) { v = String(v); this.#rec.hash = v === "" ? "" : "#" + pct(v.startsWith("#") ? v.slice(1) : v, fragKeep); }
  get searchParams() {
    if (!this.#sp) {
      this.#sp = new URLSearchParams(this.#rec.search);
      URLSearchParams._attach(this.#sp, this);
    }
    return this.#sp;
  }
  get href() {
    const r = this.#rec;
    let out = r.protocol;
    if (r.opaque) return out + r.pathname + r.search + r.hash;
    const hasAuthority = r.hostname !== "" || r.protocol in special || r.username || r.password || r.port;
    if (hasAuthority) {
      out += "//";
      if (r.username || r.password) out += r.username + (r.password ? ":" + r.password : "") + "@";
      out += this.host;
    }
    return out + r.pathname + r.search + r.hash;
  }
  set href(v) { this.#rec = parse(String(v)); if (this.#sp) URLSearchParams._reset(this.#sp, this.#rec.search); }
  toString() { return this.href; }
  toJSON() { return this.href; }
  get [Symbol.toStringTag]() { return "URL"; }
  [Symbol.for("nodejs.util.inspect.custom")]() {
    const o = { href: this.href, origin: this.origin, protocol: this.protocol, username: this.username, password: this.password, host: this.host, hostname: this.hostname, port: this.port, pathname: this.pathname, search: this.search, searchParams: this.searchParams, hash: this.hash };
    return "URL " + __host.inspect(o);
  }
}

function fileURLToPath(u, opts) {
  if (typeof u === "string") u = new URL(u);
  else if (!(u instanceof URL)) throw Object.assign(new TypeError('The "path" argument must be of type string or an instance of URL. Received ' + typeof u), { code: "ERR_INVALID_ARG_TYPE" });
  if (u.protocol !== "file:") throw Object.assign(new TypeError("The URL must be of scheme file"), { code: "ERR_INVALID_URL_SCHEME" });
  const win = opts && opts.windows !== undefined ? opts.windows : process.platform === "win32";
  let p = decodeURIComponent(u.pathname);
  if (win) {
    if (u.hostname) return "\\\\" + u.hostname + p.replace(/\//g, "\\");
    p = p.replace(/^\/([A-Za-z]:)/, "$1").replace(/\//g, "\\");
    if (!/^[A-Za-z]:/.test(p)) throw Object.assign(new TypeError("File URL path must be absolute"), { code: "ERR_INVALID_FILE_URL_PATH" });
    return p;
  }
  if (u.hostname) throw Object.assign(new TypeError("File URL host must be \"localhost\" or empty on linux"), { code: "ERR_INVALID_FILE_URL_HOST" });
  return p;
}

function pathToFileURL(p, opts) {
  const win = opts && opts.windows !== undefined ? opts.windows : process.platform === "win32";
  const path = require("node:path");
  let resolved = win ? path.win32.resolve(p) : path.posix.resolve(p);
  if (win) resolved = "/" + resolved.replace(/\\/g, "/");
  const u = new URL("file://");
  u.pathname = resolved.replace(/%/g, "%25").replace(/\?/g, "%3F").replace(/#/g, "%23");
  return u;
}

function urlToHttpOptions(u) {
  const o = { protocol: u.protocol, hostname: u.hostname.startsWith("[") ? u.hostname.slice(1, -1) : u.hostname, hash: u.hash, search: u.search, pathname: u.pathname, path: u.pathname + u.search, href: u.href };
  if (u.port !== "") o.port = Number(u.port);
  if (u.username || u.password) o.auth = decodeURIComponent(u.username) + ":" + decodeURIComponent(u.password);
  return o;
}

function Url() {
  this.protocol = null; this.slashes = null; this.auth = null; this.host = null; this.port = null; this.hostname = null;
  this.hash = null; this.search = null; this.query = null; this.pathname = null; this.path = null; this.href = null;
}
function legacyParse(str, parseQuery, slashesDenoteHost) {
  const out = new Url();
  let rest = String(str).trim();
  let m = /^([a-zA-Z][a-zA-Z0-9+.\-]*:)/.exec(rest);
  if (m) { out.protocol = m[1].toLowerCase(); rest = rest.slice(m[1].length); }
  const hi = rest.indexOf("#");
  if (hi >= 0) { out.hash = rest.slice(hi); rest = rest.slice(0, hi); }
  const qi = rest.indexOf("?");
  if (qi >= 0) { out.search = rest.slice(qi); out.query = rest.slice(qi + 1); rest = rest.slice(0, qi); }
  else if (parseQuery) { out.search = ""; out.query = {}; }
  if (rest.startsWith("//") && (m || slashesDenoteHost)) {
    out.slashes = true;
    rest = rest.slice(2);
    const si = rest.search(/[\/]/);
    let auth = si >= 0 ? rest.slice(0, si) : rest;
    rest = si >= 0 ? rest.slice(si) : "";
    const at = auth.lastIndexOf("@");
    if (at >= 0) { out.auth = decodeURIComponent(auth.slice(0, at)); auth = auth.slice(at + 1); }
    const pm = /:(\d*)$/.exec(auth);
    if (pm) { out.port = pm[1]; auth = auth.slice(0, pm.index); }
    out.hostname = auth.toLowerCase();
    out.host = out.hostname + (out.port ? ":" + out.port : "");
  }
  out.pathname = rest || (out.slashes && out.protocol && out.protocol !== "file:" ? "/" : null);
  if (parseQuery && typeof out.query === "string") out.query = require("node:querystring").parse(out.query);
  out.path = (out.pathname || "") + (out.search || "") || null;
  out.href = legacyFormat(out);
  return out;
}
function legacyFormat(o) {
  if (typeof o === "string") o = legacyParse(o);
  if (o instanceof URL) return o.href;
  let out = "";
  const protocol = o.protocol ? (o.protocol.endsWith(":") ? o.protocol : o.protocol + ":") : "";
  let host = "";
  if (o.host) host = o.host;
  else if (o.hostname) host = o.hostname + (o.port ? ":" + o.port : "");
  if (o.auth && host) host = encodeURIComponent(o.auth).replace(/%3A/i, ":") + "@" + host;
  let search = o.search || (o.query && typeof o.query === "object" ? "?" + require("node:querystring").stringify(o.query) : "");
  if (search && search[0] !== "?") search = "?" + search;
  if (search === "?") search = "";
  let hash = o.hash || "";
  if (hash && hash[0] !== "#") hash = "#" + hash;
  let pathname = o.pathname || "";
  if (o.slashes || (host && /^(https?|ftp|file|wss?):$/.test(protocol))) { out = protocol + "//" + host; if (pathname && pathname[0] !== "/") pathname = "/" + pathname; }
  else out = protocol + host;
  return out + pathname + search + hash;
}
function legacyResolve(from, to) { return new URL(to, new URL(from, "resolve://")).href.replace(/^resolve:\/\//, ""); }

module.exports = { URL, URLSearchParams, fileURLToPath, pathToFileURL, urlToHttpOptions, parse: legacyParse, format: legacyFormat, resolve: legacyResolve, Url, domainToASCII: (d) => d.toLowerCase(), domainToUnicode: (d) => d };
