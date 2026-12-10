"use strict";
const EventEmitter = require("events");

function Stream(opts) { EventEmitter.call(this, opts); }
Object.setPrototypeOf(Stream.prototype, EventEmitter.prototype);
Object.setPrototypeOf(Stream, EventEmitter);
Stream.prototype.pipe = function (dest, options) {
  const source = this;
  source.on("data", (c) => { if (dest.write(c) === false && source.pause) source.pause(); });
  dest.on("drain", () => { if (source.resume) source.resume(); });
  if (!options || options.end !== false) source.on("end", () => dest.end());
  dest.emit("pipe", source);
  return dest;
};

const nextTick = (fn, ...a) => process.nextTick(fn, ...a);

function err(code, message, Base = Error) { return Object.assign(new Base(message), { code }); }

function makeReadableState(options) {
  return {
    objectMode: !!(options.objectMode || options.readableObjectMode),
    highWaterMark: options.highWaterMark !== undefined ? options.highWaterMark : options.objectMode ? 16 : 16384,
    buffer: [], length: 0, flowing: null, ended: false, endEmitted: false, reading: false, sync: false,
    destroyed: false, errored: null, encoding: options.encoding || null, needReadable: false, emittedReadable: false,
    autoDestroy: options.autoDestroy !== false, emitClose: options.emitClose !== false, closed: false, readableListening: false, readAgain: false, inRead: false,
    didRead: false, endScheduled: false, resumeScheduled: false, decoder: null,
  };
}

class Readable extends Stream {
  constructor(options = {}) {
    super(options);
    if (options.lazyState === true) { this.readable = true; return; }
    const s = (this._readableState = makeReadableState(options));
    this.readable = true;
    if (typeof options.read === "function") this._read = options.read;
    if (typeof options.destroy === "function") this._destroy = options.destroy;
    if (typeof options.construct === "function") this._construct = options.construct;
    if (s.encoding) this.setEncoding(s.encoding);
    if (options.signal) options.signal.addEventListener("abort", () => this.destroy(Object.assign(new Error("The operation was aborted"), { name: "AbortError", code: "ABORT_ERR" })), { once: true });
  }
  get readableEnded() { return this._readableState.endEmitted; }
  get readableFlowing() { return this._readableState.flowing; }
  get readableLength() { return this._readableState.length; }
  get readableHighWaterMark() { return this._readableState.highWaterMark; }
  get readableObjectMode() { return this._readableState.objectMode; }
  get readableEncoding() { return this._readableState.encoding; }
  get destroyed() { return this._readableState.destroyed; }
  get closed() { return this._readableState.closed; }
  get errored() { return this._readableState.errored; }
  get readableAborted() { return this._readableState.destroyed && !this._readableState.endEmitted; }
  get readableDidRead() { return !!this._readableState.didRead; }
  setEncoding(enc) {
    const { StringDecoder } = require("string_decoder");
    this._readableState.decoder = new StringDecoder(enc);
    this._readableState.encoding = this._readableState.decoder.encoding;
    return this;
  }
  _read() { throw err("ERR_METHOD_NOT_IMPLEMENTED", "The _read() method is not implemented"); }
  push(chunk, encoding) {
    const s = this._readableState;
    if (chunk === null) { s.reading = false; s.ended = true; this._scheduleEnd(); return false; }
    if (!s.objectMode) {
      if (typeof chunk === "string") { if (!s.decoder || encoding) chunk = Buffer.from(chunk, encoding); else chunk = Buffer.from(chunk); }
      else if (!(chunk instanceof Uint8Array)) { this.destroy(err("ERR_INVALID_ARG_TYPE", "The \"chunk\" argument must be of type string or an instance of Buffer, TypedArray, or DataView.", TypeError)); return false; }
      if (s.decoder) { chunk = s.decoder.write(chunk); if (chunk.length === 0) { s.reading = false; return s.length < s.highWaterMark; } }
    }
    s.reading = false;
    if (s.destroyed) return false;
    if (s.flowing && s.length === 0 && !s.sync) { s.didRead = true; this.emit("data", chunk); }
    else { s.buffer.push(chunk); s.length += s.objectMode ? 1 : chunk.length; if (s.needReadable) this._emitReadable(); }
    this._maybeRead();
    return s.length < s.highWaterMark;
  }
  unshift(chunk) { const s = this._readableState; s.buffer.unshift(chunk); s.length += s.objectMode ? 1 : chunk.length; }
  _emitReadable() {
    const s = this._readableState;
    s.needReadable = false;
    if (s.emittedReadable) return;
    s.emittedReadable = true;
    nextTick(() => { s.emittedReadable = false; if (!s.destroyed) this.emit("readable"); });
  }
  _maybeRead() {
    const s = this._readableState;
    if (s.inRead) { s.readAgain = true; return; }
    s.inRead = true;
    for (;;) {
      s.readAgain = false;
      if (s.reading || s.ended || s.destroyed || s.errored) break;
      if (s.length >= s.highWaterMark && !(s.flowing && s.length === 0)) break;
      if (s.flowing === null && !s.readableListening && s.length > 0) break;
      s.reading = true;
      s.sync = true;
      try { this._read(s.highWaterMark); } catch (e) { s.reading = false; s.sync = false; s.inRead = false; this.destroy(e); return; }
      s.sync = false;
      while (s.flowing && s.buffer.length) {
        const c = s.buffer.shift();
        s.length -= s.objectMode ? 1 : c.length;
        s.didRead = true;
        this.emit("data", c);
      }
      if (s.ended) { this._scheduleEnd(); break; }
      if (s.reading && !s.readAgain) break;
    }
    s.inRead = false;
  }
  read(n) {
    const s = this._readableState;
    if (s.buffer.length === 0) {
      if (s.ended) { this._scheduleEnd(); return null; }
      s.needReadable = true;
      this._maybeRead();
      if (s.buffer.length === 0) return null;
    }
    let out;
    if (s.objectMode) { out = s.buffer.shift(); s.length -= 1; }
    else if (n === undefined || n >= s.length) {
      out = s.decoder ? s.buffer.join("") : (s.buffer.length === 1 ? s.buffer[0] : Buffer.concat(s.buffer));
      s.buffer = []; s.length = 0;
    } else {
      if (s.decoder) { const all = s.buffer.join(""); out = all.slice(0, n); s.buffer = [all.slice(n)]; s.length -= out.length; }
      else {
        const all = Buffer.concat(s.buffer);
        if (n > all.length) { s.buffer = [all]; s.needReadable = true; return null; }
        out = all.subarray(0, n); s.buffer = [all.subarray(n)]; s.length = all.length - n;
      }
    }
    s.didRead = true;
    if (s.ended && s.buffer.length === 0) this._scheduleEnd();
    else this._maybeRead();
    if (out !== null && out !== undefined && (s.flowing || this.listenerCount("data") > 0)) this.emit("data", out);
    return out;
  }
  _scheduleEnd() {
    const s = this._readableState;
    if (s.endScheduled || s.buffer.length > 0 || !s.ended) return;
    s.endScheduled = true;
    nextTick(() => {
      if (s.endEmitted || s.destroyed || s.buffer.length > 0) { s.endScheduled = false; return; }
      s.endEmitted = true;
      this.readable = false;
      this.emit("end");
      if (s.autoDestroy) {
        const w = this._writableState;
        if (!w || w.finished) this.destroy();
      }
    });
  }
  _flow() {
    const s = this._readableState;
    while (s.flowing && s.buffer.length) {
      const c = s.objectMode ? s.buffer.shift() : s.buffer.shift();
      s.length -= s.objectMode ? 1 : c.length;
      s.didRead = true;
      this.emit("data", c);
    }
    if (s.ended) this._scheduleEnd();
    else this._maybeRead();
  }
  on(ev, fn) {
    const r = super.on(ev, fn);
    const s = this._readableState;
    if (ev === "data") { if (s.flowing !== false) this.resume(); }
    else if (ev === "readable") {
      s.readableListening = true; s.flowing = false; s.needReadable = true;
      if (s.buffer.length) this._emitReadable(); else if (s.ended) this._scheduleEnd(); else this._maybeRead();
    }
    return r;
  }
  resume() {
    const s = this._readableState;
    s.flowing = !s.readableListening;
    if (!s.resumeScheduled) {
      s.resumeScheduled = true;
      nextTick(() => { s.resumeScheduled = false; if (s.flowing) { this.emit("resume"); this._flow(); } });
    }
    return this;
  }
  pause() { const s = this._readableState; if (s.flowing !== false) { s.flowing = false; this.emit("pause"); } return this; }
  isPaused() { return this._readableState.flowing === false; }
  pipe(dest, options) {
    const src = this;
    const doEnd = !options || options.end !== false;
    src.on("data", (chunk) => { if (dest.write(chunk) === false) { src.pause(); } });
    dest.on("drain", () => src.resume());
    if (doEnd) src.on("end", () => dest.end());
    dest.on("error", () => src.unpipe(dest));
    dest.emit("pipe", src);
    (src._pipes = src._pipes || []).push(dest);
    src.resume();
    return dest;
  }
  unpipe() { this.pause(); return this; }
  destroy(error, cb) {
    const s = this._readableState;
    if (s.destroyed) { if (typeof cb === "function") cb(); return this; }
    s.destroyed = true;
    if (error) s.errored = error;
    this.readable = false;
    const w = this._writableState;
    if (w) w.destroyed = true;
    const done = (e) => {
      if (e && !s.errored) s.errored = e;
      nextTick(() => {
        if (s.errored) this.emit("error", s.errored);
        s.closed = true;
        if (w) w.closed = true;
        if (s.emitClose) this.emit("close");
      });
    };
    try { this._destroy(error || null, done); } catch (e) { done(e); }
    return this;
  }
  _destroy(error, cb) { cb(error); }
  [Symbol.asyncIterator]() {
    const stream = this;
    const queue = [];
    let waiting = null;
    let done = false;
    let failure = null;
    const wake = () => { if (waiting) { const w = waiting; waiting = null; w(); } };
    stream.on("data", (c) => { queue.push(c); if (queue.length >= 1) stream.pause(); wake(); });
    stream.on("end", () => { done = true; wake(); });
    stream.on("error", (e) => { failure = e; done = true; wake(); });
    stream.on("close", () => { done = true; wake(); });
    return {
      async next() {
        for (;;) {
          if (failure) { const e = failure; failure = null; throw e; }
          if (queue.length) { const v = queue.shift(); if (!queue.length) stream.resume(); return { value: v, done: false }; }
          if (done) return { value: undefined, done: true };
          await new Promise((r) => { waiting = r; stream.resume(); });
        }
      },
      async return() { stream.destroy(); return { value: undefined, done: true }; },
      [Symbol.asyncIterator]() { return this; },
    };
  }
  static from(iterable, opts) {
    if (typeof iterable === "string" || iterable instanceof Uint8Array) {
      return new Readable({ objectMode: true, ...opts, read() { this.push(iterable); this.push(null); } });
    }
    const isAsync = !!iterable[Symbol.asyncIterator];
    const it = isAsync ? iterable[Symbol.asyncIterator]() : iterable[Symbol.iterator]();
    let reading = false;
    const readable = new Readable({
      objectMode: true, highWaterMark: 1, ...opts,
      read() { if (!reading) { reading = true; next(); } },
      destroy(e, cb) { if (typeof it.return === "function") Promise.resolve(it.return()).then(() => cb(e), () => cb(e)); else cb(e); },
    });
    async function next() {
      for (;;) {
        try {
          const { value, done } = isAsync ? await it.next() : it.next();
          if (done) readable.push(null);
          else {
            const res = value && typeof value.then === "function" ? await value : value;
            if (res === null) { reading = false; throw err("ERR_STREAM_NULL_VALUES", "May not write null values to stream", TypeError); }
            if (readable.push(res)) continue;
            reading = false;
          }
        } catch (e) { readable.destroy(e); }
        break;
      }
    }
    return readable;
  }
  map(fn) { const src = this; return Readable.from((async function* () { for await (const c of src) yield await fn(c); })()); }
  filter(fn) { const src = this; return Readable.from((async function* () { for await (const c of src) if (await fn(c)) yield c; })()); }
  async toArray() { const out = []; for await (const c of this) out.push(c); return out; }
  async forEach(fn) { for await (const c of this) await fn(c); }
  take(n) { const src = this; return Readable.from((async function* () { if (n <= 0) return; let i = 0; for await (const c of src) { yield c; if (++i >= n) return; } })()); }
  static fromWeb(rs, opts) { return Readable.from((async function* () { const r = rs.getReader(); for (;;) { const { value, done } = await r.read(); if (done) return; yield value; } })(), opts); }
  static toWeb(r) { return new ReadableStream({ async pull(c) { const v = await r[Symbol.asyncIterator]().next(); if (v.done) c.close(); else c.enqueue(v.value); } }); }
}

function makeOnwrite(w) { return (e) => w._onwrite(e); }
function emitDrain(w) { w.emit("drain"); }
function writeAfterEnd(w, cb) { const e = err("ERR_STREAM_WRITE_AFTER_END", "write after end"); if (cb) cb(e); w.destroy(e); }
function writeDestroyed(cb) { if (cb) cb(err("ERR_STREAM_DESTROYED", "Cannot call write after a stream was destroyed")); }
function writeFailed(w, s, cb, e) {
  if (cb) cb(e);
  const q = s.queue; s.queue = [];
  for (const it of q) { s.length -= it.len; s.pendingcb--; if (it.cb) it.cb(e); }
  w.destroy(e);
}

function makeWritableState(options) {
  return {
    objectMode: !!(options.objectMode || options.writableObjectMode),
    highWaterMark: options.highWaterMark !== undefined ? options.highWaterMark : options.objectMode ? 16 : 16384,
    decodeStrings: options.decodeStrings !== false, defaultEncoding: options.defaultEncoding || "utf8",
    length: 0, writing: false, queue: [], ending: false, ended: false, finished: false, destroyed: false, errored: null,
    needDrain: false, corked: 0, autoDestroy: options.autoDestroy !== false, emitClose: options.emitClose !== false, closed: false, pendingcb: 0, finalCalled: false,
    onwrite: null, cur: false, curCb: undefined, curLen: 0, wsync: false, wdone: false,
  };
}

function initWritable(self, options) {
  self._writableState = makeWritableState(options);
  self.writable = true;
  if (typeof options.write === "function") self._write = options.write;
  if (typeof options.writev === "function") self._writev = options.writev;
  if (typeof options.final === "function") self._final = options.final;
  if (typeof options.destroy === "function") self._destroy = options.destroy;
}

class Writable extends Stream {
  constructor(options = {}) {
    super(options);
    if (options.lazyState === true) { this.writable = true; return; }
    initWritable(this, options);
  }
  get writableEnded() { return this._writableState.ending; }
  get writableFinished() { return this._writableState.finished; }
  get writableLength() { return this._writableState.length; }
  get writableHighWaterMark() { return this._writableState.highWaterMark; }
  get writableObjectMode() { return this._writableState.objectMode; }
  get writableNeedDrain() { return this._writableState.needDrain; }
  get writableCorked() { return this._writableState.corked; }
  get destroyed() { return this._writableState.destroyed; }
  get closed() { return this._writableState.closed; }
  get errored() { return this._writableState.errored; }
  _write(chunk, enc, cb) { if (this._writev) this._writev([{ chunk, encoding: enc }], cb); else throw err("ERR_METHOD_NOT_IMPLEMENTED", "The _write() method is not implemented"); }
  write(chunk, encoding, cb) {
    const s = this._writableState;
    if (typeof encoding === "function") { cb = encoding; encoding = null; }
    if (s.ending) { process.nextTick(writeAfterEnd, this, cb); return false; }
    if (s.destroyed) { process.nextTick(writeDestroyed, cb); return false; }
    if (chunk === null) throw err("ERR_STREAM_NULL_VALUES", "May not write null values to stream", TypeError);
    if (!s.objectMode) {
      if (typeof chunk === "string") { if (s.decodeStrings) { chunk = Buffer.from(chunk, encoding || s.defaultEncoding); encoding = "buffer"; } }
      else if (chunk instanceof Uint8Array) encoding = "buffer";
      else throw err("ERR_INVALID_ARG_TYPE", "The \"chunk\" argument must be of type string or an instance of Buffer, TypedArray, or DataView. Received " + (typeof chunk === "object" ? "an instance of " + (chunk && chunk.constructor && chunk.constructor.name) : "type " + typeof chunk + " (" + String(chunk) + ")"), TypeError);
    }
    const len = s.objectMode ? 1 : chunk.length;
    s.length += len;
    const ret = s.length < s.highWaterMark;
    if (!ret) s.needDrain = true;
    s.pendingcb++;
    const enc = encoding || s.defaultEncoding;
    if (!s.writing && !s.corked && s.queue.length === 0 && !s.errored) {
      if (this._doWrite(s, chunk, enc, cb, len)) this._drainQueue();
    } else {
      s.queue.push({ chunk, encoding: enc, cb, len });
      if (!s.writing && !s.corked) this._drainQueue();
    }
    return ret && !s.errored && !s.destroyed;
  }
  _doWrite(s, chunk, enc, cb, len) {
    s.writing = true;
    s.wsync = true;
    s.wdone = false;
    s.cur = true;
    s.curCb = cb;
    s.curLen = len;
    const done = s.onwrite || (s.onwrite = makeOnwrite(this));
    try { this._write(chunk, enc, done); } catch (e) { done(e); }
    s.wsync = false;
    return s.wdone;
  }
  _drainQueue() {
    const s = this._writableState;
    while (!s.writing && !s.destroyed && !s.errored) {
      const item = s.queue.length === 0 ? undefined : s.queue.shift();
      if (!item) {
        if (s.needDrain && s.length === 0 && !s.ending) { s.needDrain = false; process.nextTick(emitDrain, this); }
        if (s.ending) this._finishMaybe();
        return;
      }
      if (!this._doWrite(s, item.chunk, item.encoding, item.cb, item.len)) return;
    }
  }
  _onwrite(e) {
    const s = this._writableState;
    if (!s.cur) return;
    const cb = s.curCb;
    s.cur = false;
    s.curCb = undefined;
    s.writing = false;
    s.length -= s.curLen;
    s.pendingcb--;
    if (e) {
      if (!s.errored) s.errored = e;
      if (s.wsync) process.nextTick(writeFailed, this, s, cb, e); else writeFailed(this, s, cb, e);
      return;
    }
    if (s.wsync) {
      s.wdone = true;
      if (cb) process.nextTick(cb, null);
      return;
    }
    if (cb) cb(null);
    this._drainQueue();
  }
  _finishMaybe() {
    const s = this._writableState;
    if (!s.ending || s.finished || s.finalCalled || s.queue.length || s.writing || s.destroyed) return;
    s.finalCalled = true;
    const fin = (e) => {
      if (e) { this.destroy(e); return; }
      s.finished = true;
      nextTick(() => {
        this.emit("finish");
        if (s.autoDestroy) { const r = this._readableState; if (!r || r.endEmitted || r.destroyed) this.destroy(); }
      });
    };
    if (typeof this._final === "function") { try { this._final((e) => nextTick(fin, e)); } catch (e) { fin(e); } } else nextTick(fin);
  }
  end(chunk, encoding, cb) {
    const s = this._writableState;
    if (typeof chunk === "function") { cb = chunk; chunk = null; encoding = null; }
    else if (typeof encoding === "function") { cb = encoding; encoding = null; }
    if (chunk !== null && chunk !== undefined) this.write(chunk, encoding);
    if (s.corked) { s.corked = 1; this.uncork(); }
    if (typeof cb === "function") { if (s.finished) nextTick(cb); else this.once("finish", cb); }
    if (!s.ending) { s.ending = true; this.writable = false; this._drainQueue(); this._finishMaybe(); }
    return this;
  }
  cork() { this._writableState.corked++; }
  uncork() { const s = this._writableState; if (s.corked) { s.corked--; if (!s.corked) this._drainQueue(); } }
  setDefaultEncoding(e) { this._writableState.defaultEncoding = e; return this; }
  destroy(error, cb) {
    const s = this._writableState;
    if (s.destroyed) { if (typeof cb === "function") cb(); return this; }
    s.destroyed = true;
    if (error) s.errored = error;
    this.writable = false;
    const r = this._readableState;
    if (r) { r.destroyed = true; this.readable = false; }
    const done = (e) => {
      if (e && !s.errored) s.errored = e;
      nextTick(() => {
        if (s.errored) this.emit("error", s.errored);
        s.closed = true;
        if (r) r.closed = true;
        if (s.emitClose) this.emit("close");
      });
    };
    try { this._destroy(error || null, done); } catch (e) { done(e); }
    return this;
  }
  _destroy(error, cb) { cb(error); }
  static fromWeb(ws) { const w = ws.getWriter(); return new Writable({ write(c, e, cb) { w.write(c).then(() => cb(), cb); }, final(cb) { w.close().then(() => cb(), cb); } }); }
}

class Duplex extends Readable {
  constructor(options = {}) {
    super(options);
    initWritable(this, options);
    if (options.allowHalfOpen === false) this.once("end", () => this.end());
  }
}
for (const k of Object.getOwnPropertyNames(Writable.prototype)) {
  if (k === "constructor" || k === "destroy" || k === "_destroy" || k === "destroyed" || k === "closed" || k === "errored") continue;
  Object.defineProperty(Duplex.prototype, k, Object.getOwnPropertyDescriptor(Writable.prototype, k));
}
Duplex.prototype.destroy = function (error, cb) {
  const r = this._readableState;
  const w = this._writableState;
  if (r.destroyed && w.destroyed) { if (typeof cb === "function") cb(); return this; }
  r.destroyed = w.destroyed = true;
  if (error) r.errored = w.errored = error;
  this.readable = this.writable = false;
  const done = (e) => {
    if (e && !r.errored) r.errored = w.errored = e;
    nextTick(() => {
      if (r.errored) this.emit("error", r.errored);
      r.closed = w.closed = true;
      if (r.emitClose) this.emit("close");
    });
  };
  try { this._destroy(error || null, done); } catch (e) { done(e); }
  return this;
};
Object.defineProperty(Duplex.prototype, "destroyed", { get() { return this._readableState.destroyed; }, configurable: true });
Object.defineProperty(Duplex.prototype, "closed", { get() { return this._readableState.closed; }, configurable: true });
Object.defineProperty(Duplex.prototype, "errored", { get() { return this._readableState.errored; }, configurable: true });
Duplex.from = (x) => { if (x instanceof Duplex) return x; return Readable.from(x); };

class Transform extends Duplex {
  constructor(options = {}) {
    super(options);
    if (typeof options.transform === "function") this._transform = options.transform;
    if (typeof options.flush === "function") this._flush = options.flush;
    this._readableState.sync = false;
  }
  _transform() { throw err("ERR_METHOD_NOT_IMPLEMENTED", "The _transform() method is not implemented"); }
  _write(chunk, enc, cb) {
    this._transform(chunk, enc, (e, data) => {
      if (e) return cb(e);
      if (data !== undefined && data !== null) this.push(data);
      cb();
    });
  }
  _final(cb) {
    const done = (e, data) => { if (e) return cb(e); if (data !== undefined && data !== null) this.push(data); this.push(null); cb(); };
    if (typeof this._flush === "function") this._flush(done); else done();
  }
  _read() {}
}
class PassThrough extends Transform {
  _transform(chunk, enc, cb) { cb(null, chunk); }
}

function finished(stream, opts, cb) {
  if (typeof opts === "function") { cb = opts; opts = {}; }
  let called = false;
  const done = (e) => { if (called) return; called = true; cb.call(stream, e); };
  const r = stream._readableState;
  const w = stream._writableState;
  const needR = r && opts.readable !== false;
  const needW = w && opts.writable !== false;
  let rDone = !needR || r.endEmitted;
  let wDone = !needW || w.finished;
  const check = () => { if (rDone && wDone) done(); };
  stream.on("end", () => { rDone = true; check(); });
  stream.on("finish", () => { wDone = true; check(); });
  stream.on("error", done);
  stream.on("close", () => { if (!(rDone && wDone)) done(err("ERR_STREAM_PREMATURE_CLOSE", "Premature close")); else done(); });
  if ((r && r.destroyed && !r.endEmitted) || (w && w.destroyed && !w.finished)) { if (r && r.errored || w && w.errored) done((r && r.errored) || (w && w.errored)); }
  check();
  return () => {};
}

function pipeline(...streams) {
  let cb = typeof streams[streams.length - 1] === "function" ? streams.pop() : null;
  if (streams.length === 1 && Array.isArray(streams[0])) streams = streams[0];
  const resolved = streams.map((s, i) => {
    if (typeof s === "function") return s;
    if (s[Symbol.asyncIterator] && !(s instanceof Stream) && typeof s.pipe !== "function") return s;
    return s;
  });
  let current = resolved[0];
  if (typeof current === "function") current = current();
  if (!(current instanceof Stream) && (current[Symbol.asyncIterator] || current[Symbol.iterator])) current = Readable.from(current);
  const all = [current];
  for (let i = 1; i < resolved.length; i++) {
    let next = resolved[i];
    if (typeof next === "function") {
      const out = next(current);
      if (out && typeof out.then === "function") { out.then((v) => { }, (e) => destroyAll(e)); next = null; }
      else next = out instanceof Stream ? out : Readable.from(out);
    }
    if (next) { current.pipe(next); current = next; all.push(next); }
  }
  let finishedCalled = false;
  const fin = (e) => { if (finishedCalled) return; finishedCalled = true; if (e) for (const s of all) if (!s.destroyed) s.destroy(); if (cb) cb(e); };
  const destroyAll = fin;
  for (const s of all) s.on("error", fin);
  const last = all[all.length - 1];
  if (last._writableState) last.on("finish", () => fin());
  else last.on("end", () => fin());
  return last;
}

const promises = {
  pipeline: (...s) => new Promise((resolve, reject) => pipeline(...s, (e) => (e ? reject(e) : resolve()))),
  finished: (s, o) => new Promise((resolve, reject) => finished(s, o || {}, (e) => (e ? reject(e) : resolve()))),
};

Stream.Stream = Stream;
Stream.Readable = Readable;
Stream.Writable = Writable;
Stream.Duplex = Duplex;
Stream.Transform = Transform;
Stream.PassThrough = PassThrough;
Stream.pipeline = pipeline;
Stream.finished = finished;
Stream.promises = promises;
Stream.addAbortSignal = (signal, stream) => { signal.addEventListener("abort", () => stream.destroy(Object.assign(new Error("The operation was aborted"), { name: "AbortError", code: "ABORT_ERR" })), { once: true }); return stream; };
Stream.isReadable = (s) => !!(s && s.readable && !s.destroyed);
Stream.isErrored = (s) => !!(s && s.errored);
Stream.isDisturbed = (s) => !!(s && s._readableState && s._readableState.didRead);
Stream.compose = (...s) => pipeline(...s);
Stream.makeReadableState = makeReadableState;
Stream.makeWritableState = makeWritableState;
module.exports = Stream;
