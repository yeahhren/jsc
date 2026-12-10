"use strict";
const N = __host.fn;
const nParse = N("url.parse");
const nCanParse = N("url.canParse");
const nUpdate = N("url.update");
const spParse = N("url.spParse");
const spSerialize = N("url.spSerialize");
const spRecord = N("url.spRecord");
const nDomainToASCII = N("url.domainToASCII");
const nDomainToUnicode = N("url.domainToUnicode");
const special = { "http:": "80", "https:": "443", "ftp:": "21", "ws:": "80", "wss:": "443", "file:": "" };
const INTERNAL = Symbol("internal");

function invalidUrl(input, base) {
  const e = new TypeError("Invalid URL");
  e.code = "ERR_INVALID_URL";
  e.input = input;
  if (base != null) e.base = base;
  return e;
}

function invalidTuple() {
  const e = new TypeError("Each query pair must be an iterable [name, value] tuple");
  e.code = "ERR_INVALID_TUPLE";
  return e;
}

function received(v) {
  if (v == null) return "" + v;
  if (typeof v === "function") return "function " + v.name;
  if (typeof v === "object") return v.constructor && v.constructor.name ? "an instance of " + v.constructor.name : __host.inspect(v);
  let s = typeof v === "string" ? v : typeof v === "symbol" ? v.toString() : "" + v;
  if (typeof v === "bigint") s += "n";
  if (s.length > 28) s = s.slice(0, 25) + "...";
  if (typeof v === "string") s = "'" + s + "'";
  return "type " + typeof v + " (" + s + ")";
}

function invalidThis(type) {
  const e = new TypeError(`Value of "this" must be of type ${type}`);
  e.code = "ERR_INVALID_THIS";
  return e;
}

function missingArgs(a, b) {
  const e = new TypeError(b === undefined ? `The "${a}" argument must be specified` : `The "${a}" and "${b}" arguments must be specified`);
  e.code = "ERR_MISSING_ARGS";
  return e;
}

const cProtocol = (c) => c[0].slice(0, c[1] + 1);
const cHostname = (c) => c[0].slice(c[6], c[7]);
const cPath = (c) => c[0].slice(c[10], c[11]);
const cSearch = (c) => (c[12] - c[11] > 1 ? c[0].slice(c[11], c[12]) : "");

let attachParams;
let resetParams;
let paramsList;
let isParams;
let markDirty;
const inspectSym = Symbol.for("nodejs.util.inspect.custom");

class URLSearchParamsIterator {
  #sp;
  #kind;
  #i = 0;
  constructor(sp, kind) {
    this.#sp = sp;
    this.#kind = kind;
  }
  next() {
    if (typeof this !== "object" || this === null || !(#sp in this)) throw invalidThis("URLSearchParamsIterator");
    const l = paramsList(this.#sp);
    const i = this.#i;
    if (i >= l.length) return { value: undefined, done: true };
    this.#i = i + 2;
    const k = this.#kind;
    return { value: k === 0 ? l[i] : k === 1 ? l[i + 1] : [l[i], l[i + 1]], done: false };
  }
  [inspectSym]() {
    const l = paramsList(this.#sp);
    const k = this.#kind;
    const out = [];
    for (let i = this.#i; i + 1 < l.length; i += 2) out.push(k === 0 ? l[i] : k === 1 ? l[i + 1] : [l[i], l[i + 1]]);
    const strs = out.map((p) => __host.inspect(p));
    const body = __host.inspect(out).includes("\n") ? "\n  " + strs.join(",\n  ") : " " + strs.join(", ");
    return "URLSearchParams Iterator {" + body + " }";
  }
}
const iterProto = URLSearchParamsIterator.prototype;
delete iterProto.constructor;
Object.setPrototypeOf(iterProto, Object.getPrototypeOf(Object.getPrototypeOf([][Symbol.iterator]())));
Object.defineProperty(iterProto, "next", { enumerable: true });
Object.defineProperty(iterProto, Symbol.toStringTag, { value: "URLSearchParams Iterator", writable: false, enumerable: false, configurable: true });

class URLSearchParams {
  #l = [];
  #u = null;
  constructor(init) {
    if (init === undefined) return;
    if ((typeof init === "object" && init !== null) || typeof init === "function") {
      const method = init[Symbol.iterator];
      if (method != null) {
        if (typeof method !== "function") {
          const e = new TypeError("Query pairs must be iterable");
          e.code = "ERR_ARG_NOT_ITERABLE";
          throw e;
        }
        const l = this.#l;
        for (const pair of init) {
          if (pair == null) throw invalidTuple();
          if (Array.isArray(pair)) {
            if (pair.length !== 2) throw invalidTuple();
            l.push(`${pair[0]}`.toWellFormed(), `${pair[1]}`.toWellFormed());
          } else {
            if ((typeof pair !== "object" && typeof pair !== "function") || typeof pair[Symbol.iterator] !== "function") throw invalidTuple();
            let n = 0;
            for (const el of pair) {
              n++;
              l.push(`${el}`.toWellFormed());
            }
            if (n !== 2) throw invalidTuple();
          }
        }
      } else {
        this.#l = spRecord(init);
      }
    } else {
      this.#l = spParse(`${init}`);
    }
  }
  static {
    attachParams = (sp, u) => { sp.#u = u; };
    resetParams = (sp, s) => { sp.#l = s ? spParse(s) : []; };
    paramsList = (sp) => sp.#l;
    isParams = (o) => typeof o === "object" && o !== null && #l in o;
  }
  get size() {
    if (!isParams(this)) throw invalidThis("URLSearchParams");
    return this.#l.length / 2;
  }
  append(name, value) {
    if (!isParams(this)) throw invalidThis("URLSearchParams");
    if (arguments.length < 2) throw missingArgs("name", "value");
    this.#l.push(`${name}`.toWellFormed(), `${value}`.toWellFormed());
    if (this.#u !== null) markDirty(this.#u);
  }
  delete(name, value = undefined) {
    if (!isParams(this)) throw invalidThis("URLSearchParams");
    if (arguments.length < 1) throw missingArgs("name");
    const l = this.#l;
    const k = `${name}`.toWellFormed();
    const v = value === undefined ? undefined : `${value}`.toWellFormed();
    let w = 0;
    for (let i = 0; i < l.length; i += 2) {
      if (l[i] === k && (v === undefined || l[i + 1] === v)) continue;
      if (w !== i) {
        l[w] = l[i];
        l[w + 1] = l[i + 1];
      }
      w += 2;
    }
    l.length = w;
    if (this.#u !== null) markDirty(this.#u);
  }
  get(name) {
    if (!isParams(this)) throw invalidThis("URLSearchParams");
    if (arguments.length < 1) throw missingArgs("name");
    const l = this.#l;
    const k = `${name}`.toWellFormed();
    for (let i = 0; i < l.length; i += 2) if (l[i] === k) return l[i + 1];
    return null;
  }
  getAll(name) {
    if (!isParams(this)) throw invalidThis("URLSearchParams");
    if (arguments.length < 1) throw missingArgs("name");
    const l = this.#l;
    const k = `${name}`.toWellFormed();
    const out = [];
    for (let i = 0; i < l.length; i += 2) if (l[i] === k) out.push(l[i + 1]);
    return out;
  }
  has(name, value = undefined) {
    if (!isParams(this)) throw invalidThis("URLSearchParams");
    if (arguments.length < 1) throw missingArgs("name");
    const l = this.#l;
    const k = `${name}`.toWellFormed();
    if (value !== undefined) {
      const v = `${value}`.toWellFormed();
      for (let i = 0; i < l.length; i += 2) if (l[i] === k && l[i + 1] === v) return true;
    } else {
      for (let i = 0; i < l.length; i += 2) if (l[i] === k) return true;
    }
    return false;
  }
  set(name, value) {
    if (!isParams(this)) throw invalidThis("URLSearchParams");
    if (arguments.length < 2) throw missingArgs("name", "value");
    const l = this.#l;
    const k = `${name}`.toWellFormed();
    const v = `${value}`.toWellFormed();
    let found = false;
    let w = 0;
    for (let i = 0; i < l.length; i += 2) {
      if (l[i] === k) {
        if (found) continue;
        found = true;
        l[i + 1] = v;
      }
      if (w !== i) {
        l[w] = l[i];
        l[w + 1] = l[i + 1];
      }
      w += 2;
    }
    l.length = w;
    if (!found) l.push(k, v);
    if (this.#u !== null) markDirty(this.#u);
  }
  sort() {
    if (!isParams(this)) throw invalidThis("URLSearchParams");
    const l = this.#l;
    const pairs = [];
    for (let i = 0; i < l.length; i += 2) pairs.push([l[i], l[i + 1]]);
    pairs.sort((a, b) => (a[0] < b[0] ? -1 : a[0] > b[0] ? 1 : 0));
    for (let i = 0; i < pairs.length; i++) {
      l[2 * i] = pairs[i][0];
      l[2 * i + 1] = pairs[i][1];
    }
    if (this.#u !== null) markDirty(this.#u);
  }
  forEach(callback, thisArg = undefined) {
    if (!isParams(this)) throw invalidThis("URLSearchParams");
    if (typeof callback !== "function") {
      const e = new TypeError('The "callback" argument must be of type function. Received ' + received(callback));
      e.code = "ERR_INVALID_ARG_TYPE";
      throw e;
    }
    let l = this.#l;
    let i = 0;
    while (i < l.length) {
      callback.call(thisArg, l[i + 1], l[i], this);
      l = this.#l;
      i += 2;
    }
  }
  keys() {
    if (!isParams(this)) throw invalidThis("URLSearchParams");
    return new URLSearchParamsIterator(this, 0);
  }
  values() {
    if (!isParams(this)) throw invalidThis("URLSearchParams");
    return new URLSearchParamsIterator(this, 1);
  }
  entries() {
    if (!isParams(this)) throw invalidThis("URLSearchParams");
    return new URLSearchParamsIterator(this, 2);
  }
  toString() {
    if (!isParams(this)) throw invalidThis("URLSearchParams");
    return spSerialize(this.#l);
  }
  [inspectSym]() {
    const l = this.#l;
    if (l.length === 0) return "URLSearchParams {}";
    const parts = [];
    for (let i = 0; i < l.length; i += 2) parts.push("'" + l[i] + "' => '" + l[i + 1] + "'");
    return "URLSearchParams { " + parts.join(", ") + " }";
  }
}

class URL {
  #c;
  #sp = null;
  #dirty = false;
  constructor(input, base = undefined) {
    if (input === INTERNAL) {
      this.#c = base;
      return;
    }
    if (arguments.length === 0) throw missingArgs("url");
    const c = nParse(input, base);
    if (c === null) throw invalidUrl(`${input}`, base === undefined ? undefined : `${base}`);
    this.#c = c;
  }
  static {
    markDirty = (u) => { u.#dirty = true; };
  }
  #flush() {
    this.#dirty = false;
    const c = nUpdate(this.#c[0], 8, spSerialize(paramsList(this.#sp)));
    if (c !== null) this.#c = c;
  }
  static canParse(input, base = undefined) {
    if (arguments.length === 0) throw missingArgs("url");
    return nCanParse(input, base);
  }
  static parse(input, base = undefined) {
    if (arguments.length === 0) throw missingArgs("url");
    const c = nParse(input, base);
    return c === null ? null : new URL(INTERNAL, c);
  }
  static createObjectURL() { throw new Error("URL.createObjectURL is not supported"); }
  static revokeObjectURL() {}
  #set(kind, v) {
    if (this.#dirty) this.#flush();
    const c = nUpdate(this.#c[0], kind, v);
    if (c === null) return;
    const old = cSearch(this.#c);
    this.#c = c;
    if (this.#sp !== null) {
      const s = cSearch(c);
      if (s !== old) resetParams(this.#sp, s);
    }
  }
  get href() {
    if (this.#dirty) this.#flush();
    return this.#c[0];
  }
  set href(v) {
    v = `${v}`;
    const c = nParse(v);
    if (c === null) throw invalidUrl(v);
    this.#dirty = false;
    this.#c = c;
    if (this.#sp !== null) resetParams(this.#sp, cSearch(c));
  }
  get origin() {
    const c = this.#c;
    const p = cProtocol(c);
    const d = special[p];
    if (d !== undefined && p !== "file:") return p + "//" + c[0].slice(c[6], c[9]);
    if (p === "blob:" && c[11] > c[10]) {
      const out = URL.parse(cPath(c));
      if (out !== null && (out.protocol === "http:" || out.protocol === "https:")) return out.protocol + "//" + out.host;
    }
    return "null";
  }
  get protocol() { return cProtocol(this.#c); }
  set protocol(v) { this.#set(1, `${v}`); }
  get username() { const c = this.#c; return c[0].slice(c[2], c[3]); }
  set username(v) { this.#set(2, `${v}`); }
  get password() { const c = this.#c; return c[0].slice(c[4], c[5]); }
  set password(v) { this.#set(3, `${v}`); }
  get host() { const c = this.#c; return c[0].slice(c[6], c[9]); }
  set host(v) { this.#set(4, `${v}`); }
  get hostname() { return cHostname(this.#c); }
  set hostname(v) { this.#set(5, `${v}`); }
  get port() { const c = this.#c; return c[0].slice(c[8], c[9]); }
  set port(v) { this.#set(6, `${v}`); }
  get pathname() { return cPath(this.#c); }
  set pathname(v) { this.#set(7, `${v}`); }
  get search() {
    if (this.#dirty) this.#flush();
    return cSearch(this.#c);
  }
  set search(v) { this.#set(8, `${v}`); }
  get searchParams() {
    if (this.#sp === null) {
      this.#sp = new URLSearchParams(cSearch(this.#c));
      attachParams(this.#sp, this);
    }
    return this.#sp;
  }
  get hash() { const c = this.#c; return c[0].length - c[12] > 1 ? c[0].slice(c[12]) : ""; }
  set hash(v) { this.#set(9, `${v}`); }
  toString() {
    if (this.#dirty) this.#flush();
    return this.#c[0];
  }
  toJSON() {
    if (this.#dirty) this.#flush();
    return this.#c[0];
  }
  [Symbol.for("nodejs.util.inspect.custom")]() {
    const o = { href: this.href, origin: this.origin, protocol: this.protocol, username: this.username, password: this.password, host: this.host, hostname: this.hostname, port: this.port, pathname: this.pathname, search: this.search, searchParams: this.searchParams, hash: this.hash };
    return "URL " + __host.inspect(o);
  }
}

function enumerable(proto, names) {
  for (let i = 0; i < names.length; i++) Object.defineProperty(proto, names[i], { enumerable: true });
}
enumerable(URL.prototype, ["toString", "href", "origin", "protocol", "username", "password", "host", "hostname", "port", "pathname", "search", "searchParams", "hash", "toJSON"]);
Object.defineProperty(URL, "length", { value: 1 });
Object.defineProperty(URLSearchParams, "length", { value: 0 });
enumerable(URL, ["canParse", "parse", "createObjectURL", "revokeObjectURL"]);
Object.defineProperty(URL.prototype, Symbol.toStringTag, { value: "URL", configurable: true });
enumerable(URLSearchParams.prototype, ["append", "delete", "get", "getAll", "has", "set", "size", "sort", "entries", "forEach", "keys", "values", "toString"]);
Object.defineProperty(URLSearchParams.prototype, Symbol.iterator, { value: URLSearchParams.prototype.entries, writable: true, configurable: true });
Object.defineProperty(URLSearchParams.prototype, Symbol.toStringTag, { value: "URLSearchParams", configurable: true });

const nFilePath = N("url.filePath");
const isWin = process.platform === "win32";
let pathMod = null;

function schemeError() {
  const e = new TypeError("The URL must be of scheme file");
  e.code = "ERR_INVALID_URL_SCHEME";
  return e;
}

function fileURLToPath(u, opts) {
  const win = opts != null && opts.windows != null ? opts.windows : isWin;
  if (typeof u === "string") {
    const c = nParse(u);
    if (c === null) throw invalidUrl(u);
    if (cProtocol(c) !== "file:") throw schemeError();
    return nFilePath(cPath(c), cHostname(c), win);
  }
  if (!(u != null && u.href && u.protocol)) {
    const e = new TypeError('The "path" argument must be of type string or an instance of URL. Received ' + received(u));
    e.code = "ERR_INVALID_ARG_TYPE";
    throw e;
  }
  if (u.protocol !== "file:") throw schemeError();
  return nFilePath(u.pathname, u.hostname, win);
}

function pathToFileURL(p, opts) {
  const win = opts != null && opts.windows != null ? opts.windows : isWin;
  if (pathMod === null) pathMod = require("node:path");
  let resolved = win ? pathMod.win32.resolve(p) : pathMod.posix.resolve(p);
  const last = p.charCodeAt(p.length - 1);
  if ((last === 47 || (win && last === 92)) && resolved[resolved.length - 1] !== (win ? "\\" : "/")) resolved += "/";
  if (resolved.includes("%")) resolved = resolved.replaceAll("%", "%25");
  if (!win && resolved.includes("\\")) resolved = resolved.replaceAll("\\", "%5C");
  if (resolved.includes("\n")) resolved = resolved.replaceAll("\n", "%0A");
  if (resolved.includes("\r")) resolved = resolved.replaceAll("\r", "%0D");
  if (resolved.includes("\t")) resolved = resolved.replaceAll("\t", "%09");
  if (resolved.includes("?")) resolved = resolved.replaceAll("?", "%3F");
  if (resolved.includes("#")) resolved = resolved.replaceAll("#", "%23");
  let href;
  if (win && resolved.startsWith("\\\\")) {
    const at = resolved.startsWith("\\\\?\\UNC\\") ? 8 : 2;
    const end = resolved.indexOf("\\", at);
    if (end === -1 || end === 2) {
      const e = new TypeError("The argument 'path' " + (end === -1 ? "Missing UNC resource path" : "Empty UNC servername") + ". Received '" + resolved + "'");
      e.code = "ERR_INVALID_ARG_VALUE";
      throw e;
    }
    href = "file://" + resolved.slice(at, end) + resolved.slice(end).replaceAll("\\", "/");
  } else href = win ? "file:///" + resolved.replaceAll("\\", "/") : "file://" + resolved;
  const c = nParse(href);
  if (c === null) throw invalidUrl(href);
  return new URL(INTERNAL, c);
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

module.exports = { URL, URLSearchParams, fileURLToPath, pathToFileURL, urlToHttpOptions, parse: legacyParse, format: legacyFormat, resolve: legacyResolve, Url, domainToASCII: (d) => nDomainToASCII(`${d}`), domainToUnicode: (d) => nDomainToUnicode(`${d}`) };
