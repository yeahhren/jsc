"use strict";
const EventEmitter = require("events");
const net = require("net");
const H = __host;
const writeOp = H.op("net.write");

const cfg = globalThis.__ov_worker;
const isMainThread = !cfg;
const cloneErr = (msg) => new DOMException(msg, "DataCloneError");
const TR = require("overture:web").__transfer;
const nTransferable = H.fn("buffer.transferable");
const nMark = H.fn("buffer.markUntransferable");
const marked = new WeakSet();
const isObj = (v) => v !== null && (typeof v === "object" || typeof v === "function");
const iterErr = () => Object.assign(new TypeError("Optional transferList argument must be an iterable"), { code: "ERR_INVALID_ARG_TYPE" });
function takeTransfer(t) {
  if (t === undefined || t === null) return [];
  if (!isObj(t)) throw iterErr();
  let it = t;
  if (typeof t[Symbol.iterator] !== "function") {
    it = t.transfer;
    if (it === undefined) return [];
    if (!isObj(it) || typeof it[Symbol.iterator] !== "function") throw iterErr();
  }
  return TR.checkTransfer(Array.from(it), (x) => x instanceof MessagePort);
}
function markAsUntransferable(obj) {
  if (!isObj(obj)) return;
  nMark(obj);
  marked.add(obj);
}
function isMarkedAsUntransferable(obj) {
  if (!isObj(obj)) return false;
  return marked.has(obj) || nTransferable(obj, false) === 3;
}

const B64 = (u8) => Buffer.from(u8.buffer, u8.byteOffset, u8.byteLength).toString("base64");
const UNB64 = (s) => new Uint8Array(Buffer.from(s, "base64"));
function enc(v, seen) {
  switch (typeof v) {
    case "undefined": return { $: "u" };
    case "bigint": return { $: "b", v: String(v) };
    case "number": return Number.isFinite(v) && !Object.is(v, -0) ? v : { $: "n", v: Object.is(v, -0) ? "-0" : String(v) };
    case "string": case "boolean": return v;
    case "symbol": case "function": throw cloneErr(String(v) + " could not be cloned.");
  }
  if (v === null) return null;
  const known = seen.get(v);
  if (known !== undefined) return { $: "r", i: known };
  seen.set(v, seen.size);
  if (v instanceof Date) return { $: "d", v: v.getTime() };
  if (v instanceof RegExp) return { $: "x", s: v.source, f: v.flags };
  if (v instanceof ArrayBuffer) return { $: "ab", b: B64(new Uint8Array(v)) };
  if (ArrayBuffer.isView(v)) {
    const u8 = new Uint8Array(v.buffer, v.byteOffset, v.byteLength);
    return { $: "ta", t: v instanceof DataView ? "DataView" : v instanceof Buffer ? "Uint8Array" : v.constructor.name, b: B64(u8) };
  }
  if (v instanceof Map) { const e = []; for (const [k, x] of v) e.push([enc(k, seen), enc(x, seen)]); return { $: "m", e }; }
  if (v instanceof Set) { const e = []; for (const x of v) e.push(enc(x, seen)); return { $: "s", e }; }
  if (v instanceof Error) {
    const extra = {};
    for (const k of Object.keys(v)) extra[k] = enc(v[k], seen);
    return { $: "e", n: v.name, m: v.message, s: v.stack, c: "cause" in v ? enc(v.cause, seen) : undefined, p: extra };
  }
  if (v instanceof MessagePort) throw cloneErr("Transferring MessagePorts to a Worker is not supported");
  if (Array.isArray(v)) return v.map((x) => enc(x, seen));
  if (v instanceof Boolean || v instanceof Number || v instanceof String) return { $: "bx", v: enc(v.valueOf(), seen) };
  const k = Object.keys(v);
  return { $: "o", k, v: k.map((key) => enc(v[key], seen)) };
}
function dec(w, objs) {
  if (w === null || typeof w !== "object") return w;
  if (Array.isArray(w)) { const out = []; objs.push(out); for (const x of w) out.push(dec(x, objs)); return out; }
  switch (w.$) {
    case "u": return undefined;
    case "b": return BigInt(w.v);
    case "n": return w.v === "-0" ? -0 : Number(w.v);
    case "r": return objs[w.i];
    case "d": { const o = new Date(w.v); objs.push(o); return o; }
    case "x": { const o = new RegExp(w.s, w.f); objs.push(o); return o; }
    case "ab": { const u = UNB64(w.b); const o = u.buffer.slice(u.byteOffset, u.byteOffset + u.byteLength); objs.push(o); return o; }
    case "ta": {
      const u = UNB64(w.b);
      const o = w.t === "DataView" ? new DataView(u.buffer, u.byteOffset, u.byteLength) : w.t === "Uint8Array" ? u : new globalThis[w.t](u.buffer.slice(u.byteOffset, u.byteOffset + u.byteLength));
      objs.push(o);
      return o;
    }
    case "m": { const o = new Map(); objs.push(o); for (const [k, x] of w.e) o.set(dec(k, objs), dec(x, objs)); return o; }
    case "s": { const o = new Set(); objs.push(o); for (const x of w.e) o.add(dec(x, objs)); return o; }
    case "e": {
      const C = globalThis[w.n] && globalThis[w.n].prototype instanceof Error ? globalThis[w.n] : Error;
      const o = new C(w.m);
      objs.push(o);
      if (w.n && o.name !== w.n) Object.defineProperty(o, "name", { value: w.n, configurable: true, writable: true });
      if (w.s !== undefined) Object.defineProperty(o, "stack", { value: w.s, configurable: true, writable: true });
      if (w.c !== undefined) o.cause = dec(w.c, objs);
      for (const k of Object.keys(w.p)) o[k] = dec(w.p[k], objs);
      return o;
    }
    case "bx": { const o = Object(dec(w.v, objs)); objs.push(o); return o; }
    case "o": { const o = {}; objs.push(o); for (let i = 0; i < w.k.length; i++) o[w.k[i]] = dec(w.v[i], objs); return o; }
  }
  return w;
}
const serialize = (v) => enc(v, new Map());
const deserialize = (w) => dec(w, []);
const cloneValue = (v) => deserialize(serialize(v));

class MessagePort extends EventEmitter {
  constructor() {
    super();
    this._other = null; this._queue = []; this._started = false; this._closed = false; this._onmessage = null;
    this.on("newListener", (ev) => { if (ev === "message") this.start(); });
  }
  postMessage(value, transfer) {
    const bufs = takeTransfer(transfer);
    const clone = cloneValue(value);
    TR.detachAll(bufs);
    const o = this._other;
    if (!o || this._closed || o._closed) return;
    o._queue.push(clone);
    if (o._started) o._schedule();
  }
  start() { this._started = true; this._schedule(); }
  _schedule() {
    if (this._flushing) return;
    this._flushing = true;
    setImmediate(() => {
      this._flushing = false;
      while (this._started && this._queue.length && !this._closed) this.emit("message", this._queue.shift());
    });
  }
  close() {
    if (this._closed) return;
    this._closed = true;
    const o = this._other;
    setImmediate(() => { this.emit("close"); if (o && !o._closed) o.close(); });
  }
  ref() { return this; }
  unref() { return this; }
  hasRef() { return false; }
  get onmessage() { return this._onmessage; }
  set onmessage(fn) {
    if (this._onmessage) this.off("message", this._onmessage._w);
    this._onmessage = fn;
    if (fn) { fn._w = (v) => fn.call(this, { data: v, target: this }); this.on("message", fn._w); }
  }
  addEventListener(t, fn) { this.on(t, fn._w = t === "message" ? (v) => fn({ data: v, target: this }) : fn); }
  removeEventListener(t, fn) { this.off(t, fn._w || fn); }
}
class MessageChannel {
  constructor() {
    this.port1 = new MessagePort(); this.port2 = new MessagePort();
    this.port1._other = this.port2; this.port2._other = this.port1;
  }
}
function receiveMessageOnPort(port) {
  if (!port._queue.length) return undefined;
  return { message: port._queue.shift() };
}

const channels = new Map();
class BroadcastChannel extends EventEmitter {
  constructor(name) {
    super();
    this.name = String(name);
    let set = channels.get(this.name);
    if (!set) channels.set(this.name, (set = new Set()));
    set.add(this);
    this.on("newListener", () => {});
  }
  postMessage(v) {
    const clone = cloneValue(v);
    for (const c of channels.get(this.name) || []) if (c !== this) setImmediate(() => c.emit("message", clone));
  }
  close() { const s = channels.get(this.name); if (s) s.delete(this); }
  ref() { return this; }
  unref() { return this; }
  set onmessage(fn) { this.on("message", (v) => fn({ data: v })); }
}

class Wire extends EventEmitter {
  constructor(sock) {
    super();
    this.sock = sock;
    this.buf = Buffer.alloc(0);
    sock.on("data", (d) => {
      this.buf = this.buf.length ? Buffer.concat([this.buf, d]) : d;
      while (this.buf.length >= 4) {
        const n = this.buf.readUInt32BE(0);
        if (this.buf.length < 4 + n) break;
        const frame = this.buf.subarray(4, 4 + n);
        this.buf = this.buf.subarray(4 + n);
        let msg;
        try { msg = JSON.parse(frame.toString("utf8")); } catch { continue; }
        this.emit("frame", msg);
      }
    });
    sock.on("close", () => this.emit("close"));
    sock.on("error", () => {});
  }
  send(obj) {
    const body = Buffer.from(JSON.stringify(obj));
    const head = Buffer.alloc(4);
    head.writeUInt32BE(body.length);
    const h = this.sock._h;
    if (h === null || h === undefined || this.sock.destroyed) return;
    try { writeOp(h, Buffer.concat([head, body])); } catch {}
  }
}

let parentPort = null, workerData = null, threadId = 0;
if (cfg) {
  threadId = cfg.id;
  let raw = cfg.data;
  if (cfg.dataFile) { raw = JSON.parse(require("fs").readFileSync(cfg.dataFile, "utf8")); try { require("fs").unlinkSync(cfg.dataFile); } catch {} }
  workerData = raw === undefined ? undefined : deserialize(raw);
  try { delete process.env.OVERTURE_WORKER; } catch {}
  class ParentPort extends MessagePort {
    postMessage(v, transfer) { const bufs = takeTransfer(transfer); const d = serialize(v); TR.detachAll(bufs); out.send({ t: "msg", d }); }
    close() { out.send({ t: "close" }); this.emit("close"); }
  }
  parentPort = new ParentPort();
  const sock = net.connect({ port: cfg.port, host: "127.0.0.1" });
  sock.setNoDelay(true);
  const out = new Wire(sock);
  const pending = [];
  let ready = false;
  const rawSend = out.send.bind(out);
  out.send = (o) => { if (ready) rawSend(o); else pending.push(o); };
  sock.on("connect", () => { ready = true; rawSend({ t: "hello", token: cfg.token }); for (const o of pending.splice(0)) rawSend(o); });
  out.on("frame", (m) => { if (m.t === "msg") parentPort._queue.push(deserialize(m.d)), parentPort._schedule(); });
  out.on("close", () => process.exit(0));
  const refs = () => { parentPort.listenerCount("message") > 0 ? sock.ref() : sock.unref(); };
  sock.unref();
  parentPort._started = true;
  parentPort.on("newListener", (ev) => { if (ev === "message") sock.ref(); });
  parentPort.on("removeListener", () => refs());
  process.on("uncaughtException", (err) => {
    out.send({ t: "error", e: serialize(err instanceof Error ? err : new Error(String(err))) });
    if (ready) process.exit(1);
    sock.ref();
    sock.once("connect", () => setImmediate(() => process.exit(1)));
  });
  if (cfg.eval) setImmediate(() => (0, eval)(cfg.eval));
}

let nextId = 0, spawned = 0;
class Worker extends EventEmitter {
  constructor(filename, options = {}) {
    super();
    const depth = Number(process.env.OVERTURE_WORKER_DEPTH || 0);
    const failed = () => Object.assign(new Error("worker process did not start at its entry module; refusing to spawn another worker"), { code: "ERR_WORKER_INIT_FAILED" });
    if (!cfg && (process.argv.includes("--overture-worker") || process.env.OVERTURE_WORKER)) throw failed();
    if (depth >= 4) throw Object.assign(new Error("worker nesting too deep"), { code: "ERR_WORKER_INIT_FAILED" });
    if (++spawned > 256) throw Object.assign(new Error("too many workers"), { code: "ERR_WORKER_INIT_FAILED" });
    const id = ++nextId;
    this.threadId = id;
    this.resourceLimits = options.resourceLimits || {};
    this._queue = []; this._wire = null; this._exited = false; this._online = false;
    let entry = -1, code;
    if (options.eval) {
      code = String(filename);
    } else if (typeof filename === "string" && filename.startsWith("\u0000ovw:")) {
      entry = Number(filename.slice(5));
    } else {
      throw Object.assign(new TypeError("Worker file must be a string literal (or new URL(literal, import.meta.url)) so it can be bundled into the program"), { code: "ERR_WORKER_PATH" });
    }
    const token = Buffer.from(globalThis.crypto ? crypto.getRandomValues(new Uint8Array(12)) : require("crypto").randomBytes(12)).toString("hex");
    let dataWire = options.workerData === undefined ? undefined : serialize(options.workerData);
    const conf = { entry, id, token, port: 0, data: dataWire, eval: code };
    const server = net.createServer((sock) => {
      server.close();
      const wire = new Wire(sock);
      sock.setNoDelay(true);
      let ok = false;
      wire.on("frame", (m) => {
        if (!ok) {
          if (m.t !== "hello" || m.token !== token) { sock.destroy(); return; }
          ok = true; this._wire = wire; this._online = true;
          for (const o of this._queue.splice(0)) wire.send(o);
          this.emit("online");
          return;
        }
        if (m.t === "msg") this.emit("message", deserialize(m.d));
        else if (m.t === "error") { this._failed = true; this.emit("error", deserialize(m.e)); }
        else if (m.t === "close") this._remoteClosed = true;
      });
      wire.on("close", () => { this._connClosed = true; this._maybeExit(); });
      if (this._unref) sock.unref();
    });
    this._server = server;
    server.listen(0, "127.0.0.1", () => {
      conf.port = server.address().port;
      let json = JSON.stringify(conf);
      if (json.length > 16000) {
        const f = require("path").join(require("os").tmpdir(), "ov-worker-" + process.pid + "-" + id + "-" + token + ".json");
        require("fs").writeFileSync(f, JSON.stringify(dataWire));
        json = JSON.stringify({ ...conf, data: undefined, dataFile: f });
      }
      const { spawn } = require("child_process");
      const aot = process.argv[1] === process.execPath;
      const args = aot ? [] : ["run", process.argv[1]];
      if (Array.isArray(options.argv)) args.push(...options.argv.map(String));
      args.push("--overture-worker");
      const env = { ...(options.env && typeof options.env === "object" ? options.env : process.env), OVERTURE_WORKER: json, OVERTURE_WORKER_DEPTH: String(depth + 1) };
      const pipeOut = options.stdout === true, pipeErr = options.stderr === true;
      const cp = spawn(process.execPath, args, { env, stdio: ["inherit", pipeOut ? "pipe" : "inherit", pipeErr ? "pipe" : "inherit"] });
      this._cp = cp;
      if (pipeOut) this.stdout = cp.stdout;
      if (pipeErr) this.stderr = cp.stderr;
      if (this._unref) cp.unref();
      cp.on("error", (e) => this.emit("error", e));
      cp.on("exit", (c, sig) => { this._exitCode = c === null ? 1 : c; this._cpExited = true; this._maybeExit(); });
      if (this._terminating) cp.kill();
    });
    if (options.stdout !== true) this.stdout = null;
    if (options.stderr !== true) this.stderr = null;
    this.stdin = null;
  }
  _maybeExit() {
    if (this._exited || !this._cpExited) return;
    if (this._online && !this._connClosed) { if (!this._exitTimer) this._exitTimer = setTimeout(() => { this._connClosed = true; this._maybeExit(); }, 200); return; }
    this._exited = true;
    if (this._exitTimer) clearTimeout(this._exitTimer);
    try { this._server.close(); } catch {}
    this.emit("exit", this._exitCode);
    for (const r of this._termWaiters || []) r(this._exitCode);
  }
  postMessage(v, transfer) {
    const bufs = takeTransfer(transfer);
    if (this._exited) return;
    const o = { t: "msg", d: serialize(v) };
    TR.detachAll(bufs);
    if (this._wire) this._wire.send(o); else this._queue.push(o);
  }
  terminate() {
    if (this._exited) return Promise.resolve(this._exitCode);
    return new Promise((res) => {
      (this._termWaiters = this._termWaiters || []).push(res);
      this._terminating = true;
      if (this._cp) this._cp.kill();
    });
  }
  ref() { this._unref = false; if (this._cp) this._cp.ref(); if (this._server && this._server.ref) this._server.ref(); return this; }
  unref() { this._unref = true; if (this._cp) this._cp.unref(); if (this._server) this._server.unref(); return this; }
  getHeapSnapshot() { return Promise.reject(new Error("getHeapSnapshot is not supported")); }
  get performance() { return { eventLoopUtilization: () => ({ idle: 0, active: 0, utilization: 0 }) }; }
}

const envData = new Map();
module.exports = {
  isMainThread, parentPort, workerData, threadId, resourceLimits: {}, Worker, MessageChannel, MessagePort, BroadcastChannel,
  SHARE_ENV: Symbol.for("nodejs.worker_threads.SHARE_ENV"), receiveMessageOnPort, markAsUntransferable, isMarkedAsUntransferable,
  moveMessagePortToContext: (p) => p,
  getEnvironmentData: (k) => envData.get(k), setEnvironmentData: (k, v) => { if (v === undefined) envData.delete(k); else envData.set(k, v); },
  isInternalThread: false,
};
