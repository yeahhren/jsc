"use strict";
const { TextEncoder, TextDecoder } = require("node:util");
const { ReadableStream } = require("overture:streams");

const enc = new TextEncoder();

function toBytes(part) {
  if (typeof part === "string") return enc.encode(part);
  if (part instanceof Blob) return part._bytes;
  if (part instanceof ArrayBuffer) return new Uint8Array(part.slice(0));
  if (ArrayBuffer.isView(part)) return new Uint8Array(part.buffer.slice(part.byteOffset, part.byteOffset + part.byteLength));
  return enc.encode(String(part));
}

function normalizeType(t) {
  t = t === undefined ? "" : String(t);
  return /^[\x20-\x7e]*$/.test(t) ? t.toLowerCase() : "";
}

class Blob {
  constructor(parts = [], options = {}) {
    const chunks = [];
    let total = 0;
    for (const p of parts) { const b = toBytes(p); chunks.push(b); total += b.length; }
    const out = new Uint8Array(total);
    let o = 0;
    for (const c of chunks) { out.set(c, o); o += c.length; }
    this._bytes = out;
    this._type = normalizeType(options.type);
  }
  get size() { return this._bytes.length; }
  get type() { return this._type; }
  slice(start = 0, end = this.size, type = "") {
    const n = this.size;
    start = start < 0 ? Math.max(n + start, 0) : Math.min(start, n);
    end = end < 0 ? Math.max(n + end, 0) : Math.min(end, n);
    const b = new Blob([], { type });
    b._bytes = this._bytes.slice(start, Math.max(start, end));
    return b;
  }
  async text() { return new TextDecoder().decode(this._bytes); }
  async arrayBuffer() { return this._bytes.buffer.slice(this._bytes.byteOffset, this._bytes.byteOffset + this._bytes.byteLength); }
  async bytes() { return this._bytes.slice(); }
  async json() { return JSON.parse(await this.text()); }
  stream() {
    const bytes = this._bytes;
    let done = false;
    return new ReadableStream({ pull(c) { if (!done && bytes.length) c.enqueue(bytes.slice()); done = true; c.close(); } });
  }
  get [Symbol.toStringTag]() { return "Blob"; }
}

class File extends Blob {
  constructor(parts, name, options = {}) {
    super(parts, options);
    this._name = String(name);
    this._lastModified = options.lastModified === undefined ? Date.now() : Number(options.lastModified);
  }
  get name() { return this._name; }
  get lastModified() { return this._lastModified; }
  get webkitRelativePath() { return ""; }
  get [Symbol.toStringTag]() { return "File"; }
}

class FormData {
  #entries = [];
  append(name, value, filename) { this.#entries.push([String(name), FormData.#coerce(value, filename)]); }
  set(name, value, filename) {
    name = String(name);
    const v = FormData.#coerce(value, filename);
    const i = this.#entries.findIndex((e) => e[0] === name);
    if (i < 0) { this.#entries.push([name, v]); return; }
    this.#entries[i] = [name, v];
    this.#entries = this.#entries.filter((e, j) => j <= i || e[0] !== name);
  }
  get(name) { const e = this.#entries.find((x) => x[0] === String(name)); return e ? e[1] : null; }
  getAll(name) { return this.#entries.filter((x) => x[0] === String(name)).map((x) => x[1]); }
  has(name) { return this.#entries.some((x) => x[0] === String(name)); }
  delete(name) { this.#entries = this.#entries.filter((x) => x[0] !== String(name)); }
  forEach(cb, thisArg) { for (const [k, v] of this.#entries) cb.call(thisArg, v, k, this); }
  *entries() { for (const e of this.#entries) yield [e[0], e[1]]; }
  *keys() { for (const e of this.#entries) yield e[0]; }
  *values() { for (const e of this.#entries) yield e[1]; }
  [Symbol.iterator]() { return this.entries(); }
  get [Symbol.toStringTag]() { return "FormData"; }
  static #coerce(value, filename) {
    if (value instanceof Blob) {
      if (value instanceof File && filename === undefined) return value;
      return new File([value], filename === undefined ? "blob" : String(filename), { type: value.type });
    }
    return String(value);
  }
  _encode() {
    const boundary = "----OvertureFormBoundary" + Math.random().toString(16).slice(2).padEnd(12, "0") + Date.now().toString(16);
    const parts = [];
    const esc = (s) => String(s).replace(/\r/g, "%0D").replace(/\n/g, "%0A").replace(/"/g, "%22");
    for (const [k, v] of this.#entries) {
      if (typeof v === "string") parts.push("--" + boundary + '\r\nContent-Disposition: form-data; name="' + esc(k) + '"\r\n\r\n', v.replace(/\r?\n/g, "\r\n"), "\r\n");
      else parts.push("--" + boundary + '\r\nContent-Disposition: form-data; name="' + esc(k) + '"; filename="' + esc(v.name) + '"\r\nContent-Type: ' + (v.type || "application/octet-stream") + "\r\n\r\n", v, "\r\n");
    }
    parts.push("--" + boundary + "--\r\n");
    return { blob: new Blob(parts), boundary };
  }
}

module.exports = { Blob, File, FormData };
