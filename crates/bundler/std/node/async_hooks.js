"use strict";
const H = __host;
const getCtx = H.getAsyncContext, setCtx = H.setAsyncContext;

const nRun = H.fn("als.run"), nExit = H.fn("als.exit"), nGet = H.fn("als.get"), nEnter = H.fn("als.enter"), nDisable = H.fn("als.disable");

class AsyncLocalStorage {
  constructor(options = {}) { this._default = options.defaultValue; this._name = options.name; this._disabled = false; }
  static bind(fn) { const ctx = getCtx(); return function (...a) { const prev = getCtx(); setCtx(ctx); try { return fn.apply(this, a); } finally { setCtx(prev); } }; }
  static snapshot() { const ctx = getCtx(); return (fn, ...a) => { const prev = getCtx(); setCtx(ctx); try { return fn(...a); } finally { setCtx(prev); } }; }
}

for (const [k, f] of [["run", nRun], ["exit", nExit], ["getStore", nGet], ["enterWith", nEnter], ["disable", nDisable]]) Object.defineProperty(AsyncLocalStorage.prototype, k, { value: f, writable: true, configurable: true, enumerable: false });

let nextId = 2;
class AsyncResource {
  constructor(type, opts = {}) {
    this._type = type; this._ctx = getCtx();
    this._id = nextId++; this._trigger = typeof opts === "number" ? opts : opts.triggerAsyncId || 1;
  }
  runInAsyncScope(fn, thisArg, ...args) { const prev = getCtx(); setCtx(this._ctx); try { return fn.apply(thisArg, args); } finally { setCtx(prev); } }
  emitDestroy() { return this; }
  asyncId() { return this._id; }
  triggerAsyncId() { return this._trigger; }
  bind(fn, thisArg) { const self = this; const f = function (...a) { return self.runInAsyncScope(fn, thisArg === undefined ? this : thisArg, ...a); }; Object.defineProperty(f, "length", { value: fn.length }); return f; }
  static bind(fn, type, thisArg) { return new AsyncResource(type || fn.name || "bound-anonymous-fn").bind(fn, thisArg); }
}

function createHook() { return { enable() { return this; }, disable() { return this; } }; }

module.exports = {
  AsyncLocalStorage, AsyncResource, createHook,
  executionAsyncId: () => 1, triggerAsyncId: () => 0, executionAsyncResource: () => ({}),
  asyncWrapProviders: Object.freeze({ NONE: 0 }),
};
