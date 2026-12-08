"use strict";
const { TextEncoder, TextDecoder } = require("node:util");

function invalidState(msg) { return Object.assign(new TypeError(msg), { code: "ERR_INVALID_STATE" }); }

class ReadableStreamDefaultController {
  #s;
  constructor(s) { this.#s = s; }
  get desiredSize() { return this.#s._closed || this.#s._errored ? (this.#s._errored ? null : 0) : this.#s._hwm - this.#s._queue.length; }
  enqueue(chunk) {
    const s = this.#s;
    if (s._closeRequested || s._closed) throw invalidState("Invalid state: Controller is already closed");
    if (s._readers.length) s._readers.shift().resolve({ value: chunk, done: false });
    else s._queue.push(chunk);
    s._pull();
  }
  close() {
    const s = this.#s;
    if (s._closeRequested || s._closed) throw invalidState("Invalid state: Controller is already closed");
    s._closeRequested = true;
    if (!s._queue.length) s._finish();
  }
  error(e) { this.#s._error(e); }
}

class ReadableStreamDefaultReader {
  #s;
  constructor(stream) {
    if (stream._locked) throw new TypeError("ReadableStream is locked");
    stream._locked = true;
    this.#s = stream;
    this.closed = new Promise((res, rej) => { stream._closedP = { res, rej }; });
    this.closed.catch(() => {});
    if (stream._closed) stream._closedP.res();
    else if (stream._errored) stream._closedP.rej(stream._storedError);
  }
  read() {
    const s = this.#s;
    if (!s) return Promise.reject(new TypeError("Reader released"));
    if (s._queue.length) {
      const v = s._queue.shift();
      if (s._closeRequested && !s._queue.length) s._finish();
      else s._pull();
      return Promise.resolve({ value: v, done: false });
    }
    if (s._errored) return Promise.reject(s._storedError);
    if (s._closed) return Promise.resolve({ value: undefined, done: true });
    return new Promise((resolve, reject) => {
      s._readers.push({ resolve, reject });
      s._pull();
    });
  }
  releaseLock() { if (this.#s) { this.#s._locked = false; this.#s = null; } }
  cancel(reason) { return this.#s ? this.#s.cancel(reason) : Promise.reject(new TypeError("Reader released")); }
}

class ReadableStream {
  constructor(source = {}, strategy = {}) {
    this._queue = []; this._readers = []; this._locked = false; this._closed = false; this._errored = false; this._closeRequested = false;
    this._storedError = undefined; this._pulling = false; this._pullAgain = false; this._closedP = null;
    this._source = source;
    this._type = source.type;
    this._hwm = strategy.highWaterMark === undefined ? (source.type === "bytes" ? 0 : 1) : strategy.highWaterMark;
    this._controller = new ReadableStreamDefaultController(this);
    this._started = false;
    try {
      const r = source.start ? source.start(this._controller) : undefined;
      Promise.resolve(r).then(() => { this._started = true; this._pull(); }, (e) => this._error(e));
    } catch (e) { this._error(e); }
  }
  static from(iterable) {
    const it = iterable[Symbol.asyncIterator] ? iterable[Symbol.asyncIterator]() : iterable[Symbol.iterator]();
    return new ReadableStream({
      async pull(c) { const r = await it.next(); if (r.done) c.close(); else c.enqueue(await r.value); },
      async cancel(reason) { if (it.return) await it.return(reason); },
    }, { highWaterMark: 0 });
  }
  get locked() { return this._locked; }
  _pull() {
    if (!this._started || this._closed || this._errored || this._closeRequested || !this._source.pull) return;
    const need = this._readers.length > 0 || this._queue.length < this._hwm;
    if (!need) return;
    if (this._pulling) { this._pullAgain = true; return; }
    this._pulling = true;
    let r;
    try { r = this._source.pull(this._controller); } catch (e) { this._pulling = false; this._error(e); return; }
    Promise.resolve(r).then(() => {
      this._pulling = false;
      if (this._pullAgain) { this._pullAgain = false; this._pull(); }
    }, (e) => { this._pulling = false; this._error(e); });
  }
  _finish() {
    this._closed = true;
    for (const r of this._readers.splice(0)) r.resolve({ value: undefined, done: true });
    if (this._closedP) this._closedP.res();
  }
  _error(e) {
    if (this._closed || this._errored) return;
    this._errored = true; this._storedError = e; this._queue.length = 0;
    for (const r of this._readers.splice(0)) r.reject(e);
    if (this._closedP) this._closedP.rej(e);
  }
  getReader() { return new ReadableStreamDefaultReader(this); }
  cancel(reason) {
    if (this._locked) return Promise.reject(new TypeError("ReadableStream is locked"));
    return this._cancel(reason);
  }
  _cancel(reason) {
    if (this._closed) return Promise.resolve();
    if (this._errored) return Promise.reject(this._storedError);
    this._queue.length = 0;
    this._finish();
    return Promise.resolve(this._source.cancel ? this._source.cancel(reason) : undefined).then(() => undefined);
  }
  tee() {
    const reader = this.getReader();
    let c1, c2, done = false;
    const pump = async () => {
      if (done) return;
      const { value, done: d } = await reader.read();
      if (d) { done = true; try { c1.close(); } catch {} try { c2.close(); } catch {} return; }
      c1.enqueue(value); c2.enqueue(value);
    };
    const mk = (set) => new ReadableStream({ start(c) { set(c); }, pull: pump, cancel() { } });
    return [mk((c) => (c1 = c)), mk((c) => (c2 = c))];
  }
  pipeThrough(transform, options) {
    this.pipeTo(transform.writable, options).catch(() => {});
    return transform.readable;
  }
  async pipeTo(dest, options = {}) {
    const reader = this.getReader();
    const writer = dest.getWriter();
    try {
      for (;;) {
        if (options.signal && options.signal.aborted) throw options.signal.reason;
        const { value, done } = await reader.read();
        if (done) break;
        await writer.write(value);
      }
      if (!options.preventClose) await writer.close();
    } catch (e) {
      if (!options.preventAbort) await writer.abort(e).catch(() => {});
      reader.releaseLock();
      throw e;
    }
    reader.releaseLock();
    writer.releaseLock();
  }
  values(options = {}) {
    const reader = this.getReader();
    const it = {
      next: () => reader.read(),
      return: async (v) => { if (!options.preventCancel) await reader.cancel(v); reader.releaseLock(); return { value: v, done: true }; },
      [Symbol.asyncIterator]() { return this; },
    };
    return it;
  }
  [Symbol.asyncIterator](options) { return this.values(options); }
  get [Symbol.toStringTag]() { return "ReadableStream"; }
}

class WritableStreamDefaultWriter {
  #s;
  constructor(s) {
    if (s._locked) throw new TypeError("WritableStream is locked");
    s._locked = true; this.#s = s;
    this.closed = s._closedPromise;
    this.ready = Promise.resolve();
  }
  get desiredSize() { return 1; }
  write(chunk) { return this.#s._write(chunk); }
  close() { return this.#s._close(); }
  abort(reason) { return this.#s._abort(reason); }
  releaseLock() { if (this.#s) { this.#s._locked = false; this.#s = null; } }
}

class WritableStream {
  constructor(sink = {}) {
    this._sink = sink; this._locked = false; this._state = "writable"; this._chain = Promise.resolve(); this._storedError = undefined;
    let res, rej;
    this._closedPromise = new Promise((a, b) => { res = a; rej = b; });
    this._closedPromise.catch(() => {});
    this._res = res; this._rej = rej;
    this._controller = { error: (e) => this._fail(e), signal: new AbortController().signal };
    this._chain = Promise.resolve().then(() => (sink.start ? sink.start(this._controller) : undefined)).catch((e) => this._fail(e));
  }
  get locked() { return this._locked; }
  _fail(e) { if (this._state === "writable") { this._state = "errored"; this._storedError = e; this._rej(e); } }
  _write(chunk) {
    if (this._state === "errored") return Promise.reject(this._storedError);
    if (this._state !== "writable") return Promise.reject(new TypeError("WritableStream is closed"));
    const p = this._chain.then(() => (this._sink.write ? this._sink.write(chunk, this._controller) : undefined));
    this._chain = p.catch((e) => this._fail(e));
    return p;
  }
  _close() {
    if (this._state === "errored") return Promise.reject(this._storedError);
    if (this._state !== "writable") return Promise.reject(new TypeError("WritableStream is closed"));
    this._state = "closed";
    const p = this._chain.then(() => (this._sink.close ? this._sink.close() : undefined)).then(() => { this._res(); });
    p.catch((e) => { this._rej(e); });
    return p;
  }
  _abort(reason) {
    if (this._state !== "writable") return Promise.resolve();
    this._state = "errored"; this._storedError = reason; this._rej(reason);
    return Promise.resolve(this._sink.abort ? this._sink.abort(reason) : undefined).then(() => undefined);
  }
  getWriter() { return new WritableStreamDefaultWriter(this); }
  abort(reason) { if (this._locked) return Promise.reject(new TypeError("WritableStream is locked")); return this._abort(reason); }
  close() { if (this._locked) return Promise.reject(new TypeError("WritableStream is locked")); return this._close(); }
  get [Symbol.toStringTag]() { return "WritableStream"; }
}

class TransformStream {
  constructor(transformer = {}, writableStrategy, readableStrategy) {
    let rc;
    this.readable = new ReadableStream({ start(c) { rc = c; } }, readableStrategy || { highWaterMark: 0 });
    const controller = {
      enqueue: (c) => rc.enqueue(c),
      error: (e) => rc.error(e),
      terminate: () => { try { rc.close(); } catch {} },
      get desiredSize() { return rc.desiredSize; },
    };
    this.writable = new WritableStream({
      start: () => (transformer.start ? transformer.start(controller) : undefined),
      write: (chunk) => (transformer.transform ? transformer.transform(chunk, controller) : controller.enqueue(chunk)),
      close: async () => { if (transformer.flush) await transformer.flush(controller); try { rc.close(); } catch {} },
      abort: (e) => rc.error(e),
    });
  }
  get [Symbol.toStringTag]() { return "TransformStream"; }
}

class TextEncoderStream {
  constructor() {
    const enc = new TextEncoder();
    const ts = new TransformStream({ transform(chunk, c) { c.enqueue(enc.encode(String(chunk))); } });
    this.readable = ts.readable; this.writable = ts.writable; this.encoding = "utf-8";
  }
}

class TextDecoderStream {
  constructor(label = "utf-8", options) {
    const dec = new TextDecoder(label, options);
    const ts = new TransformStream({
      transform(chunk, c) { const s = dec.decode(chunk, { stream: true }); if (s) c.enqueue(s); },
      flush(c) { const s = dec.decode(); if (s) c.enqueue(s); },
    });
    this.readable = ts.readable; this.writable = ts.writable; this.encoding = dec.encoding;
  }
}

class CountQueuingStrategy { constructor({ highWaterMark }) { this.highWaterMark = highWaterMark; } size() { return 1; } }
class ByteLengthQueuingStrategy { constructor({ highWaterMark }) { this.highWaterMark = highWaterMark; } size(c) { return c.byteLength; } }

module.exports = {
  ReadableStream, ReadableStreamDefaultReader, ReadableStreamDefaultController, WritableStream, WritableStreamDefaultWriter,
  TransformStream, TextEncoderStream, TextDecoderStream, CountQueuingStrategy, ByteLengthQueuingStrategy,
};
