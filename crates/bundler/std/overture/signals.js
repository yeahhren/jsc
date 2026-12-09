"use strict";

let active = null;
let batchDepth = 0;
const pending = new Set();

class Signal {
  #value;
  #subs = new Set();
  #equals;
  constructor(value, equals = Object.is) { this.#value = value; this.#equals = equals; }
  get value() {
    if (active) { this.#subs.add(active); active.deps.add(this); }
    return this.#value;
  }
  set value(next) {
    if (this.#equals(this.#value, next)) return;
    this.#value = next;
    for (const sub of [...this.#subs]) sub.notify();
  }
  peek() { return this.#value; }
  update(fn) { this.value = fn(this.#value); }
  subscribe(fn) { return effect(() => fn(this.value)); }
  _unsubscribe(sub) { this.#subs.delete(sub); }
  toString() { return String(this.#value); }
  toJSON() { return this.#value; }
}

class Computation {
  constructor(fn, lazy) {
    this.fn = fn;
    this.deps = new Set();
    this.dirty = true;
    this.lazy = lazy;
    this.disposed = false;
    this.cleanup = undefined;
    this.listeners = new Set();
  }
  clear() {
    for (const d of this.deps) d._unsubscribe(this);
    this.deps.clear();
  }
  run() {
    if (this.disposed) return;
    this.clear();
    const prev = active;
    active = this;
    try { this.result = this.fn(); this.dirty = false; } finally { active = prev; }
  }
  notify() {
    if (this.disposed) return;
    this.dirty = true;
    if (this.lazy) { for (const l of [...this.listeners]) l.notify(); return; }
    if (batchDepth > 0) pending.add(this); else this.flush();
  }
  flush() {
    if (typeof this.cleanup === "function") { const c = this.cleanup; this.cleanup = undefined; c(); }
    this.run();
    if (typeof this.result === "function") this.cleanup = this.result;
  }
}

function signal(initial, equals) { return new Signal(initial, equals); }

function computed(fn) {
  const c = new Computation(fn, true);
  const node = new Signal(undefined);
  Object.defineProperty(node, "value", {
    get() {
      if (c.dirty) c.run();
      if (active) { c.listeners.add(active); active.deps.add({ _unsubscribe: () => c.listeners.delete(active) }); }
      return c.result;
    },
    set() { throw new TypeError("Cannot assign to a computed signal"); },
  });
  node.peek = () => { if (c.dirty) c.run(); return c.result; };
  return node;
}

function effect(fn) {
  const c = new Computation(fn, false);
  c.flush();
  const dispose = () => {
    c.disposed = true;
    c.clear();
    pending.delete(c);
    if (typeof c.cleanup === "function") { const cl = c.cleanup; c.cleanup = undefined; cl(); }
  };
  dispose.run = () => c.flush();
  return dispose;
}

function batch(fn) {
  batchDepth++;
  try { return fn(); } finally {
    batchDepth--;
    if (batchDepth === 0) {
      const queued = [...pending];
      pending.clear();
      for (const c of queued) if (c.dirty) c.flush();
    }
  }
}

function untracked(fn) {
  const prev = active;
  active = null;
  try { return fn(); } finally { active = prev; }
}

function store(initial) {
  const sigs = new Map();
  const get = (k) => { let s = sigs.get(k); if (!s) { s = signal(initial[k]); sigs.set(k, s); } return s; };
  return new Proxy(initial, {
    get(t, k) { return typeof k === "symbol" ? t[k] : get(k).value; },
    set(t, k, v) { t[k] = v; get(k).value = v; return true; },
    deleteProperty(t, k) { delete t[k]; get(k).value = undefined; return true; },
  });
}

module.exports = { signal, computed, effect, batch, untracked, store };
