"use strict";

class DOMException extends Error {
  constructor(message = "", name = "Error") {
    super(message);
    Object.defineProperty(this, "name", { value: typeof name === "object" ? name.name : name, configurable: true, writable: true });
    const codes = { IndexSizeError: 1, NotFoundError: 8, NotSupportedError: 9, InvalidStateError: 11, SyntaxError: 12, InvalidAccessError: 15, TimeoutError: 23, DataCloneError: 25, AbortError: 20 };
    this.code = codes[this.name] || 0;
  }
}

class Event {
  #type; #cancelable; #bubbles; #composed; #defaultPrevented = false; #stop = false; #timeStamp;
  constructor(type, init = {}) {
    if (arguments.length === 0) throw Object.assign(new TypeError('The "type" argument must be specified'), { code: "ERR_MISSING_ARGS" });
    this.#type = String(type);
    this.#cancelable = !!init.cancelable;
    this.#bubbles = !!init.bubbles;
    this.#composed = !!init.composed;
    this.#timeStamp = performance.now();
    this.target = null; this.currentTarget = null; this.srcElement = null; this.eventPhase = 0; this.isTrusted = false;
  }
  get type() { return this.#type; }
  get cancelable() { return this.#cancelable; }
  get bubbles() { return this.#bubbles; }
  get composed() { return this.#composed; }
  get defaultPrevented() { return this.#cancelable && this.#defaultPrevented; }
  get timeStamp() { return this.#timeStamp; }
  get returnValue() { return !this.defaultPrevented; }
  get cancelBubble() { return this.#stop; }
  preventDefault() { this.#defaultPrevented = true; }
  stopPropagation() { this.#stop = true; }
  stopImmediatePropagation() { this.#stop = true; this._stopImmediate = true; }
  composedPath() { return this.currentTarget ? [this.currentTarget] : []; }
}
Event.NONE = 0; Event.CAPTURING_PHASE = 1; Event.AT_TARGET = 2; Event.BUBBLING_PHASE = 3;

class CustomEvent extends Event {
  #detail;
  constructor(type, init = {}) { super(type, init); this.#detail = init.detail === undefined ? null : init.detail; }
  get detail() { return this.#detail; }
}

class EventTarget {
  #listeners = new Map();
  addEventListener(type, listener, options) {
    if (listener == null) return;
    const once = typeof options === "object" && options !== null && !!options.once;
    const signal = typeof options === "object" && options !== null ? options.signal : undefined;
    if (signal && signal.aborted) return;
    let list = this.#listeners.get(type);
    if (!list) this.#listeners.set(type, (list = []));
    if (list.some((l) => l.listener === listener)) return;
    const rec = { listener, once };
    list.push(rec);
    if (signal) signal.addEventListener("abort", () => this.removeEventListener(type, listener), { once: true });
  }
  removeEventListener(type, listener) {
    const list = this.#listeners.get(type);
    if (!list) return;
    const i = list.findIndex((l) => l.listener === listener);
    if (i >= 0) list.splice(i, 1);
  }
  dispatchEvent(event) {
    if (!(event instanceof Event)) throw Object.assign(new TypeError('The "event" argument must be an instance of Event. Received ' + typeof event), { code: "ERR_INVALID_ARG_TYPE" });
    const list = this.#listeners.get(event.type);
    event.target = this;
    event.currentTarget = this;
    if (list) {
      for (const rec of list.slice()) {
        if (rec.once) this.removeEventListener(event.type, rec.listener);
        try {
          if (typeof rec.listener === "function") rec.listener.call(this, event);
          else if (rec.listener && typeof rec.listener.handleEvent === "function") rec.listener.handleEvent(event);
        } catch (e) {
          queueMicrotask(() => { throw e; });
        }
        if (event._stopImmediate) break;
      }
    }
    const h = this["on" + event.type];
    if (typeof h === "function" && !(list && list.some((l) => l.listener === h))) h.call(this, event);
    event.currentTarget = null;
    return !event.defaultPrevented;
  }
}

class AbortSignal extends EventTarget {
  #aborted = false;
  #reason = undefined;
  constructor(key) { super(); if (key !== AbortSignal._key) throw Object.assign(new TypeError("Illegal constructor"), { code: "ERR_ILLEGAL_CONSTRUCTOR" }); this.onabort = null; }
  get aborted() { return this.#aborted; }
  get reason() { return this.#reason; }
  throwIfAborted() { if (this.#aborted) throw this.#reason; }
  static _abort(sig, reason) {
    if (sig.#aborted) return;
    sig.#aborted = true;
    sig.#reason = reason === undefined ? new DOMException("This operation was aborted", "AbortError") : reason;
    sig.dispatchEvent(new Event("abort"));
  }
  static abort(reason) { const s = new AbortSignal(AbortSignal._key); AbortSignal._abort(s, reason); return s; }
  static timeout(ms) {
    const s = new AbortSignal(AbortSignal._key);
    const t = setTimeout(() => AbortSignal._abort(s, new DOMException("The operation was aborted due to timeout", "TimeoutError")), ms);
    if (t.unref) t.unref();
    return s;
  }
  static any(signals) {
    const s = new AbortSignal(AbortSignal._key);
    for (const x of signals) {
      if (x.aborted) { AbortSignal._abort(s, x.reason); return s; }
      x.addEventListener("abort", () => AbortSignal._abort(s, x.reason), { once: true });
    }
    return s;
  }
}
AbortSignal._key = Symbol("key");
class AbortController {
  #signal = new AbortSignal(AbortSignal._key);
  get signal() { return this.#signal; }
  abort(reason) { AbortSignal._abort(this.#signal, reason); }
}

const uncloneableOp = __host.fn("web.uncloneable");
const transferableOp = __host.fn("buffer.transferable");
const isObj = (v) => v !== null && (typeof v === "object" || typeof v === "function");
const argErr = (m) => Object.assign(new TypeError(m), { code: "ERR_INVALID_ARG_TYPE" });
function checkTransfer(list, ok) {
  const seen = [];
  for (const x of list) {
    const st = transferableOp(x, false);
    if (st === 0) {
      if (ok && ok(x)) continue;
      throw new DOMException("Found invalid value in transferList.", "DataCloneError");
    }
    if (st !== 1) throw new DOMException("Cannot transfer object of unsupported type.", "DataCloneError");
    if (seen.includes(x)) throw new DOMException("Transfer list contains duplicate ArrayBuffer", "DataCloneError");
    seen.push(x);
  }
  return seen;
}
function detachAll(bufs) {
  for (const x of bufs) transferableOp(x, true);
}
function transferOption(options) {
  if (options === undefined || options === null) return [];
  if (!isObj(options)) throw argErr("Failed to execute 'structuredClone': Options cannot be converted to a dictionary");
  const t = options.transfer;
  if (t === undefined) return [];
  if (!isObj(t) || typeof t[Symbol.iterator] !== "function") throw argErr("Failed to execute 'structuredClone': transfer in Options cannot be converted to sequence.");
  const list = [];
  for (const x of t) {
    if (!isObj(x)) throw argErr("Failed to execute 'structuredClone': transfer in Options[" + list.length + "] is not an object.");
    list.push(x);
  }
  return list;
}
__host.fn("web.setCloneSlow")(function structuredCloneSlow(value, options) {
  const list = transferOption(options);
  if (list.length) {
    const bufs = checkTransfer(list);
    const moved = new Map();
    for (const b of bufs) moved.set(b, b.slice(0));
    const r = cloneWith(value, moved);
    detachAll(bufs);
    return r;
  }
  return cloneWith(value, null);
});
const structuredClone = __host.fn("web.structuredClone");
const urlKind = __host.fn("url.kind");
function cloneWith(value, moved) {
  const seen = new Map();
  if (moved) for (const [k, v] of moved) seen.set(k, v);
  const clone = (v) => {
    if (typeof v === "function") throw new DOMException(String(v) + " could not be cloned.", "DataCloneError");
    if (typeof v === "symbol") throw new DOMException(String(v) + " could not be cloned.", "DataCloneError");
    if (v === null || typeof v !== "object") return v;
    if (seen.has(v)) return seen.get(v);
    if (urlKind(v) !== 0) throw new DOMException("Cannot clone object of unsupported type.", "DataCloneError");
    const bad = uncloneableOp(v);
    if (bad !== undefined) throw new DOMException(bad + " could not be cloned.", "DataCloneError");
    let out;
    if (v instanceof Date) out = new Date(v.getTime());
    else if (v instanceof RegExp) out = new RegExp(v.source, v.flags);
    else if (v instanceof Map) { out = new Map(); seen.set(v, out); for (const [k, x] of v) out.set(clone(k), clone(x)); return out; }
    else if (v instanceof Set) { out = new Set(); seen.set(v, out); for (const x of v) out.add(clone(x)); return out; }
    else if (v instanceof ArrayBuffer) out = v.slice(0);
    else if (ArrayBuffer.isView(v) && moved && moved.has(v.buffer)) { const C = v.constructor === Buffer ? Uint8Array : v.constructor; const m = moved.get(v.buffer); out = v instanceof DataView ? new DataView(m, v.byteOffset, v.byteLength) : new C(m, v.byteOffset, v.length); }
    else if (ArrayBuffer.isView(v)) { const C = v.constructor === Buffer ? Uint8Array : v.constructor; out = v instanceof DataView ? new DataView(v.buffer.slice(0), v.byteOffset, v.byteLength) : new C(v); }
    else if (v instanceof Error) { out = new (globalThis[v.name] || Error)(v.message); seen.set(v, out); if (v.stack) out.stack = v.stack; if ("cause" in v) out.cause = clone(v.cause); return out; }
    else if (v instanceof Boolean || v instanceof Number || v instanceof String) out = Object(v.valueOf());
    else if (Array.isArray(v)) { out = new Array(v.length); seen.set(v, out); for (const k of Object.keys(v)) out[k] = clone(v[k]); return out; }
    else { out = {}; seen.set(v, out); for (const k of Object.keys(v)) out[k] = clone(v[k]); return out; }
    seen.set(v, out);
    return out;
  };
  return clone(value);
}

class BroadcastChannel extends EventTarget { constructor(name) { super(); this.name = name; } postMessage() {} close() {} }

module.exports = { DOMException, Event, CustomEvent, EventTarget, AbortSignal, AbortController, structuredClone, BroadcastChannel };
Object.defineProperty(module.exports, "__transfer", { value: { checkTransfer, detachAll } });
