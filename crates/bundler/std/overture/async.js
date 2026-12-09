"use strict";

const sleep = (ms, signal) => new Promise((resolve, reject) => {
  if (signal && signal.aborted) return reject(abortError(signal));
  const t = setTimeout(() => { if (signal) signal.removeEventListener("abort", onAbort); resolve(); }, ms);
  function onAbort() { clearTimeout(t); reject(abortError(signal)); }
  if (signal) signal.addEventListener("abort", onAbort, { once: true });
});

function abortError(signal) {
  if (signal && signal.reason instanceof Error) return signal.reason;
  const e = new Error("The operation was aborted");
  e.name = "AbortError";
  e.code = "ABORT_ERR";
  return e;
}

function deferred() {
  let resolve, reject;
  const promise = new Promise((a, b) => { resolve = a; reject = b; });
  return { promise, resolve, reject };
}

class TimeoutError extends Error {
  constructor(ms) { super("Timed out after " + ms + "ms"); this.name = "TimeoutError"; this.code = "ETIMEDOUT"; }
}

function timeout(promise, ms, fallback) {
  let t;
  const timer = new Promise((_, reject) => { t = setTimeout(() => reject(new TimeoutError(ms)), ms); });
  return Promise.race([Promise.resolve(promise), timer]).finally(() => clearTimeout(t)).catch((e) => {
    if (fallback !== undefined && e instanceof TimeoutError) return typeof fallback === "function" ? fallback() : fallback;
    throw e;
  });
}

class Semaphore {
  #permits;
  #queue = [];
  constructor(permits = 1) {
    if (!Number.isInteger(permits) || permits < 1) throw new RangeError("permits must be a positive integer");
    this.#permits = permits;
  }
  get available() { return this.#permits; }
  get waiting() { return this.#queue.length; }
  acquire() {
    if (this.#permits > 0) { this.#permits--; return Promise.resolve(this.#releaser()); }
    return new Promise((resolve) => this.#queue.push(resolve)).then(() => this.#releaser());
  }
  #releaser() {
    let done = false;
    return () => { if (done) return; done = true; this.#release(); };
  }
  #release() {
    const next = this.#queue.shift();
    if (next) next(); else this.#permits++;
  }
  async run(fn) {
    const release = await this.acquire();
    try { return await fn(); } finally { release(); }
  }
}

class Mutex extends Semaphore {
  constructor() { super(1); }
}

function limit(concurrency) {
  const sem = new Semaphore(concurrency);
  const run = (fn, ...args) => sem.run(() => fn(...args));
  Object.defineProperties(run, {
    active: { get: () => concurrency - sem.available },
    pending: { get: () => sem.waiting },
  });
  return run;
}

async function map(items, fn, { concurrency = Infinity, signal } = {}) {
  const list = Array.from(items);
  const out = new Array(list.length);
  let next = 0;
  let failed = false;
  const workers = Math.min(list.length, concurrency === Infinity ? list.length : concurrency);
  async function worker() {
    while (!failed) {
      if (signal && signal.aborted) throw abortError(signal);
      const i = next++;
      if (i >= list.length) return;
      try { out[i] = await fn(list[i], i); } catch (e) { failed = true; throw e; }
    }
  }
  await Promise.all(Array.from({ length: workers }, worker));
  return out;
}

async function filter(items, fn, opts) {
  const keep = await map(items, fn, opts);
  return Array.from(items).filter((_, i) => keep[i]);
}

async function retry(fn, { retries = 3, delay = 100, factor = 2, maxDelay = 30000, jitter = true, signal, shouldRetry } = {}) {
  let attempt = 0;
  for (;;) {
    if (signal && signal.aborted) throw abortError(signal);
    try {
      return await fn(attempt);
    } catch (e) {
      if (attempt >= retries || (shouldRetry && !shouldRetry(e, attempt))) throw e;
      let wait = Math.min(maxDelay, delay * Math.pow(factor, attempt));
      if (jitter) wait = Math.round(wait * (0.5 + Math.random() / 2));
      attempt++;
      await sleep(wait, signal);
    }
  }
}

function debounce(fn, ms, { leading = false } = {}) {
  let timer = null;
  let lastArgs;
  let lastThis;
  const debounced = function (...args) {
    lastArgs = args;
    lastThis = this;
    const callNow = leading && timer === null;
    if (timer !== null) clearTimeout(timer);
    timer = setTimeout(() => {
      timer = null;
      if (!leading) fn.apply(lastThis, lastArgs);
    }, ms);
    if (callNow) return fn.apply(this, args);
  };
  debounced.cancel = () => { if (timer !== null) clearTimeout(timer); timer = null; };
  debounced.flush = () => {
    if (timer === null) return;
    clearTimeout(timer);
    timer = null;
    return fn.apply(lastThis, lastArgs);
  };
  return debounced;
}

function throttle(fn, ms) {
  let last = -Infinity;
  let timer = null;
  let pending;
  const throttled = function (...args) {
    const now = Date.now();
    const remaining = ms - (now - last);
    if (remaining <= 0) {
      if (timer !== null) { clearTimeout(timer); timer = null; }
      last = now;
      return fn.apply(this, args);
    }
    pending = [this, args];
    if (timer === null) {
      timer = setTimeout(() => {
        timer = null;
        last = Date.now();
        const [t, a] = pending;
        fn.apply(t, a);
      }, remaining);
    }
  };
  throttled.cancel = () => { if (timer !== null) clearTimeout(timer); timer = null; };
  return throttled;
}

function memoize(fn, { key = (...a) => JSON.stringify(a), ttl = Infinity } = {}) {
  const cache = new Map();
  const wrapped = function (...args) {
    const k = key(...args);
    const hit = cache.get(k);
    if (hit && hit.expires > Date.now()) return hit.value;
    const value = fn.apply(this, args);
    cache.set(k, { value, expires: ttl === Infinity ? Infinity : Date.now() + ttl });
    if (value && typeof value.then === "function") value.catch(() => { if (cache.get(k) && cache.get(k).value === value) cache.delete(k); });
    return value;
  };
  wrapped.clear = () => cache.clear();
  return wrapped;
}

class Channel {
  #buffer = [];
  #takers = [];
  #closed = false;
  #capacity;
  #putters = [];
  constructor(capacity = Infinity) { this.#capacity = capacity; }
  get closed() { return this.#closed; }
  get size() { return this.#buffer.length; }
  async send(value) {
    if (this.#closed) throw new Error("send on closed channel");
    const taker = this.#takers.shift();
    if (taker) { taker({ value, done: false }); return; }
    if (this.#buffer.length < this.#capacity) { this.#buffer.push(value); return; }
    await new Promise((resolve) => this.#putters.push(() => { this.#buffer.push(value); resolve(); }));
  }
  async receive() {
    if (this.#buffer.length) {
      const value = this.#buffer.shift();
      const putter = this.#putters.shift();
      if (putter) putter();
      return { value, done: false };
    }
    if (this.#closed) return { value: undefined, done: true };
    return new Promise((resolve) => this.#takers.push(resolve));
  }
  close() {
    this.#closed = true;
    for (const t of this.#takers.splice(0)) t({ value: undefined, done: true });
  }
  [Symbol.asyncIterator]() {
    return { next: () => this.receive(), return: async () => { this.close(); return { done: true, value: undefined }; } };
  }
}

class Queue {
  #sem;
  #idle = [];
  #running = 0;
  #waiting = 0;
  constructor({ concurrency = 1 } = {}) { this.#sem = new Semaphore(concurrency); }
  get size() { return this.#waiting; }
  get running() { return this.#running; }
  add(fn) {
    this.#waiting++;
    return this.#sem.run(async () => {
      this.#waiting--;
      this.#running++;
      try { return await fn(); } finally {
        this.#running--;
        if (this.#running === 0 && this.#waiting === 0) for (const r of this.#idle.splice(0)) r();
      }
    });
  }
  onIdle() {
    if (this.#running === 0 && this.#waiting === 0) return Promise.resolve();
    return new Promise((resolve) => this.#idle.push(resolve));
  }
}

async function settle(promises) {
  const results = await Promise.allSettled(promises);
  return {
    values: results.filter((r) => r.status === "fulfilled").map((r) => r.value),
    errors: results.filter((r) => r.status === "rejected").map((r) => r.reason),
  };
}

async function* batch(iterable, size) {
  let chunk = [];
  for await (const item of iterable) {
    chunk.push(item);
    if (chunk.length >= size) { yield chunk; chunk = []; }
  }
  if (chunk.length) yield chunk;
}

module.exports = { sleep, deferred, timeout, TimeoutError, Semaphore, Mutex, limit, map, filter, retry, debounce, throttle, memoize, Channel, Queue, settle, batch };
