"use strict";
const fs = require("node:fs");
const path = require("node:path");

class KV {
  #file;
  #data = new Map();
  #dirty = false;
  #timer = null;
  #flushMs;

  constructor(file, { flushMs = 50 } = {}) {
    this.#file = path.resolve(file);
    this.#flushMs = flushMs;
    this.#load();
  }

  #load() {
    let text;
    try { text = fs.readFileSync(this.#file, "utf8"); } catch (e) { if (e.code === "ENOENT") return; throw e; }
    if (!text.trim()) return;
    const parsed = JSON.parse(text);
    const now = Date.now();
    for (const [k, rec] of Object.entries(parsed)) if (rec.e === undefined || rec.e > now) this.#data.set(k, rec);
  }

  #touch() {
    this.#dirty = true;
    if (this.#flushMs < 0 || this.#timer) return;
    this.#timer = setTimeout(() => { this.#timer = null; this.flush(); }, this.#flushMs);
    if (this.#timer.unref) this.#timer.unref();
  }

  get size() { this.#sweep(); return this.#data.size; }

  #sweep() {
    const now = Date.now();
    for (const [k, rec] of this.#data) if (rec.e !== undefined && rec.e <= now) { this.#data.delete(k); this.#dirty = true; }
  }

  get(key, fallback) {
    const rec = this.#data.get(key);
    if (!rec) return fallback;
    if (rec.e !== undefined && rec.e <= Date.now()) { this.#data.delete(key); this.#touch(); return fallback; }
    return structuredClone(rec.v);
  }

  has(key) { return this.get(key, undefined) !== undefined || (this.#data.has(key) && this.#data.get(key).v === undefined); }

  set(key, value, { ttl } = {}) {
    if (typeof key !== "string") throw new TypeError("KV keys must be strings");
    JSON.stringify(value);
    this.#data.set(key, { v: structuredClone(value), ...(ttl ? { e: Date.now() + ttl } : {}) });
    this.#touch();
    return this;
  }

  delete(key) {
    const had = this.#data.delete(key);
    if (had) this.#touch();
    return had;
  }

  update(key, fn, initial) {
    const next = fn(this.get(key, initial));
    this.set(key, next);
    return next;
  }

  incr(key, by = 1) { return this.update(key, (v) => v + by, 0); }

  *keys(prefix = "") {
    this.#sweep();
    for (const k of [...this.#data.keys()].sort()) if (k.startsWith(prefix)) yield k;
  }

  *entries(prefix = "") { for (const k of this.keys(prefix)) yield [k, this.get(k)]; }

  clear() { this.#data.clear(); this.#touch(); }

  flush() {
    if (this.#timer) { clearTimeout(this.#timer); this.#timer = null; }
    if (!this.#dirty) return;
    this.#sweep();
    const obj = {};
    for (const [k, rec] of this.#data) obj[k] = rec;
    fs.mkdirSync(path.dirname(this.#file), { recursive: true });
    const tmp = this.#file + "." + process.pid + ".tmp";
    fs.writeFileSync(tmp, JSON.stringify(obj));
    fs.renameSync(tmp, this.#file);
    this.#dirty = false;
  }

  close() { this.flush(); }
}

function open(file, options) { return new KV(file, options); }

module.exports = { KV, open };
