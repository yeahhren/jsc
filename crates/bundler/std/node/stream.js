"use strict";
const EventEmitter = require("events");
const eeEmit = EventEmitter.prototype.emit;
const arrayIterProto = Object.getPrototypeOf([][Symbol.iterator]());
const arrayIterNext = arrayIterProto.next;

const kShapeMode = __host.fn("events.shapeKey")();
const kPreset = Symbol("kPreset");
function Stream(opts) {
  const p = this[kPreset];
  if (p !== undefined && this._events === undefined) {
    if (p === 1) this._events = { __proto__: null, close: undefined, error: undefined, data: undefined, end: undefined, readable: undefined };
    else if (p === 2) this._events = { __proto__: null, close: undefined, error: undefined, prefinish: undefined, finish: undefined, drain: undefined };
    else this._events = { __proto__: null, close: undefined, error: undefined, prefinish: undefined, finish: undefined, drain: undefined, data: undefined, end: undefined, readable: undefined };
  }
  EventEmitter.call(this, opts);
}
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


const isBuffer = Buffer.isBuffer;
function invalidChunk(chunk) { return err("ERR_INVALID_ARG_TYPE", "The \"chunk\" argument must be of type string or an instance of Buffer, TypedArray, or DataView. Received " + (typeof chunk === "object" ? "an instance of " + (chunk && chunk.constructor && chunk.constructor.name) : "type " + typeof chunk + " (" + String(chunk) + ")"), TypeError); }
function err(code, message, Base = Error) { return Object.assign(new Base(message), { code }); }

function makeReadableState(options, isDuplex) {
  const objectMode = !!(options.objectMode || options.readableObjectMode);
  let hwm = options.highWaterMark;
  if ((hwm === undefined || hwm === null) && isDuplex) hwm = options.readableHighWaterMark;
  return {
    objectMode, highWaterMark: hwm !== undefined && hwm !== null ? Math.floor(hwm) : objectMode ? 16 : 16384,
    buffer: [], bufferIndex: 0, length: 0, pipes: [], awaitDrainWriters: null, multiAwaitDrain: false,
    flowing: null, paused: null, ended: false, endEmitted: false, reading: false, constructed: true, sync: true,
    needReadable: false, emittedReadable: false, readableListening: false, resumeScheduled: false, readableTick: false,
    errorEmitted: false, emitClose: options.emitClose !== false, autoDestroy: options.autoDestroy !== false,
    destroyed: false, errored: null, closed: false, closeEmitted: false,
    defaultEncoding: options.defaultEncoding || "utf8", readingMore: false, dataEmitted: false,
    decoder: null, encoding: null, pipeData: null,
  };
}

function readableAddChunk(stream, chunk, encoding, addToFront) {
  const s = stream._readableState;
  let e;
  if (!s.objectMode) {
    if (!chunk) { if (chunk !== null && chunk !== undefined && chunk !== "") e = invalidChunk(chunk); }
    else if (isBuffer(chunk)) encoding = "";
    else if (typeof chunk === "string") {
      encoding = encoding || s.defaultEncoding;
      if (s.encoding !== encoding) {
        if (addToFront && s.encoding) chunk = Buffer.from(chunk, encoding).toString(s.encoding);
        else { chunk = Buffer.from(chunk, encoding); encoding = ""; }
      }
    } else if (ArrayBuffer.isView(chunk)) { chunk = Buffer.from(chunk.buffer, chunk.byteOffset, chunk.byteLength); encoding = ""; }
    else e = invalidChunk(chunk);
  }
  if (e) errorOrDestroy(stream, e);
  else if (!chunk && chunk === null) { s.reading = false; onEofChunk(stream, s); }
  else if (s.objectMode || (chunk && chunk.length > 0)) {
    if (addToFront) {
      if (s.endEmitted) errorOrDestroy(stream, err("ERR_STREAM_UNSHIFT_AFTER_END_EVENT", "stream.unshift() after end event"));
      else if (s.destroyed || s.errored) return false;
      else addChunk(stream, s, chunk, true);
    } else if (s.ended) errorOrDestroy(stream, err("ERR_STREAM_PUSH_AFTER_EOF", "stream.push() after EOF"));
    else if (s.destroyed || s.errored) return false;
    else {
      if (s.reading) s.reading = false;
      if (s.decoder && !encoding) {
        chunk = s.decoder.write(chunk);
        if (s.objectMode || chunk.length !== 0) addChunk(stream, s, chunk, false);
        else maybeReadMore(stream, s);
      } else addChunk(stream, s, chunk, false);
    }
  } else if (!addToFront) {
    s.reading = false;
    maybeReadMore(stream, s);
  }
  return !s.ended && (s.length < s.highWaterMark || s.length === 0);
}

function addChunk(stream, s, chunk, addToFront) {
  if (s.flowing && s.length === 0 && !s.sync && hasData(stream)) {
    if (s.multiAwaitDrain) s.awaitDrainWriters.clear();
    else if (s.awaitDrainWriters) s.awaitDrainWriters = null;
    if (!s.dataEmitted) s.dataEmitted = true;
    stream.emit("data", chunk);
  } else {
    s.length += s.objectMode ? 1 : chunk.length;
    if (addToFront) {
      if (s.bufferIndex > 0) s.buffer[--s.bufferIndex] = chunk;
      else s.buffer.unshift(chunk);
    } else s.buffer.push(chunk);
    if (s.needReadable) emitReadable(stream);
  }
  maybeReadMore(stream, s);
}

function hasData(stream) {
  const e = stream._events;
  if (!e) return stream.listenerCount("data") > 0;
  return e.data !== undefined;
}

function callRead(stream, s) {
  try { stream._read(s.highWaterMark); } catch (e) { errorOrDestroy(stream, e); }
}

function computeNewHighWaterMark(n) {
  if (n > 0x40000000) throw err("ERR_OUT_OF_RANGE", "The value of \"size\" is out of range. It must be <= 1GiB. Received " + n, RangeError);
  n--;
  n |= n >>> 1; n |= n >>> 2; n |= n >>> 4; n |= n >>> 8; n |= n >>> 16;
  return n + 1;
}

function howMuchToRead(n, s) {
  if (n <= 0 || (s.length === 0 && s.ended)) return 0;
  if (s.objectMode) return 1;
  if (n !== n) {
    if (s.flowing && s.length) return s.buffer[s.bufferIndex].length;
    return s.length;
  }
  if (n <= s.length) return n;
  return s.ended ? s.length : 0;
}

function onEofChunk(stream, s) {
  if (s.ended) return;
  if (s.decoder) {
    const chunk = s.decoder.end();
    if (chunk && chunk.length) { s.buffer.push(chunk); s.length += s.objectMode ? 1 : chunk.length; }
  }
  s.ended = true;
  if (s.sync) emitReadable(stream);
  else { s.needReadable = false; s.emittedReadable = true; emitReadableNT(stream); }
}

function emitReadable(stream) {
  const s = stream._readableState;
  if (!s.emittedReadable) {
    if (s.readableTick && s.flowing && !s.readableListening) return;
    s.needReadable = false;
    s.emittedReadable = true;
    s.readableTick = true;
    process.nextTick(emitReadableNT, stream);
  } else if (s.needReadable) s.needReadable = false;
}

function emitReadableNT(stream) {
  const s = stream._readableState;
  s.readableTick = false;
  if (!s.destroyed && !s.errored && (s.length || s.ended)) { stream.emit("readable"); s.emittedReadable = false; }
  s.needReadable = !s.flowing && !s.ended && s.length <= s.highWaterMark;
  flow(stream);
}

function maybeReadMore(stream, s) {
  if (!s.readingMore && s.constructed) { s.readingMore = true; process.nextTick(maybeReadMoreNT, stream, s); }
}

function maybeReadMoreNT(stream, s) {
  while (!s.reading && !s.ended && (s.length < s.highWaterMark || (s.flowing && s.length === 0))) {
    const len = s.length;
    stream.read(0);
    if (len === s.length) break;
  }
  s.readingMore = false;
}

function fromList(n, s) {
  if (s.length === 0) return null;
  const buf = s.buffer;
  const len = buf.length;
  let idx = s.bufferIndex;
  let ret;
  if (s.objectMode) { ret = buf[idx]; buf[idx++] = null; }
  else if (!n || n >= s.length) {
    if (s.decoder) { ret = ""; while (idx < len) { ret += buf[idx]; buf[idx++] = null; } }
    else if (len - idx === 0) ret = Buffer.alloc(0);
    else if (len - idx === 1) { ret = buf[idx]; buf[idx++] = null; }
    else {
      ret = Buffer.allocUnsafe(s.length);
      let i = 0;
      while (idx < len) { const d = buf[idx]; ret.set(d, i); i += d.length; buf[idx++] = null; }
    }
  } else if (n < buf[idx].length) {
    ret = buf[idx].slice(0, n);
    buf[idx] = buf[idx].slice(n);
  } else if (n === buf[idx].length) { ret = buf[idx]; buf[idx++] = null; }
  else if (s.decoder) {
    ret = "";
    while (idx < len) {
      const str = buf[idx];
      if (n > str.length) { ret += str; n -= str.length; buf[idx++] = null; }
      else {
        if (n === str.length) { ret += str; buf[idx++] = null; }
        else { ret += str.slice(0, n); buf[idx] = str.slice(n); }
        break;
      }
    }
  } else {
    ret = Buffer.allocUnsafe(n);
    const retLen = n;
    while (idx < len) {
      const d = buf[idx];
      if (n > d.length) { ret.set(d, retLen - n); n -= d.length; buf[idx++] = null; }
      else {
        if (n === d.length) { ret.set(d, retLen - n); buf[idx++] = null; }
        else { ret.set(new Uint8Array(d.buffer, d.byteOffset, n), retLen - n); buf[idx] = d.slice(n); }
        break;
      }
    }
  }
  if (idx === len) { if (len === 1) buf.pop(); else buf.length = 0; s.bufferIndex = 0; }
  else if (idx > 1024) { compact(buf, idx); s.bufferIndex = 0; }
  else s.bufferIndex = idx;
  return ret;
}

function endReadable(stream) {
  const s = stream._readableState;
  if (!s.endEmitted) { s.ended = true; process.nextTick(endReadableNT, s, stream); }
}

function endReadableNT(s, stream) {
  if (!s.errored && !s.closeEmitted && !s.endEmitted && s.length === 0) {
    s.endEmitted = true;
    stream.readable = false;
    stream.emit("end");
    if (stream.writable && stream.allowHalfOpen === false) process.nextTick(endWritableNT, stream);
    else if (s.autoDestroy) {
      const w = stream._writableState;
      if (!w || (w.autoDestroy && w.finished)) stream.destroy();
    }
  }
}

function endWritableNT(stream) { if (stream.writable && !stream.writableEnded && !stream.destroyed) stream.end(); }

function flow(stream) {
  const s = stream._readableState;
  if (s.objectMode) { flowObj(stream, s); return; }
  while (s.flowing && stream.read() !== null);
}

function flowObj(stream, s) {
  while (s.flowing) {
    if (stream.read !== readableRead || stream._readableState !== s) { if (stream.read() === null) return; continue; }
    if (s.emittedReadable) s.emittedReadable = false;
    let len = s.length;
    if (len === 0 && s.ended) { endReadable(stream); return; }
    let n = 1;
    if (!s.ended && !s.reading && !s.destroyed && !s.errored && s.constructed && (s.needReadable || len === 0 || len - 1 < s.highWaterMark)) {
      s.reading = true;
      s.sync = true;
      if (len === 0 && !s.needReadable) s.needReadable = true;
      try { stream._read(s.highWaterMark); } catch (e) { errorOrDestroy(stream, e); }
      s.sync = false;
      len = s.length;
      if (!s.reading && len === 0 && s.ended) n = 0;
    }
    if (n === 0 || len === 0) {
      s.needReadable = len <= s.highWaterMark;
      if (len === 0) { if (!s.ended) { if (!s.needReadable) s.needReadable = true; } else endReadable(stream); }
      return;
    }
    const buf = s.buffer;
    const idx = s.bufferIndex;
    const ret = buf[idx];
    if (idx + 1 === buf.length) { if (idx === 0) buf.pop(); else { buf.length = 0; s.bufferIndex = 0; } }
    else { buf[idx] = null; if (idx + 1 > 1024) { compact(buf, idx + 1); s.bufferIndex = 0; } else s.bufferIndex = idx + 1; }
    s.length = --len;
    if (s.multiAwaitDrain) s.awaitDrainWriters.clear();
    else if (s.awaitDrainWriters) s.awaitDrainWriters = null;
    if (len === 0) { if (!s.ended) { if (!s.needReadable) s.needReadable = true; } else endReadable(stream); }
    if (!s.errorEmitted && !s.closeEmitted) {
      if (!s.dataEmitted) s.dataEmitted = true;
      const e = stream._events;
      const d = e ? e.data : undefined;
      if (d !== undefined && d === s.pipeData && stream.emit === eeEmit) d(ret);
      else stream.emit("data", ret);
    }
  }
}

function compact(buf, from) {
  const rem = buf.length - from;
  for (let j = 0; j < rem; j++) buf[j] = buf[from + j];
  buf.length = rem;
}

function resumeNT(stream, s) {
  if (!s.reading) stream.read(0);
  s.resumeScheduled = false;
  stream.emit("resume");
  flow(stream);
  if (s.flowing && !s.reading) stream.read(0);
}

function nReadingNextTick(stream) { stream.read(0); }

function updateReadableListening(stream) {
  const s = stream._readableState;
  s.readableListening = stream.listenerCount("readable") > 0;
  if (s.resumeScheduled && s.paused === false) s.flowing = true;
  else if (stream.listenerCount("data") > 0) stream.resume();
  else if (!s.readableListening) s.flowing = null;
}

function pipeOnDrain(src, dest) {
  return function pipeOnDrainFunctionResult() {
    const s = src._readableState;
    if (s.awaitDrainWriters === dest) s.awaitDrainWriters = null;
    else if (s.multiAwaitDrain) s.awaitDrainWriters.delete(dest);
    if ((!s.awaitDrainWriters || s.awaitDrainWriters.size === 0) && src.listenerCount("data")) src.resume();
  };
}

class Readable extends Stream {
  constructor(options = {}) {
    super(options);
    if (options.lazyState === true) { this.readable = true; return; }
    this._readableState = makeReadableState(options, this instanceof Duplex);
    this.readable = true;
    if (typeof options.read === "function") this._read = options.read;
    if (typeof options.destroy === "function") this._destroy = options.destroy;
    if (typeof options.construct === "function") this._construct = options.construct;
    if (options.encoding) this.setEncoding(options.encoding);
    if (options.signal) options.signal.addEventListener("abort", () => this.destroy(abortError()), { once: true });
  }
  get readableEnded() { return this._readableState.endEmitted; }
  get readableFlowing() { return this._readableState.flowing; }
  set readableFlowing(v) { this._readableState.flowing = v; }
  get readableLength() { return this._readableState.length; }
  get readableHighWaterMark() { return this._readableState.highWaterMark; }
  get readableObjectMode() { return this._readableState.objectMode; }
  get readableEncoding() { return this._readableState.encoding; }
  get destroyed() { return this._readableState.destroyed; }
  get closed() { return this._readableState.closed; }
  get errored() { return this._readableState.errored; }
  get readableAborted() { const s = this._readableState; return (s.destroyed || !!s.errored) && !s.endEmitted; }
  get readableDidRead() { return this._readableState.dataEmitted; }
  setEncoding(enc) {
    const { StringDecoder } = require("string_decoder");
    const decoder = new StringDecoder(enc);
    const s = this._readableState;
    s.decoder = decoder;
    s.encoding = decoder.encoding;
    let content = "";
    for (let i = s.bufferIndex; i < s.buffer.length; i++) content += decoder.write(s.buffer[i]);
    s.buffer.length = 0;
    s.bufferIndex = 0;
    if (content !== "") s.buffer.push(content);
    s.length = content.length;
    return this;
  }
  _read() { throw err("ERR_METHOD_NOT_IMPLEMENTED", "The _read() method is not implemented"); }
  push(chunk, encoding) {
    const s = this._readableState;
    const om = s.objectMode;
    if (chunk !== null && !s.ended && !s.destroyed && !s.errored && !s.decoder && (om || (isBuffer(chunk) && chunk.length > 0))) {
      if (s.reading) s.reading = false;
      const e = this._events;
      if (s.flowing && s.length === 0 && !s.sync && e && e.data !== undefined) {
        if (s.multiAwaitDrain) s.awaitDrainWriters.clear();
        else if (s.awaitDrainWriters) s.awaitDrainWriters = null;
        if (!s.dataEmitted) s.dataEmitted = true;
        const d = e.data;
        if (d === s.pipeData && this.emit === eeEmit) d(chunk);
        else this.emit("data", chunk);
      } else {
        s.length += om ? 1 : chunk.length;
        s.buffer.push(chunk);
        if (s.needReadable) {
          if (s.emittedReadable) s.needReadable = false;
          else if (!s.readableTick || !s.flowing || s.readableListening) emitReadable(this);
        }
      }
      if (!s.readingMore && s.constructed) { s.readingMore = true; process.nextTick(maybeReadMoreNT, this, s); }
      return !s.ended && (s.length < s.highWaterMark || s.length === 0);
    }
    return readableAddChunk(this, chunk, encoding, false);
  }
  unshift(chunk, encoding) { return readableAddChunk(this, chunk, encoding, true); }
  read(n) {
    const s = this._readableState;
    if (n === undefined) n = NaN;
    else if (!Number.isInteger(n)) n = Number.parseInt(n, 10);
    const nOrig = n;
    const om = s.objectMode;
    if (n > s.highWaterMark) s.highWaterMark = computeNewHighWaterMark(n);
    if (n !== 0) { if (s.emittedReadable) s.emittedReadable = false; }
    else if (s.needReadable && ((s.highWaterMark !== 0 ? s.length >= s.highWaterMark : s.length > 0) || s.ended)) {
      if (s.length === 0 && s.ended) endReadable(this);
      else emitReadable(this);
      return null;
    }
    if (om) n = n <= 0 || (s.length === 0 && s.ended) ? 0 : 1;
    else n = howMuchToRead(n, s);
    if (n === 0 && s.ended) {
      if (s.length === 0) endReadable(this);
      return null;
    }
    if (s.ended || s.reading || s.destroyed || s.errored || !s.constructed) {}
    else if (s.needReadable || s.length === 0 || s.length - n < s.highWaterMark) {
      s.reading = true;
      s.sync = true;
      if (s.length === 0 && !s.needReadable) s.needReadable = true;
      try { this._read(s.highWaterMark); } catch (e) { errorOrDestroy(this, e); }
      s.sync = false;
      if (!s.reading) {
        if (om) n = nOrig <= 0 || (s.length === 0 && s.ended) ? 0 : 1;
        else n = howMuchToRead(nOrig, s);
      }
    }
    let got = false;
    let ret = null;
    if (n > 0 && s.length !== 0) {
      got = true;
      if (om) {
        const buf = s.buffer;
        const idx = s.bufferIndex;
        ret = buf[idx];
        if (idx + 1 === buf.length) { if (idx === 0) buf.pop(); else { buf.length = 0; s.bufferIndex = 0; } }
        else { buf[idx] = null; if (idx + 1 > 1024) { compact(buf, idx + 1); s.bufferIndex = 0; } else s.bufferIndex = idx + 1; }
      } else ret = fromList(n, s);
    }
    if (!got) {
      s.needReadable = s.length <= s.highWaterMark;
      n = 0;
    } else {
      s.length -= n;
      if (s.multiAwaitDrain) s.awaitDrainWriters.clear();
      else if (s.awaitDrainWriters) s.awaitDrainWriters = null;
    }
    if (s.length === 0) {
      if (!s.ended) { if (!s.needReadable) s.needReadable = true; }
      else if (nOrig !== n) endReadable(this);
    }
    if (got && !s.errorEmitted && !s.closeEmitted) {
      if (!s.dataEmitted) s.dataEmitted = true;
      const e = this._events;
      const d = e ? e.data : undefined;
      if (d !== undefined && d === s.pipeData && this.emit === eeEmit) d(ret);
      else this.emit("data", ret);
    }
    return ret;
  }
  on(ev, fn) {
    const res = super.on(ev, fn);
    const s = this._readableState;
    if (ev === "data") {
      s.readableListening = this.listenerCount("readable") > 0;
      if (s.flowing !== false) this.resume();
    } else if (ev === "readable") {
      if (!s.endEmitted && !s.readableListening) {
        s.readableListening = s.needReadable = true;
        s.flowing = false;
        s.emittedReadable = false;
        if (s.length) emitReadable(this);
        else if (!s.reading) process.nextTick(nReadingNextTick, this);
      }
    }
    return res;
  }
  addListener(ev, fn) { return this.on(ev, fn); }
  removeListener(ev, fn) {
    const res = super.removeListener(ev, fn);
    if (ev === "readable") process.nextTick(updateReadableListening, this);
    return res;
  }
  off(ev, fn) { return this.removeListener(ev, fn); }
  removeAllListeners(ev) {
    const res = super.removeAllListeners.apply(this, arguments);
    if (ev === "readable" || ev === undefined) process.nextTick(updateReadableListening, this);
    return res;
  }
  resume() {
    const s = this._readableState;
    if (!s.flowing) {
      s.flowing = !s.readableListening;
      if (!s.resumeScheduled) { s.resumeScheduled = true; process.nextTick(resumeNT, this, s); }
    }
    s.paused = false;
    return this;
  }
  pause() {
    const s = this._readableState;
    if (s.flowing !== false) { s.flowing = false; this.emit("pause"); }
    s.paused = true;
    return this;
  }
  isPaused() { const s = this._readableState; return s.paused === true || s.flowing === false; }
  pipe(dest, pipeOpts) {
    const src = this;
    const s = this._readableState;
    if (s.pipes.length === 1 && !s.multiAwaitDrain) {
      s.multiAwaitDrain = true;
      s.awaitDrainWriters = new Set(s.awaitDrainWriters ? [s.awaitDrainWriters] : []);
    }
    s.pipes.push(dest);
    const doEnd = (!pipeOpts || pipeOpts.end !== false) && dest !== process.stdout && dest !== process.stderr;
    let ondrain;
    let cleanedUp = false;
    const unpipe = () => { src.unpipe(dest); };
    const onend = () => { dest.end(); };
    const endFn = doEnd ? onend : unpipe;
    const onunpipe = (readable, info) => { if (readable === src && info && info.hasUnpiped === false) { info.hasUnpiped = true; cleanup(); } };
    const ondata = (chunk) => { if (dest.write(chunk) === false) pause(); };
    const onerror = (er) => {
      unpipe();
      dest.removeListener("error", onerror);
      if (dest.listenerCount("error") === 0) {
        const ds = dest._writableState || dest._readableState;
        if (ds && !ds.errorEmitted) errorOrDestroy(dest, er);
        else dest.emit("error", er);
      }
    };
    const onclose = () => { dest.removeListener("finish", onfinish); unpipe(); };
    const onfinish = () => { dest.removeListener("close", onclose); unpipe(); };
    function cleanup() {
      dest.removeListener("close", onclose);
      dest.removeListener("finish", onfinish);
      if (ondrain) dest.removeListener("drain", ondrain);
      dest.removeListener("error", onerror);
      dest.removeListener("unpipe", onunpipe);
      src.removeListener("end", onend);
      src.removeListener("end", unpipe);
      src.removeListener("data", ondata);
      if (s.pipeData === ondata) s.pipeData = null;
      cleanedUp = true;
      if (ondrain && s.awaitDrainWriters && (!dest._writableState || dest._writableState.needDrain)) ondrain();
    }
    function pause() {
      if (!cleanedUp) {
        if (s.pipes.length === 1 && s.pipes[0] === dest) { s.awaitDrainWriters = dest; s.multiAwaitDrain = false; }
        else if (s.pipes.length > 1 && s.pipes.includes(dest)) s.awaitDrainWriters.add(dest);
        src.pause();
      }
      if (!ondrain) { ondrain = pipeOnDrain(src, dest); dest.on("drain", ondrain); }
    }
    if (s.endEmitted) process.nextTick(endFn);
    else src.once("end", endFn);
    dest.on("unpipe", onunpipe);
    src.on("data", ondata);
    s.pipeData = ondata;
    if (typeof dest.prependListener === "function") dest.prependListener("error", onerror);
    else dest.on("error", onerror);
    dest.once("close", onclose);
    dest.once("finish", onfinish);
    dest.emit("pipe", src);
    if (dest.writableNeedDrain === true) pause();
    else if (!s.flowing) src.resume();
    return dest;
  }
  unpipe(dest) {
    const s = this._readableState;
    if (s.pipes.length === 0) return this;
    if (!dest) {
      const dests = s.pipes;
      s.pipes = [];
      this.pause();
      for (let i = 0; i < dests.length; i++) dests[i].emit("unpipe", this, { hasUnpiped: false });
      return this;
    }
    const index = s.pipes.indexOf(dest);
    if (index === -1) return this;
    s.pipes.splice(index, 1);
    if (s.pipes.length === 0) this.pause();
    dest.emit("unpipe", this, { hasUnpiped: false });
    return this;
  }
  destroy(error, cb) { return destroyStream(this, error, cb); }
  _destroy(error, cb) { cb(error); }

  [Symbol.asyncIterator]() { return streamIterator(this, undefined); }
  iterator(options) { return streamIterator(this, options); }
  static from(iterable, opts) {
    if (typeof iterable === "string" || iterable instanceof Uint8Array) {
      return new Readable({ objectMode: true, ...opts, read() { this.push(iterable); this.push(null); } });
    }
    const isAsync = !!iterable[Symbol.asyncIterator];
    const it = isAsync ? iterable[Symbol.asyncIterator]() : iterable[Symbol.iterator]();
    const arr = !isAsync && Array.isArray(iterable) && Object.getPrototypeOf(it) === arrayIterProto && arrayIterProto.next === arrayIterNext && !Object.prototype.hasOwnProperty.call(it, "next");
    let ai = 0;
    let reading = false;
    let asyncValues = isAsync;
    const readable = new Readable({
      objectMode: true, highWaterMark: 1, ...opts,
      read() { if (!reading) { reading = true; if (asyncValues) next(); else nextSync(); } },
      destroy(e, cb) { if (typeof it.return === "function") Promise.resolve(it.return()).then(() => cb(e), () => cb(e)); else cb(e); },
    });
    function nextSync() {
      for (;;) {
        try {
          let value, done;
          if (arr && arrayIterProto.next === arrayIterNext) {
            if (ai >= 0 && ai < iterable.length) { value = iterable[ai++]; done = false; }
            else { ai = -1; done = true; }
          } else ({ value, done } = it.next());
          if (done) readable.push(null);
          else if (value && typeof value.then === "function") { asyncValues = true; firstAsync(value); }
          else {
            if (value === null) { reading = false; throw err("ERR_STREAM_NULL_VALUES", "May not write null values to stream", TypeError); }
            if (readable.push(value)) continue;
            reading = false;
          }
        } catch (e) { readable.destroy(e); }
        break;
      }
    }
    async function firstAsync(value) {
      try {
        const res = await value;
        if (res === null) { reading = false; throw err("ERR_STREAM_NULL_VALUES", "May not write null values to stream", TypeError); }
        if (readable.push(res)) { next(); return; }
        reading = false;
      } catch (e) { readable.destroy(e); }
    }
    function arrayStep() {
      if (ai >= 0 && ai < iterable.length) return { value: iterable[ai++], done: false };
      ai = -1;
      return { value: undefined, done: true };
    }
    async function next() {
      for (;;) {
        try {
          const { value, done } = isAsync ? await it.next() : arr && ai !== 0 ? arrayStep() : it.next();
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

function abortError() { return Object.assign(new Error("The operation was aborted"), { name: "AbortError", code: "ABORT_ERR" }); }
function streamFinished(stream) {
  if (stream.destroyed) return true;
  const r = stream._readableState;
  if (r && stream.readable && !r.endEmitted && !r.errored) return false;
  const w = stream._writableState;
  if (w && stream.writable && !w.ending && !w.errored) return false;
  return true;
}
function destroyer(stream, e) {
  if (stream.destroyed) return;
  if (!e && !streamFinished(stream)) e = abortError();
  stream.destroy(e);
}

function streamIterator(stream, options) {
  let wake = null;
  let error;
  let closed = false;
  let pending = 0;
  let tail = null;
  const onReadable = () => { if (wake !== null) { const w = wake; wake = null; w(); } };
  const park = (r) => { wake = r; };
  stream.on("readable", onReadable);
  const cleanup = finished(stream, { writable: false }, (e) => { error = e || null; onReadable(); });
  const close = (e) => {
    if (closed) return;
    closed = true;
    if ((e || !options || options.destroyOnReturn !== false) && (e === undefined || stream._readableState.autoDestroy)) destroyer(stream, null);
    else { stream.removeListener("readable", onReadable); cleanup(); }
  };
  async function step() {
    try {
      if (closed) return { value: undefined, done: true };
      for (;;) {
        const chunk = stream.destroyed ? null : stream.read();
        if (chunk !== null) return { value: chunk, done: false };
        if (error) { const e = error; close(e); throw e; }
        if (error === null) { close(null); return { value: undefined, done: true }; }
        await new Promise(park);
      }
    } catch (e) {
      if (!closed) { error = error ? error : e; close(error); }
      throw e;
    } finally {
      pending--;
    }
  }
  const it = {
    next() {
      if (pending++ > 0) return (tail = tail.then(step, step));
      return (tail = step());
    },
    return(value) {
      const run = () => { close(undefined); return { value, done: true }; };
      if (pending > 0) return (tail = tail.then(run, run));
      return Promise.resolve(run());
    },
    throw(e) {
      const run = () => { if (!closed) { error = error ? error : e; close(error); } throw e; };
      if (pending > 0) return (tail = tail.then(run, run));
      try { run(); } catch (x) { return Promise.reject(x); }
    },
    [Symbol.asyncIterator]() { return this; },
  };
  return it;
}

function nop() {}
let writeErr = null;
function destroyedErr(what) { return err("ERR_STREAM_DESTROYED", "Cannot call " + what + " after a stream was destroyed"); }

function emitErrorNT(stream, e) {
  const r = stream._readableState;
  const w = stream._writableState;
  if ((w && w.errorEmitted) || (r && r.errorEmitted)) return;
  if (w) w.errorEmitted = true;
  if (r) r.errorEmitted = true;
  stream.emit("error", e);
}
function emitCloseNT(stream) {
  const r = stream._readableState;
  const w = stream._writableState;
  if (w) w.closeEmitted = true;
  if (r) r.closeEmitted = true;
  if ((w && w.emitClose) || (r && r.emitClose)) stream.emit("close");
}
function emitErrorCloseNT(stream, e) { emitErrorNT(stream, e); emitCloseNT(stream); }
function destroyStream(stream, error, cb) {
  const r = stream._readableState;
  const w = stream._writableState;
  if ((w && w.destroyed) || (r && r.destroyed)) { if (typeof cb === "function") cb(); return stream; }
  if (error) { if (w && !w.errored) w.errored = error; if (r && !r.errored) r.errored = error; }
  if (w) { w.destroyed = true; stream.writable = false; }
  if (r) { r.destroyed = true; stream.readable = false; }
  let called = false;
  const onDestroy = (e) => {
    if (called) return;
    called = true;
    if (e) { if (w && !w.errored) w.errored = e; if (r && !r.errored) r.errored = e; }
    if (w) w.closed = true;
    if (r) r.closed = true;
    if (typeof cb === "function") cb(e);
    if (e) process.nextTick(emitErrorCloseNT, stream, e);
    else process.nextTick(emitCloseNT, stream);
  };
  try { stream._destroy(error || null, onDestroy); } catch (e) { onDestroy(e); }
  return stream;
}
function errorOrDestroy(stream, e, sync) {
  const r = stream._readableState;
  const w = stream._writableState;
  if ((w && w.destroyed) || (r && r.destroyed)) return;
  if ((r && r.autoDestroy) || (w && w.autoDestroy)) stream.destroy(e);
  else if (e) {
    if (w && !w.errored) w.errored = e;
    if (r && !r.errored) r.errored = e;
    if (sync) process.nextTick(emitErrorNT, stream, e);
    else emitErrorNT(stream, e);
  }
}

function makeWritableState(options, isDuplex) {
  const objectMode = !!(options.objectMode || options.writableObjectMode);
  let hwm = options.highWaterMark;
  if (hwm === undefined || hwm === null) hwm = isDuplex ? options.writableHighWaterMark : undefined;
  return {
    objectMode, highWaterMark: hwm !== undefined && hwm !== null ? Math.floor(hwm) : objectMode ? 16 : 16384,
    finalCalled: false, needDrain: false, ending: false, ended: false, finished: false, destroyed: false,
    decodeStrings: options.decodeStrings !== false, defaultEncoding: options.defaultEncoding || "utf8",
    length: 0, writing: false, corked: 0, sync: true, bufferProcessing: false,
    onwrite: null, writecb: null, writelen: 0, afterWriteTickInfo: null,
    queue: [], queueIndex: 0, allBuffers: true, allNoop: true, pendingcb: 0, constructed: true,
    prefinished: false, errorEmitted: false, emitClose: options.emitClose !== false, autoDestroy: options.autoDestroy !== false,
    errored: null, closed: false, closeEmitted: false, onFinished: null, tlen: 0, tcb: null,
  };
}

function initWritable(self, options, isDuplex) {
  self._writableState = makeWritableState(options, isDuplex);
  self.writable = true;
  if (typeof options.write === "function") self._write = options.write;
  if (typeof options.writev === "function") self._writev = options.writev;
  if (typeof options.final === "function") self._final = options.final;
  if (typeof options.destroy === "function") self._destroy = options.destroy;
}

function onwriteOf(stream, s) {
  if (s.onwrite) return s.onwrite;
  return (s.onwrite = (er) => {
    const cb = s.writecb;
    if (!cb || er || stream._writableState !== s) { onwrite(stream, er); return; }
    const sync = s.sync;
    s.writing = false;
    s.writecb = null;
    s.length -= s.writelen;
    if (s.queue.length > s.queueIndex) clearBuffer(stream, s);
    if (sync) {
      const info = s.afterWriteTickInfo;
      if (info) {
        if (cb === nop) { s.pendingcb--; return; }
        if (info.cb === cb) { info.count++; return; }
      }
      s.afterWriteTickInfo = { count: 1, cb, stream, state: s };
      process.nextTick(afterWriteTick, s.afterWriteTickInfo);
    } else afterWrite(stream, s, 1, cb);
  });
}

function writeImpl(stream, chunk, encoding, cb) {
  const s = stream._writableState;
  if (!encoding) {
    encoding = s.defaultEncoding;
    if (!cb || typeof cb !== "function") cb = nop;
  } else if (typeof encoding === "function") { cb = encoding; encoding = s.defaultEncoding; }
  else {
    if (encoding !== "buffer" && !Buffer.isEncoding(encoding)) throw err("ERR_UNKNOWN_ENCODING", "Unknown encoding: " + encoding, TypeError);
    if (!cb || typeof cb !== "function") cb = nop;
  }
  if (!chunk && chunk === null) throw err("ERR_STREAM_NULL_VALUES", "May not write null values to stream", TypeError);
  if (!s.objectMode) {
    if (isBuffer(chunk)) encoding = "buffer";
    else if (typeof chunk === "string") { if (s.decodeStrings !== false) { chunk = Buffer.from(chunk, encoding); encoding = "buffer"; } }
    else if (ArrayBuffer.isView(chunk)) { chunk = Buffer.from(chunk.buffer, chunk.byteOffset, chunk.byteLength); encoding = "buffer"; }
    else throw invalidChunk(chunk);
  }
  let e;
  if (s.ending) e = err("ERR_STREAM_WRITE_AFTER_END", "write after end");
  else if (s.destroyed) e = destroyedErr("write");
  if (e) { process.nextTick(cb, e); errorOrDestroy(stream, e, true); writeErr = e; return false; }
  s.pendingcb++;
  const len = s.objectMode ? 1 : chunk.length;
  s.length += len;
  if (s.writing || s.corked || s.errored || !s.constructed) {
    s.queue.push({ chunk, encoding, callback: cb });
    if (s.allBuffers && encoding !== "buffer") s.allBuffers = false;
    if (s.allNoop && cb !== nop) s.allNoop = false;
  } else {
    if (s.writelen !== len) s.writelen = len;
    s.writecb = cb;
    s.writing = true;
    s.sync = true;
    stream._write(chunk, encoding, s.onwrite || onwriteOf(stream, s));
    s.sync = false;
  }
  const ret = s.length < s.highWaterMark || s.length === 0;
  if (!ret) s.needDrain = true;
  return ret && !s.errored && !s.destroyed;
}

function write(chunk, encoding, cb) {
  const s = this._writableState;
  if (encoding || cb || chunk === null || s.ending || s.destroyed || s.writing || s.corked || s.errored || !s.constructed) return writeImpl(this, chunk, encoding, cb);
  let len, enc;
  if (s.objectMode) { len = 1; enc = s.defaultEncoding; }
  else if (isBuffer(chunk)) { len = chunk.length; enc = "buffer"; }
  else return writeImpl(this, chunk, encoding, cb);
  s.pendingcb++;
  s.length += len;
  if (s.writelen !== len) s.writelen = len;
  s.writecb = nop;
  s.writing = true;
  s.sync = true;
  if (this._write === transformWrite) {
    const r = this._readableState;
    s.tlen = r.length;
    this._transform(chunk, enc, s.tcb || transformCbOf(this, r, s));
  } else this._write(chunk, enc, s.onwrite || onwriteOf(this, s));
  s.sync = false;
  const ret = s.length < s.highWaterMark || s.length === 0;
  if (!ret) s.needDrain = true;
  return ret && !s.errored && !s.destroyed;
}

function doWrite(stream, s, writev, len, chunk, encoding, cb) {
  s.writelen = len;
  s.writecb = cb;
  s.writing = true;
  s.sync = true;
  const done = s.onwrite || onwriteOf(stream, s);
  if (s.destroyed) done(destroyedErr("write"));
  else if (writev) stream._writev(chunk, done);
  else stream._write(chunk, encoding, done);
  s.sync = false;
}

function onwriteError(stream, s, er, cb) {
  --s.pendingcb;
  cb(er);
  errorBuffer(s);
  errorOrDestroy(stream, er);
}

function onwrite(stream, er) {
  const s = stream._writableState;
  const cb = s.writecb;
  if (!cb) { errorOrDestroy(stream, err("ERR_MULTIPLE_CALLBACK", "Callback called multiple times")); return; }
  const sync = s.sync;
  s.writing = false;
  s.writecb = null;
  s.length -= s.writelen;
  s.writelen = 0;
  if (er) {
    if (!s.errored) s.errored = er;
    const r = stream._readableState;
    if (r && !r.errored) r.errored = er;
    if (sync) process.nextTick(onwriteError, stream, s, er, cb);
    else onwriteError(stream, s, er, cb);
    return;
  }
  if (s.queue.length > s.queueIndex) clearBuffer(stream, s);
  if (sync) {
    const info = s.afterWriteTickInfo;
    if (info) {
      if (cb === nop) { s.pendingcb--; return; }
      if (info.cb === cb) { info.count++; return; }
    }
    s.afterWriteTickInfo = { count: 1, cb, stream, state: s };
    process.nextTick(afterWriteTick, s.afterWriteTickInfo);
  } else afterWrite(stream, s, 1, cb);
}

function afterWriteTick(info) {
  info.state.afterWriteTickInfo = null;
  afterWrite(info.stream, info.state, info.count, info.cb);
}

function afterWrite(stream, s, count, cb) {
  if (s.needDrain && s.length === 0 && !s.ending && !stream.destroyed) { s.needDrain = false; stream.emit("drain"); }
  while (count-- > 0) { s.pendingcb--; cb(null); }
  if (s.destroyed) errorBuffer(s);
  finishMaybe(stream, s);
}

function errorBuffer(s) {
  if (s.writing) return;
  const q = s.queue;
  for (let n = s.queueIndex; n < q.length; ++n) {
    const rec = q[n];
    s.length -= s.objectMode ? 1 : rec.chunk.length;
    rec.callback(s.errored || destroyedErr("write"));
  }
  const fin = s.onFinished;
  if (fin !== null) {
    s.onFinished = null;
    for (let i = 0; i < fin.length; i++) fin[i](s.errored || destroyedErr("end"));
  }
  resetBuffer(s);
}

function resetBuffer(s) {
  s.queue = [];
  s.queueIndex = 0;
  s.allBuffers = true;
  s.allNoop = true;
}

function clearBuffer(stream, s) {
  if (s.corked || s.bufferProcessing || s.destroyed || !s.constructed) return;
  const buffered = s.queue;
  let i = s.queueIndex;
  const n = buffered.length - i;
  if (!n) return;
  s.bufferProcessing = true;
  if (n > 1 && stream._writev) {
    s.pendingcb -= n - 1;
    const from = i;
    const callback = s.allNoop ? nop : (e) => { for (let k = from; k < buffered.length; ++k) buffered[k].callback(e); };
    const chunks = s.allNoop && i === 0 ? buffered : buffered.slice(i);
    chunks.allBuffers = s.allBuffers;
    doWrite(stream, s, true, s.length, chunks, "", callback);
    resetBuffer(s);
  } else {
    do {
      const rec = buffered[i];
      buffered[i++] = null;
      doWrite(stream, s, false, s.objectMode ? 1 : rec.chunk.length, rec.chunk, rec.encoding, rec.callback);
    } while (i < buffered.length && !s.writing);
    if (i === buffered.length) resetBuffer(s);
    else if (i > 256) { buffered.splice(0, i); s.queueIndex = 0; }
    else s.queueIndex = i;
  }
  s.bufferProcessing = false;
}

function needFinish(s) {
  return s.ending && !s.destroyed && s.constructed && s.length === 0 && !s.errored && s.queue.length === 0 && !s.finished && !s.writing && !s.errorEmitted && !s.closeEmitted;
}

function callFinal(stream, s) {
  let called = false;
  const onFinish = (e) => {
    if (called) { errorOrDestroy(stream, e || err("ERR_MULTIPLE_CALLBACK", "Callback called multiple times")); return; }
    called = true;
    s.pendingcb--;
    if (e) {
      const fin = s.onFinished;
      s.onFinished = null;
      if (fin !== null) for (let i = 0; i < fin.length; i++) fin[i](e);
      errorOrDestroy(stream, e, s.sync);
    } else if (needFinish(s)) {
      s.prefinished = true;
      stream.emit("prefinish");
      s.pendingcb++;
      process.nextTick(finish, stream, s);
    }
  };
  s.sync = true;
  s.pendingcb++;
  try { stream._final(onFinish); } catch (e) { onFinish(e); }
  s.sync = false;
}

function prefinish(stream, s) {
  if (!s.prefinished && !s.finalCalled) {
    if (typeof stream._final === "function" && !s.destroyed) { s.finalCalled = true; callFinal(stream, s); }
    else { s.prefinished = true; stream.emit("prefinish"); }
  }
}

function finishLater(stream, s) {
  if (needFinish(s)) finish(stream, s);
  else s.pendingcb--;
}

function finishMaybe(stream, s) {
  if (needFinish(s)) {
    prefinish(stream, s);
    if (s.pendingcb === 0) {
      s.pendingcb++;
      process.nextTick(finishLater, stream, s);
    }
  }
}

function finish(stream, s) {
  s.pendingcb--;
  s.finished = true;
  const fin = s.onFinished;
  if (fin !== null) {
    s.onFinished = null;
    for (let i = 0; i < fin.length; i++) fin[i](null);
  }
  stream.emit("finish");
  if (s.autoDestroy) {
    const r = stream._readableState;
    if (!r || (r.autoDestroy && (r.endEmitted || stream.readable === false))) stream.destroy();
  }
}

const readableRead = Readable.prototype.read;
class Writable extends Stream {
  constructor(options = {}) {
    super(options);
    if (options.lazyState === true) { this.writable = true; return; }
    initWritable(this, options, false);
  }
  get writableEnded() { return this._writableState.ending; }
  get writableFinished() { return this._writableState.finished; }
  get writableLength() { return this._writableState.length; }
  get writableHighWaterMark() { return this._writableState.highWaterMark; }
  get writableObjectMode() { return this._writableState.objectMode; }
  get writableNeedDrain() { const s = this._writableState; return !s.destroyed && !s.ending && s.needDrain; }
  get writableCorked() { return this._writableState.corked; }
  get writableAborted() { const s = this._writableState; return s.destroyed && !s.finished; }
  get destroyed() { return this._writableState.destroyed; }
  get closed() { return this._writableState.closed; }
  get errored() { return this._writableState.errored; }
  _write(chunk, enc, cb) { if (this._writev) this._writev([{ chunk, encoding: enc }], cb); else throw err("ERR_METHOD_NOT_IMPLEMENTED", "The _write() method is not implemented"); }
  write(chunk, encoding, cb) { return writeImpl(this, chunk, encoding, cb); }
  end(chunk, encoding, cb) {
    const s = this._writableState;
    if (typeof chunk === "function") { cb = chunk; chunk = null; encoding = null; }
    else if (typeof encoding === "function") { cb = encoding; encoding = null; }
    let e;
    if (chunk !== null && chunk !== undefined) {
      writeErr = null;
      writeImpl(this, chunk, encoding);
      if (writeErr) { e = writeErr; writeErr = null; }
    }
    if (s.corked) { s.corked = 1; this.uncork(); }
    if (e) {}
    else if (!s.errored && !s.ending) {
      s.ending = true;
      this.writable = false;
      finishMaybe(this, s);
      s.ended = true;
    } else if (s.finished) e = err("ERR_STREAM_ALREADY_FINISHED", "Cannot call end after a stream was finished");
    else if (s.destroyed) e = destroyedErr("end");
    if (typeof cb === "function") {
      if (e) process.nextTick(cb, e);
      else if (s.finished) process.nextTick(cb, null);
      else (s.onFinished || (s.onFinished = [])).push(cb);
    }
    return this;
  }
  cork() { this._writableState.corked++; }
  uncork() { const s = this._writableState; if (s.corked) { s.corked--; if (!s.writing) clearBuffer(this, s); } }
  setDefaultEncoding(e) {
    if (typeof e === "string") e = e.toLowerCase();
    if (!Buffer.isEncoding(e)) throw err("ERR_UNKNOWN_ENCODING", "Unknown encoding: " + e, TypeError);
    this._writableState.defaultEncoding = e;
    return this;
  }
  destroy(error, cb) {
    const s = this._writableState;
    if (!s.destroyed && (s.queueIndex < s.queue.length || s.onFinished !== null)) process.nextTick(errorBuffer, s);
    return destroyStream(this, error, cb);
  }
  _destroy(error, cb) { cb(error); }
  static fromWeb(ws) { const w = ws.getWriter(); return new Writable({ write(c, e, cb) { w.write(c).then(() => cb(), cb); }, final(cb) { w.close().then(() => cb(), cb); } }); }
}

Writable.prototype.write = write;
class Duplex extends Readable {
  constructor(options = {}) {
    super(options);
    initWritable(this, options, true);
    this.allowHalfOpen = options.allowHalfOpen !== false;
  }
}
for (const k of Object.getOwnPropertyNames(Writable.prototype)) {
  if (k === "constructor" || k === "destroy" || k === "_destroy" || k === "destroyed" || k === "closed" || k === "errored") continue;
  Object.defineProperty(Duplex.prototype, k, Object.getOwnPropertyDescriptor(Writable.prototype, k));
}
Object.defineProperty(Duplex.prototype, "destroyed", { get() { return this._readableState.destroyed; }, configurable: true });
Object.defineProperty(Duplex.prototype, "closed", { get() { return this._readableState.closed; }, configurable: true });
Object.defineProperty(Duplex.prototype, "errored", { get() { return this._readableState.errored; }, configurable: true });
Duplex.from = (x) => { if (x instanceof Duplex) return x; return Readable.from(x); };
for (const [C, p] of [[Readable, 1], [Writable, 2], [Duplex, 3]]) {
  Object.defineProperty(C.prototype, kPreset, { value: p, writable: true, configurable: true });
  Object.defineProperty(C.prototype, kShapeMode, { value: true, writable: true, configurable: true });
}

const kCallback = Symbol("kCallback");
function transformFinal(cb) {
  if (typeof this._flush === "function" && !this.destroyed) {
    this._flush((er, data) => {
      if (er) { if (cb) cb(er); else this.destroy(er); return; }
      if (data !== undefined && data !== null) this.push(data);
      this.push(null);
      if (cb) cb();
    });
  } else {
    this.push(null);
    if (cb) cb();
  }
}
function transformCbOf(stream, rState, wState) {
  const callback = wState.onwrite || onwriteOf(stream, wState);
  return (wState.tcb = (e, val) => {
    if (e) { callback(e); return; }
    if (val !== undefined && val !== null) stream.push(val);
    if (rState.ended) process.nextTick(callback);
    else if (wState.ended || wState.tlen === rState.length || rState.length < rState.highWaterMark) {
      if (wState.writecb !== nop || !wState.sync || wState.afterWriteTickInfo === null || wState.queue.length > wState.queueIndex || stream._writableState !== wState) { callback(); return; }
      wState.writing = false;
      wState.writecb = null;
      wState.length -= wState.writelen;
      wState.pendingcb--;
    }
    else stream[kCallback] = callback;
  });
}
function transformPrefinish() { if (this._final !== transformFinal) transformFinal.call(this); }
class Transform extends Duplex {
  constructor(options = {}) {
    super(options);
    this._readableState.sync = false;
    this[kCallback] = null;
    if (typeof options.transform === "function") this._transform = options.transform;
    if (typeof options.flush === "function") this._flush = options.flush;
    this.on("prefinish", transformPrefinish);
  }
  _transform() { throw err("ERR_METHOD_NOT_IMPLEMENTED", "The _transform() method is not implemented"); }
  _write(chunk, encoding, callback) {
    const rState = this._readableState;
    const wState = this._writableState;
    const length = rState.length;
    if (callback === wState.onwrite && callback !== null) {
      wState.tlen = length;
      this._transform(chunk, encoding, wState.tcb || transformCbOf(this, rState, wState));
      return;
    }
    this._transform(chunk, encoding, (e, val) => {
      if (e) { callback(e); return; }
      if (val !== undefined && val !== null) this.push(val);
      if (rState.ended) process.nextTick(callback);
      else if (wState.ended || length === rState.length || rState.length < rState.highWaterMark) callback();
      else this[kCallback] = callback;
    });
  }
  _read() {
    const cb = this[kCallback];
    if (cb) { this[kCallback] = null; cb(); }
  }
}
Transform.prototype._final = transformFinal;
const transformWrite = Transform.prototype._write;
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
  const onEnd = () => { rDone = true; check(); };
  const onFinish = () => { wDone = true; check(); };
  const onClose = () => { if (!(rDone && wDone)) done(err("ERR_STREAM_PREMATURE_CLOSE", "Premature close")); else done(); };
  stream.on("end", onEnd);
  stream.on("finish", onFinish);
  stream.on("error", done);
  stream.on("close", onClose);
  if ((r && r.destroyed && !r.endEmitted) || (w && w.destroyed && !w.finished)) { if (r && r.errored || w && w.errored) done((r && r.errored) || (w && w.errored)); }
  check();
  return () => {
    stream.removeListener("end", onEnd);
    stream.removeListener("finish", onFinish);
    stream.removeListener("error", done);
    stream.removeListener("close", onClose);
  };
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
Stream.isDisturbed = (s) => !!(s && s._readableState && (s._readableState.dataEmitted || (s._readableState.destroyed && !s._readableState.endEmitted)));
Stream.compose = (...s) => pipeline(...s);
Stream.makeReadableState = makeReadableState;
Stream.makeWritableState = makeWritableState;
module.exports = Stream;
