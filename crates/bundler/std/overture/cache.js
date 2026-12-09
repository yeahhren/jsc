"use strict";

class LRUCache {
  #max;
  #ttl;
  #maxSize;
  #sizeOf;
  #size = 0;
  #map = new Map();
  #onEvict;
  hits = 0;
  misses = 0;

  constructor({ max = Infinity, ttl = Infinity, maxSize = Infinity, sizeOf = () => 1, onEvict } = {}) {
    this.#max = max;
    this.#ttl = ttl;
    this.#maxSize = maxSize;
    this.#sizeOf = sizeOf;
    this.#onEvict = onEvict;
  }

  get size() { return this.#map.size; }
  get weight() { return this.#size; }

  #expired(entry) { return entry.expires <= Date.now(); }

  #drop(key, reason) {
    const entry = this.#map.get(key);
    if (!entry) return false;
    this.#map.delete(key);
    this.#size -= entry.weight;
    if (this.#onEvict) this.#onEvict(key, entry.value, reason);
    return true;
  }

  get(key) {
    const entry = this.#map.get(key);
    if (!entry) { this.misses++; return undefined; }
    if (this.#expired(entry)) { this.#drop(key, "expired"); this.misses++; return undefined; }
    this.#map.delete(key);
    this.#map.set(key, entry);
    this.hits++;
    return entry.value;
  }

  peek(key) {
    const entry = this.#map.get(key);
    return entry && !this.#expired(entry) ? entry.value : undefined;
  }

  has(key) {
    const entry = this.#map.get(key);
    return !!entry && !this.#expired(entry);
  }

  set(key, value, { ttl = this.#ttl } = {}) {
    const weight = this.#sizeOf(value, key);
    if (weight > this.#maxSize) { this.delete(key); return this; }
    if (this.#map.has(key)) { const old = this.#map.get(key); this.#map.delete(key); this.#size -= old.weight; }
    this.#map.set(key, { value, weight, expires: ttl === Infinity ? Infinity : Date.now() + ttl });
    this.#size += weight;
    while (this.#map.size > this.#max || this.#size > this.#maxSize) {
      const oldest = this.#map.keys().next().value;
      this.#drop(oldest, "evicted");
    }
    return this;
  }

  delete(key) { return this.#drop(key, "deleted"); }

  clear() {
    for (const key of [...this.#map.keys()]) this.#drop(key, "deleted");
  }

  prune() {
    let n = 0;
    for (const [key, entry] of [...this.#map]) if (this.#expired(entry) && this.#drop(key, "expired")) n++;
    return n;
  }

  async fetch(key, loader) {
    if (this.has(key)) return this.get(key);
    const pending = this.#pending ??= new Map();
    if (pending.has(key)) return pending.get(key);
    const p = Promise.resolve().then(() => loader(key)).then((v) => { this.set(key, v); return v; }).finally(() => pending.delete(key));
    pending.set(key, p);
    return p;
  }
  #pending;

  *keys() { for (const [k, e] of [...this.#map].reverse()) if (!this.#expired(e)) yield k; }
  *values() { for (const [, e] of [...this.#map].reverse()) if (!this.#expired(e)) yield e.value; }
  *entries() { for (const [k, e] of [...this.#map].reverse()) if (!this.#expired(e)) yield [k, e.value]; }
  [Symbol.iterator]() { return this.entries(); }
}

module.exports = { LRUCache };
