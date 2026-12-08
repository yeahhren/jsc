"use strict";
const { TextEncoder, TextDecoder } = require("node:util");
const { Blob, File, FormData } = require("overture:blob");
const { ReadableStream } = require("overture:streams");

const tokenRe = /^[!#$%&'*+\-.^_`|~0-9A-Za-z]+$/;
const normName = (n) => {
  n = String(n);
  if (!tokenRe.test(n)) throw new TypeError("Headers.append: \"" + n + "\" is an invalid header name.");
  return n.toLowerCase();
};
const normValue = (v) => String(v).replace(/^[\t\n\r ]+|[\t\n\r ]+$/g, "");

class Headers {
  #map = new Map();
  #cookies = [];
  constructor(init) {
    if (init === undefined || init === null) return;
    if (init instanceof Headers) { for (const [k, v] of init) this.append(k, v); if (init.#cookies.length) this.#cookies = init.#cookies.slice(); return; }
    if (typeof init[Symbol.iterator] === "function") {
      for (const pair of init) {
        const p = [...pair];
        if (p.length !== 2) throw new TypeError("Headers constructor: expected name/value pair to be length 2, found " + p.length + ".");
        this.append(p[0], p[1]);
      }
    } else if (typeof init === "object") {
      for (const k of Object.keys(init)) this.append(k, init[k]);
    } else throw new TypeError("Headers constructor: The provided value is not of type '(record<ByteString, ByteString> or sequence<sequence<ByteString>>)'.");
  }
  append(name, value) {
    const k = normName(name), v = normValue(value);
    if (k === "set-cookie") this.#cookies.push(v);
    const cur = this.#map.get(k);
    this.#map.set(k, cur === undefined ? v : cur + ", " + v);
  }
  set(name, value) {
    const k = normName(name), v = normValue(value);
    this.#map.set(k, v);
    if (k === "set-cookie") this.#cookies = [v];
  }
  get(name) { const v = this.#map.get(normName(name)); return v === undefined ? null : v; }
  has(name) { return this.#map.has(normName(name)); }
  delete(name) { const k = normName(name); this.#map.delete(k); if (k === "set-cookie") this.#cookies = []; }
  getSetCookie() { return this.#cookies.slice(); }
  forEach(cb, thisArg) { for (const [k, v] of this) cb.call(thisArg, v, k, this); }
  *entries() { for (const k of [...this.#map.keys()].sort()) yield [k, this.#map.get(k)]; }
  *keys() { for (const [k] of this.entries()) yield k; }
  *values() { for (const [, v] of this.entries()) yield v; }
  [Symbol.iterator]() { return this.entries(); }
  toJSON() { const o = {}; for (const [k, v] of this) o[k] = v; return o; }
  get [Symbol.toStringTag]() { return "Headers"; }
  [Symbol.for("nodejs.util.inspect.custom")](depth, opts, inspect) {
    const o = {};
    for (const [k, v] of this) o[k] = v;
    return "Headers " + require("node:util").inspect(o);
  }
}

const enc = new TextEncoder();

class Body {
  constructor(body, headers, kind) {
    this._kind = kind;
    this._used = false;
    this._stream = null;
    this._bytes = null;
    this._contentType = null;
    if (body === undefined || body === null) { this._bytes = null; this._none = true; return; }
    if (typeof body === "string") { this._bytes = enc.encode(body); this._contentType = "text/plain;charset=UTF-8"; }
    else if (body instanceof URLSearchParams) { this._bytes = enc.encode(body.toString()); this._contentType = "application/x-www-form-urlencoded;charset=UTF-8"; }
    else if (body instanceof FormData) { const { blob, boundary } = body._encode(); this._blob = blob; this._contentType = "multipart/form-data; boundary=" + boundary; }
    else if (body instanceof Blob) { this._blob = body; this._contentType = body.type || null; }
    else if (body instanceof ArrayBuffer) this._bytes = new Uint8Array(body.slice(0));
    else if (ArrayBuffer.isView(body)) this._bytes = new Uint8Array(body.buffer.slice(body.byteOffset, body.byteOffset + body.byteLength));
    else if (body instanceof ReadableStream) this._stream = body;
    else if (typeof body[Symbol.asyncIterator] === "function") this._stream = ReadableStream.from(body);
    else { this._bytes = enc.encode(String(body)); this._contentType = "text/plain;charset=UTF-8"; }
  }
  get body() {
    if (this._none) return null;
    if (!this._stream) {
      const self = this;
      let sent = false;
      this._stream = new ReadableStream({
        async pull(c) {
          if (!sent) { sent = true; const b = await self._takeBytes(true); if (b.length) c.enqueue(b); }
          c.close();
        },
      });
    }
    return this._stream;
  }
  get bodyUsed() { return this._used; }
  async _takeBytes(fromStream) {
    if (this._used && !fromStream) throw new TypeError("Body already used");
    if (!fromStream) this._used = true;
    if (this._none) return new Uint8Array(0);
    if (this._bytes) return this._bytes;
    if (this._blob) return this._blob._bytes;
    const reader = this._stream.getReader();
    const chunks = [];
    let total = 0;
    for (;;) {
      const { value, done } = await reader.read();
      if (done) break;
      const b = typeof value === "string" ? enc.encode(value) : value instanceof ArrayBuffer ? new Uint8Array(value) : new Uint8Array(value.buffer, value.byteOffset, value.byteLength);
      chunks.push(b); total += b.length;
    }
    const out = new Uint8Array(total);
    let o = 0;
    for (const c of chunks) { out.set(c, o); o += c.length; }
    return out;
  }
  async arrayBuffer() { const b = await this._takeBytes(); return b.buffer.slice(b.byteOffset, b.byteOffset + b.byteLength); }
  async bytes() { const b = await this._takeBytes(); return new Uint8Array(b); }
  async text() { return new TextDecoder().decode(await this._takeBytes()); }
  async json() { return JSON.parse(await this.text()); }
  async blob() { const b = await this._takeBytes(); return new Blob([b], { type: this.headers.get("content-type") || "" }); }
  async formData() {
    const ct = this.headers.get("content-type") || "";
    const text = await this.text();
    const fd = new FormData();
    if (/application\/x-www-form-urlencoded/i.test(ct)) { for (const [k, v] of new URLSearchParams(text)) fd.append(k, v); return fd; }
    const m = /boundary=(?:"([^"]+)"|([^;]+))/i.exec(ct);
    if (!m) throw new TypeError("Body can not be decoded as form data");
    const boundary = "--" + (m[1] || m[2]);
    for (const part of text.split(boundary).slice(1)) {
      if (part.startsWith("--")) break;
      const [head, ...rest] = part.replace(/^\r\n/, "").split("\r\n\r\n");
      const body = rest.join("\r\n\r\n").replace(/\r\n$/, "");
      const name = /name="([^"]*)"/.exec(head);
      if (!name) continue;
      const fn = /filename="([^"]*)"/.exec(head);
      if (fn) { const t = /Content-Type:\s*([^\r\n]+)/i.exec(head); fd.append(name[1], new File([body], fn[1], { type: t ? t[1] : "" })); }
      else fd.append(name[1], body);
    }
    return fd;
  }
}

const statusText = { 200: "OK", 201: "Created", 202: "Accepted", 204: "No Content", 206: "Partial Content", 301: "Moved Permanently", 302: "Found", 303: "See Other", 304: "Not Modified", 307: "Temporary Redirect", 308: "Permanent Redirect", 400: "Bad Request", 401: "Unauthorized", 403: "Forbidden", 404: "Not Found", 405: "Method Not Allowed", 408: "Request Timeout", 409: "Conflict", 410: "Gone", 413: "Payload Too Large", 415: "Unsupported Media Type", 418: "I'm a Teapot", 422: "Unprocessable Entity", 429: "Too Many Requests", 500: "Internal Server Error", 501: "Not Implemented", 502: "Bad Gateway", 503: "Service Unavailable", 504: "Gateway Timeout" };

class Response extends Body {
  constructor(body = null, init = {}) {
    super(body, null, "response");
    const status = init.status === undefined ? 200 : Number(init.status);
    if (!(status >= 200 && status <= 599)) throw new RangeError("init[\"status\"] must be in the range of 200 to 599, inclusive.");
    if (body !== null && body !== undefined && (status === 204 || status === 205 || status === 304)) throw new TypeError("Response constructor: Invalid response status code " + status);
    this.status = status;
    this.statusText = init.statusText === undefined ? (statusText[status] || "") : String(init.statusText);
    this.headers = new Headers(init.headers);
    if (this._contentType && !this.headers.has("content-type")) this.headers.set("content-type", this._contentType);
    this.type = "default";
    this.url = "";
    this.redirected = false;
  }
  get ok() { return this.status >= 200 && this.status < 300; }
  clone() {
    if (this._used) throw new TypeError("Response.clone: Body has already been consumed.");
    let body = null;
    if (!this._none) {
      if (this._stream && !this._bytes && !this._blob) { const [a, b] = this._stream.tee(); this._stream = a; body = b; }
      else body = this._bytes || this._blob;
    }
    const r = new Response(body, { status: this.status, statusText: this.statusText, headers: this.headers });
    r.url = this.url; r.type = this.type; r.redirected = this.redirected;
    return r;
  }
  static json(data, init = {}) {
    const r = new Response(JSON.stringify(data), init);
    if (!new Headers(init.headers).has("content-type")) r.headers.set("content-type", "application/json");
    return r;
  }
  static redirect(url, status = 302) {
    if (![301, 302, 303, 307, 308].includes(status)) throw new RangeError("Invalid status code " + status);
    const r = new Response(null, { status });
    r.headers.set("location", new URL(String(url)).href);
    return r;
  }
  static error() { const r = new Response(null, { status: 200 }); r.status = 0; r.type = "error"; return r; }
  get [Symbol.toStringTag]() { return "Response"; }
}

class Request extends Body {
  constructor(input, init = {}) {
    let src = null;
    if (input instanceof Request) src = input;
    const body = init.body !== undefined ? init.body : src && !src._none ? (src._bytes || src._blob || src._stream) : null;
    super(body, null, "request");
    this.url = src ? src.url : new URL(String(input)).href;
    this.method = String(init.method || (src && src.method) || "GET").toUpperCase();
    if (body !== null && body !== undefined && (this.method === "GET" || this.method === "HEAD")) throw new TypeError("Request with GET/HEAD method cannot have body.");
    this.headers = new Headers(init.headers || (src && src.headers));
    if (this._contentType && !this.headers.has("content-type")) this.headers.set("content-type", this._contentType);
    this.signal = init.signal || (src && src.signal) || new AbortController().signal;
    this.redirect = init.redirect || (src && src.redirect) || "follow";
    this.credentials = init.credentials || "same-origin";
    this.cache = init.cache || "default";
    this.mode = init.mode || "cors";
    this.referrer = "about:client";
    this.keepalive = !!init.keepalive;
    this.integrity = init.integrity || "";
    this.duplex = "half";
    this.destination = "";
  }
  clone() {
    if (this._used) throw new TypeError("Request.clone: Body has already been consumed.");
    return new Request(this);
  }
  get [Symbol.toStringTag]() { return "Request"; }
}

function dataUrlResponse(url) {
  const m = /^data:([^,]*?)(;base64)?,(.*)$/s.exec(url);
  if (!m) throw new TypeError("fetch failed: invalid data: URL");
  const body = m[2] ? Buffer.from(decodeURIComponent(m[3]), "base64") : Buffer.from(decodeURIComponent(m[3]));
  return new Response(body, { status: 200, headers: { "content-type": m[1] || "text/plain;charset=US-ASCII" } });
}

async function fetch(input, init) {
  const req = input instanceof Request && init === undefined ? input : new Request(input, init || {});
  if (req.signal && req.signal.aborted) throw req.signal.reason;
  const url = new URL(req.url);
  if (url.protocol === "data:") return dataUrlResponse(req.url);
  if (url.protocol === "file:") {
    const fs = require("node:fs/promises");
    try {
      const data = await fs.readFile(require("node:url").fileURLToPath(url));
      const r = new Response(data, { status: 200 });
      r.url = req.url;
      return r;
    } catch (e) { throw Object.assign(new TypeError("fetch failed"), { cause: e }); }
  }
  if (url.protocol !== "http:" && url.protocol !== "https:") throw new TypeError("fetch failed: unsupported protocol " + url.protocol);
  return require("overture:http-client").request(req, url, Response, Headers);
}

module.exports = { Headers, Request, Response, fetch, Body };
