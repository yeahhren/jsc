"use strict";

const kCapture = Symbol("kCapture");
const errorMonitor = Symbol("events.errorMonitor");
const captureRejectionSymbol = Symbol.for("nodejs.rejection");

function checkListener(listener) {
  if (typeof listener !== "function") {
    const e = new TypeError('The "listener" argument must be of type function. Received ' + (listener === null ? "null" : typeof listener === "object" ? "an instance of " + (listener.constructor && listener.constructor.name) : "type " + typeof listener + " (" + String(listener) + ")"));
    e.code = "ERR_INVALID_ARG_TYPE";
    throw e;
  }
}

const N = __host.fn;
const setup = N("events.setup");
const initNative = N("events.init");
const kShapeMode = N("events.shapeKey")();

function withAdded(list, listener, prepend) {
  const n = list.length;
  const out = new Array(n + 1);
  if (prepend) { out[0] = listener; for (let i = 0; i < n; i++) out[i + 1] = list[i]; }
  else { for (let i = 0; i < n; i++) out[i] = list[i]; out[n] = listener; }
  if (list.warned) out.warned = true;
  return out;
}

function withRemoved(list, position) {
  const n = list.length;
  const out = new Array(n - 1);
  for (let i = 0, j = 0; i < n; i++) if (i !== position) out[j++] = list[i];
  if (list.warned) out.warned = true;
  return out;
}

function EventEmitter(opts) {
  const f = EventEmitter.init;
  if (f === init) initNative(this, opts);
  else f.call(this, opts);
}

EventEmitter.prototype._events = undefined;
EventEmitter.prototype._eventsCount = 0;
EventEmitter.prototype._maxListeners = undefined;
EventEmitter.defaultMaxListeners = 10;
EventEmitter.errorMonitor = errorMonitor;
EventEmitter.captureRejectionSymbol = captureRejectionSymbol;

function initSlow(opts) {
  if (this._events === undefined || this._events === Object.getPrototypeOf(this)._events) {
    this._events = Object.create(null);
    this._eventsCount = 0;
  }
  this._maxListeners = this._maxListeners || undefined;
  if (opts && opts.captureRejections) this[kCapture] = true;
}
const init = function (opts) { initNative(this, opts); };
EventEmitter.init = init;
setup("init", initSlow);
setup("EventEmitter", EventEmitter);

function _getMaxListeners(that) {
  return that._maxListeners === undefined ? EventEmitter.defaultMaxListeners : that._maxListeners;
}

EventEmitter.prototype.setMaxListeners = function setMaxListeners(n) {
  if (typeof n !== "number" || n < 0 || Number.isNaN(n)) {
    const e = new RangeError('The value of "n" is out of range. It must be a non-negative number. Received ' + String(n));
    e.code = "ERR_OUT_OF_RANGE";
    throw e;
  }
  this._maxListeners = n;
  return this;
};

EventEmitter.prototype.getMaxListeners = function getMaxListeners() {
  return this._maxListeners === undefined ? EventEmitter.defaultMaxListeners : this._maxListeners;
};

function emitSlow(type, ...args) {
  let doError = type === "error";
  const events = this._events;
  if (events !== undefined) {
    if (doError && events[errorMonitor] !== undefined) this.emit(errorMonitor, ...args);
    doError = doError && events.error === undefined;
  } else if (!doError) return false;
  if (doError) {
    let er;
    if (args.length > 0) er = args[0];
    if (er instanceof Error) throw er;
    let stringifiedEr;
    try { stringifiedEr = __host.inspect(er); } catch { stringifiedEr = er; }
    const err = new Error("Unhandled error. (" + stringifiedEr + ")");
    err.code = "ERR_UNHANDLED_ERROR";
    err.context = er;
    throw err;
  }
  const handler = events[type];
  if (handler === undefined) return false;
  if (typeof handler === "function") {
    const result = Reflect.apply(handler, this, args);
    if (result !== undefined && result !== null && this[kCapture]) addCatch(this, result, type, args);
  } else {
    const listeners = handler;
    for (let i = 0; i < listeners.length; ++i) {
      const result = Reflect.apply(listeners[i], this, args);
      if (result !== undefined && result !== null && this[kCapture]) addCatch(this, result, type, args);
    }
  }
  return true;
}

function afterResult(that, result, type, ...args) {
  if (that[kCapture]) addCatch(that, result, type, args);
}

setup("emit", emitSlow);
setup("afterResult", afterResult);
setup("kCapture", kCapture);
EventEmitter.prototype.emit = N("events.emit");

function addCatch(that, promise, type, args) {
  try {
    const then = promise.then;
    if (typeof then === "function") {
      then.call(promise, undefined, function (err) {
        process.nextTick(() => {
          if (typeof that[captureRejectionSymbol] === "function") that[captureRejectionSymbol](err, type, ...args);
          else {
            const prev = that[kCapture];
            try { that[kCapture] = false; that.emit("error", err); } finally { that[kCapture] = prev; }
          }
        });
      });
    }
  } catch (err) {
    that.emit("error", err);
  }
}

function addListenerSlow(target, type, listener, prepend) {
  checkListener(listener);
  let events = target._events;
  let existing;
  if (events === undefined) {
    events = target._events = Object.create(null);
    target._eventsCount = 0;
  } else {
    if (events.newListener !== undefined) {
      target.emit("newListener", type, listener.listener ? listener.listener : listener);
      events = target._events;
    }
    existing = events[type];
  }
  if (existing === undefined) {
    events[type] = listener;
    ++target._eventsCount;
  } else {
    if (typeof existing === "function") existing = events[type] = prepend ? [listener, existing] : [existing, listener];
    else existing = events[type] = withAdded(existing, listener, prepend);
    const m = _getMaxListeners(target);
    if (m > 0 && existing.length > m && !existing.warned) {
      existing.warned = true;
      const w = new Error("Possible EventEmitter memory leak detected. " + existing.length + " " + String(type) + " listeners added to " + (target.constructor ? "[" + target.constructor.name + "]" : "[EventEmitter]") + ". MaxListeners is " + m + ". Use emitter.setMaxListeners() to increase limit");
      w.name = "MaxListenersExceededWarning";
      w.emitter = target;
      w.type = type;
      w.count = existing.length;
      process.emitWarning(w);
    }
  }
  return target;
}

setup("add", addListenerSlow);
EventEmitter.prototype.addListener = N("events.addListener");
EventEmitter.prototype.on = EventEmitter.prototype.addListener;
EventEmitter.prototype.prependListener = N("events.prependListener");

const onceWrap = N("events.onceWrap");

EventEmitter.prototype.once = function once(type, listener) {
  checkListener(listener);
  this.on(type, onceWrap(this, type, listener));
  return this;
};

EventEmitter.prototype.prependOnceListener = function prependOnceListener(type, listener) {
  checkListener(listener);
  this.prependListener(type, onceWrap(this, type, listener));
  return this;
};

function removeListenerSlow(type, listener) {
  checkListener(listener);
  const events = this._events;
  if (events === undefined) return this;
  const list = events[type];
  if (list === undefined) return this;
  if (list === listener || list.listener === listener) {
    this._eventsCount -= 1;
    if (this[kShapeMode]) events[type] = undefined;
    else if (this._eventsCount === 0) this._events = Object.create(null);
    else {
      delete events[type];
      if (events.removeListener) this.emit("removeListener", type, list.listener || listener);
    }
  } else if (typeof list !== "function") {
    let position = -1;
    for (let i = list.length - 1; i >= 0; i--) {
      if (list[i] === listener || list[i].listener === listener) { position = i; break; }
    }
    if (position < 0) return this;
    events[type] = list.length === 2 ? list[1 - position] : withRemoved(list, position);
    if (events.removeListener !== undefined) this.emit("removeListener", type, listener);
  }
  return this;
}
setup("remove", removeListenerSlow);
EventEmitter.prototype.removeListener = N("events.removeListener");
EventEmitter.prototype.off = EventEmitter.prototype.removeListener;

function removeAllListenersSlow(type) {
  const events = this._events;
  if (events === undefined) return this;
  if (events.removeListener === undefined) {
    if (arguments.length === 0) {
      this._events = Object.create(null);
      this._eventsCount = 0;
    } else if (events[type] !== undefined) {
      if (--this._eventsCount === 0) this._events = Object.create(null);
      else delete events[type];
    }
    if (this[kShapeMode]) this[kShapeMode] = false;
    return this;
  }
  if (arguments.length === 0) {
    for (const key of Reflect.ownKeys(events)) {
      if (key === "removeListener") continue;
      this.removeAllListeners(key);
    }
    this.removeAllListeners("removeListener");
    this._events = Object.create(null);
    this._eventsCount = 0;
    if (this[kShapeMode]) this[kShapeMode] = false;
    return this;
  }
  const listeners = events[type];
  if (typeof listeners === "function") this.removeListener(type, listeners);
  else if (listeners !== undefined) {
    for (let i = listeners.length - 1; i >= 0; i--) this.removeListener(type, listeners[i]);
  }
  return this;
}
setup("removeAll", removeAllListenersSlow);
EventEmitter.prototype.removeAllListeners = N("events.removeAllListeners");

function listeners(target, type, unwrap) {
  const events = target._events;
  if (events === undefined) return [];
  const l = events[type];
  if (l === undefined) return [];
  if (typeof l === "function") return unwrap ? [l.listener || l] : [l];
  return unwrap ? l.map((x) => x.listener || x) : l.slice();
}

EventEmitter.prototype.listeners = function (type) { return listeners(this, type, true); };
EventEmitter.prototype.rawListeners = function (type) { return listeners(this, type, false); };
function listenerCountSlow(type, listener) {
  const events = this._events;
  if (events === undefined) return 0;
  const l = events[type];
  if (l === undefined) return 0;
  if (typeof l === "function") return listener == null || l === listener || l.listener === listener ? 1 : 0;
  if (listener == null) return l.length;
  return l.filter((x) => x === listener || x.listener === listener).length;
}
setup("count", listenerCountSlow);
EventEmitter.prototype.listenerCount = N("events.listenerCount");
EventEmitter.listenerCount = (emitter, type) => emitter.listenerCount(type);
EventEmitter.prototype.eventNames = function () {
  if (!(this._eventsCount > 0)) return [];
  const e = this._events;
  const keys = Reflect.ownKeys(e);
  const out = [];
  for (let i = 0; i < keys.length; i++) if (e[keys[i]] !== undefined) out.push(keys[i]);
  return out;
};

EventEmitter.once = function (emitter, name, options) {
  return new Promise((resolve, reject) => {
    const signal = options && options.signal;
    if (signal && signal.aborted) {
      const e = new Error("The operation was aborted");
      e.name = "AbortError";
      e.code = "ABORT_ERR";
      return reject(e);
    }
    const errorListener = (err) => {
      emitter.removeListener(name, resolver);
      if (signal) signal.removeEventListener("abort", abortListener);
      reject(err);
    };
    const resolver = (...args) => {
      if (typeof emitter.removeListener === "function") emitter.removeListener("error", errorListener);
      if (signal) signal.removeEventListener("abort", abortListener);
      resolve(args);
    };
    const abortListener = () => {
      emitter.removeListener(name, resolver);
      emitter.removeListener("error", errorListener);
      const e = new Error("The operation was aborted");
      e.name = "AbortError";
      e.code = "ABORT_ERR";
      reject(e);
    };
    if (typeof emitter.addEventListener === "function" && typeof emitter.on !== "function") {
      emitter.addEventListener(name, (...a) => resolve(a), { once: true });
      return;
    }
    emitter.once(name, resolver);
    if (name !== "error") emitter.once("error", errorListener);
    if (signal) signal.addEventListener("abort", abortListener, { once: true });
  });
};

EventEmitter.on = function (emitter, event) {
  const queue = [];
  const waiting = [];
  let error = null;
  let done = false;
  const handler = (...args) => {
    const w = waiting.shift();
    if (w) w.resolve({ value: args, done: false });
    else queue.push(args);
  };
  const errHandler = (err) => {
    done = true;
    const w = waiting.shift();
    if (w) w.reject(err);
    else error = err;
    iterator.return();
  };
  emitter.on(event, handler);
  if (event !== "error") emitter.on("error", errHandler);
  const iterator = {
    next() {
      if (queue.length) return Promise.resolve({ value: queue.shift(), done: false });
      if (error) { const p = Promise.reject(error); error = null; return p; }
      if (done) return Promise.resolve({ value: undefined, done: true });
      return new Promise((resolve, reject) => waiting.push({ resolve, reject }));
    },
    return() {
      emitter.removeListener(event, handler);
      emitter.removeListener("error", errHandler);
      done = true;
      for (const w of waiting) w.resolve({ value: undefined, done: true });
      return Promise.resolve({ value: undefined, done: true });
    },
    throw(err) { error = err; emitter.removeListener(event, handler); emitter.removeListener("error", errHandler); return Promise.reject(err); },
    [Symbol.asyncIterator]() { return this; },
  };
  return iterator;
};

EventEmitter.getEventListeners = (emitter, type) => emitter.listeners ? emitter.listeners(type) : [];
EventEmitter.setMaxListeners = (n, ...targets) => {
  if (targets.length === 0) EventEmitter.defaultMaxListeners = n;
  else for (const t of targets) t.setMaxListeners(n);
};
EventEmitter.EventEmitter = EventEmitter;
EventEmitter.usingDomains = false;
module.exports = EventEmitter;
