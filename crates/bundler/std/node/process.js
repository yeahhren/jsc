"use strict";
const EventEmitter = require("events");
const H = __host;
const op = (n) => H.op(n);
const opCwd = op("proc.cwd");
const opChdir = op("proc.chdir");
let cachedCwd;
const rawArgv = op("proc.argv")();
const execPath = op("proc.execPath")();
const info = JSON.parse(op("os.info")());
const CLI_COMMANDS = { run: 1, exec: 1, dev: 1 };

function computeArgv() {
  const base = rawArgv[0];
  const stem = base.replace(/\\/g, "/").split("/").pop().replace(/\.exe$/i, "");
  if (stem === "overture" && CLI_COMMANDS[rawArgv[1]] === 1 && rawArgv.length > 2) return [base, rawArgv[2], ...rawArgv.slice(3)];
  return [base, base, ...rawArgv.slice(1)];
}

const envOps = { set: op("proc.setenv") };
const envData = Object.create(null);
for (const [k, v] of op("proc.env")()) envData[k] = v;
const env = new Proxy(envData, {
  set(t, k, v) {
    if (typeof k === "symbol") return Reflect.set(t, k, v);
    v = String(v);
    t[k] = v;
    envOps.set(k, v);
    return true;
  },
  deleteProperty(t, k) {
    if (typeof k !== "symbol") envOps.set(k);
    return Reflect.deleteProperty(t, k);
  },
  defineProperty(t, k, d) {
    if (typeof k !== "symbol" && "value" in d) { d = { ...d, value: String(d.value) }; envOps.set(k, d.value); }
    return Reflect.defineProperty(t, k, d);
  },
});

const opCpu = op("proc.cpu");
const cpuValid = (n) => typeof n === "number" && n <= Number.MAX_SAFE_INTEGER && n >= 0;
function specificType(v) {
  if (v === null) return "null";
  if (v === undefined) return "undefined";
  switch (typeof v) {
    case "bigint": return "type bigint (" + v + "n)";
    case "number": return "type number (" + (v === 0 && 1 / v < 0 ? "-0" : String(v)) + ")";
    case "boolean": return "type boolean (" + v + ")";
    case "symbol": return "type symbol (" + String(v) + ")";
    case "function": return "function " + v.name;
    case "object": return v.constructor && "name" in v.constructor ? "an instance of " + v.constructor.name : require("util").inspect(v, { depth: -1 });
    default: {
      let s = v;
      if (s.length > 28) s = s.slice(0, 25) + "...";
      return "type string (" + (s.indexOf("'") === -1 ? "'" + s + "'" : JSON.stringify(s)) + ")";
    }
  }
}
function argTypeError(prefix, v) { return Object.assign(new TypeError(prefix + ". Received " + specificType(v)), { code: "ERR_INVALID_ARG_TYPE" }); }
function argValueError(name, v) {
  let s = require("util").inspect(v);
  if (s.length > 128) s = s.slice(0, 128) + "...";
  return Object.assign(new RangeError("The property '" + name + "' is invalid. Received " + s), { code: "ERR_INVALID_ARG_VALUE" });
}
const hrNow = op("proc.hrtime");
const startNs = hrNow();

function makeStream(fd) {
  const write = op(fd === 1 ? "io.stdout" : "io.stderr");
  const s = new EventEmitter();
  s.fd = fd;
  s.writable = true;
  s.isTTY = op("io.isatty")(fd) || undefined;
  if (!s.isTTY) delete s.isTTY;
  s.columns = s.isTTY ? 80 : undefined;
  s.rows = s.isTTY ? 24 : undefined;
  s.write = function (chunk, enc, cb) {
    if (typeof enc === "function") { cb = enc; enc = undefined; }
    if (typeof chunk === "string") write(chunk);
    else if (chunk instanceof Uint8Array) write(chunk);
    else throw Object.assign(new TypeError('The "chunk" argument must be of type string or an instance of Buffer, TypedArray, or DataView. Received ' + typeof chunk), { code: "ERR_INVALID_ARG_TYPE" });
    if (cb) queueMicrotask(cb);
    return true;
  };
  s.end = function (chunk, enc, cb) {
    if (typeof chunk === "function") { cb = chunk; chunk = undefined; }
    if (chunk !== undefined && chunk !== null) s.write(chunk, enc);
    if (typeof cb === "function") queueMicrotask(cb);
    return s;
  };
  s.cork = s.uncork = () => {};
  s.getWindowSize = () => [s.columns || 80, s.rows || 24];
  s.hasColors = () => !!s.isTTY && !process.env.NO_COLOR;
  s.getColorDepth = () => (s.isTTY ? 8 : 1);
  s._isStdio = true;
  return s;
}

let stdinStream;
function makeStdin() {
  const s = new EventEmitter();
  s.fd = 0;
  s.readable = true;
  s.isTTY = op("io.isatty")(0) || undefined;
  if (!s.isTTY) delete s.isTTY;
  let reading = false;
  let ended = false;
  let encoding = null;
  const chunks = [];
  const pump = () => {
    if (reading || ended) return;
    reading = true;
    const read = H.opAsync("io.stdin");
    const step = () => {
      read(65536).then((buf) => {
        if (buf.length === 0) {
          ended = true;
          s.emit("end");
          s.emit("close");
          return;
        }
        const out = encoding ? Buffer.from(buf).toString(encoding) : Buffer.from(buf);
        s.emit("data", out);
        step();
      }, (err) => s.emit("error", err));
    };
    step();
  };
  const origOn = s.on;
  s.on = s.addListener = function (type, fn) {
    origOn.call(this, type, fn);
    if (type === "data" || type === "readable") pump();
    return this;
  };
  s.setEncoding = (e) => { encoding = e || "utf8"; return s; };
  s.resume = () => { pump(); return s; };
  s.pause = () => s;
  s.setRawMode = () => s;
  s.ref = s.unref = () => s;
  s.read = () => null;
  s[Symbol.asyncIterator] = async function* () {
    const read = H.opAsync("io.stdin");
    for (;;) {
      const buf = await read(65536);
      if (buf.length === 0) return;
      yield encoding ? Buffer.from(buf).toString(encoding) : Buffer.from(buf);
    }
  };
  return s;
}

const process = new EventEmitter();
let exitCode;
let exiting = false;
Object.assign(process, {
  title: "overture",
  version: "v24.0.0",
  versions: { node: "24.0.0", overture: "0.1.0", v8: "0.0", modules: "137" },
  arch: info.arch,
  platform: info.platform,
  release: { name: "node", lts: "overture" },
  argv: computeArgv(),
  execArgv: [],
  execPath,
  argv0: "overture",
  pid: op("proc.pid")(),
  ppid: 0,
  env,
  features: {},
  config: { variables: {} },
  cwd: function wrappedCwd() { return cachedCwd !== undefined ? cachedCwd : (cachedCwd = opCwd()); },
  chdir: function wrappedChdir(directory) { cachedCwd = undefined; opChdir(directory); },
  umask: () => 0o22,
  uptime: op("proc.uptime"),
  getuid: () => 1000,
  getgid: () => 1000,
  geteuid: () => 1000,
  getegid: () => 1000,
  kill() { return true; },
  abort() { op("proc.exit")(134); },
  hrtime: Object.assign(function hrtime(prev) {
    const ns = hrNow() - startNs;
    const s = Math.floor(ns / 1e9);
    const n = ns - s * 1e9;
    if (prev) {
      let ds = s - prev[0];
      let dn = n - prev[1];
      if (dn < 0) { ds--; dn += 1e9; }
      return [ds, dn];
    }
    return [s, n];
  }, { bigint: () => BigInt(Math.floor(hrNow() - startNs)) }),
  memoryUsage: Object.assign(() => {
    const [rss, heapUsed, heapTotal, external] = op("proc.memory")();
    return { rss, heapTotal: Math.max(heapTotal, heapUsed), heapUsed, external, arrayBuffers: 0 };
  }, { rss: () => op("proc.memory")()[0] }),
  cpuUsage(prevValue) {
    const [user, system] = opCpu();
    if (prevValue) {
      if (!cpuValid(prevValue.user)) {
        if (typeof prevValue !== "object" || Array.isArray(prevValue)) throw argTypeError('The "prevValue" argument must be of type object', prevValue);
        if (typeof prevValue.user !== "number") throw argTypeError('The "prevValue.user" property must be of type number', prevValue.user);
        throw argValueError("prevValue.user", prevValue.user);
      }
      if (!cpuValid(prevValue.system)) {
        if (typeof prevValue.system !== "number") throw argTypeError('The "prevValue.system" property must be of type number', prevValue.system);
        throw argValueError("prevValue.system", prevValue.system);
      }
      return { user: user - prevValue.user, system: system - prevValue.system };
    }
    return { user, system };
  },
  resourceUsage: () => { const [user, system] = opCpu(); return { userCPUTime: user, systemCPUTime: system, maxRSS: op("proc.memory")()[0] / 1024 }; },
  nextTick: H.nextTick,
  emitWarning(warning, type, code) {
    if (typeof type === "object" && type) { code = type.code; type = type.type; }
    const w = warning instanceof Error ? warning : Object.assign(new Error(String(warning)), { name: type || "Warning" });
    if (code) w.code = code;
    process.nextTick(() => {
      process.emit("warning", w);
      if (!process.noProcessWarnings) op("io.stderr")("(overture:" + process.pid + ") " + (w.code ? "[" + w.code + "] " : "") + w.name + ": " + w.message + "\n");
    });
  },
  exit(code) {
    if (code !== undefined) exitCode = code;
    const c = exitCode === undefined ? 0 : exitCode | 0;
    if (!exiting) {
      exiting = true;
      process.exitCode = c;
      try { process.emit("exit", c); } catch (e) { op("io.stderr")(String(e && e.stack || e) + "\n"); }
    }
    op("proc.exit")(process.exitCode === undefined ? c : process.exitCode | 0);
  },
  reallyExit: (c) => op("proc.exit")(c),
  binding() { throw new Error("process.binding is not supported"); },
  hasUncaughtExceptionCaptureCallback: () => false,
  setUncaughtExceptionCaptureCallback() {},
  setSourceMapsEnabled() {},
  getActiveResourcesInfo: () => [],
  emit: EventEmitter.prototype.emit,
});

Object.defineProperty(process, "exitCode", {
  get: () => exitCode,
  set: (v) => { exitCode = v; },
  enumerable: true,
  configurable: true,
});
Object.defineProperty(process, "stdout", { get() { const v = makeStream(1); Object.defineProperty(process, "stdout", { value: v, configurable: true, enumerable: true }); return v; }, configurable: true, enumerable: true });
Object.defineProperty(process, "stderr", { get() { const v = makeStream(2); Object.defineProperty(process, "stderr", { value: v, configurable: true, enumerable: true }); return v; }, configurable: true, enumerable: true });
Object.defineProperty(process, "stdin", { get() { stdinStream = stdinStream || makeStdin(); return stdinStream; }, configurable: true, enumerable: true });
Object.defineProperty(process, Symbol.toStringTag, { value: "process", configurable: true });

H.setExitHook && H.setExitHook(() => {
  if (exiting) return exitCode === undefined ? 0 : exitCode | 0;
  exiting = true;
  const c = exitCode === undefined ? 0 : exitCode | 0;
  process.exitCode = c;
  process.emit("exit", process.exitCode | 0);
  return process.exitCode === undefined ? c : process.exitCode | 0;
});

H.setRejectionHook && H.setRejectionHook((reason, promise) => {
  if (process.listenerCount("unhandledRejection") === 0) {
    if (process.listenerCount("uncaughtException") === 0) return false;
    process.emit("uncaughtException", reason, "unhandledRejection");
    return true;
  }
  process.emit("unhandledRejection", reason, promise);
  return true;
});

H.setUncaughtHook && H.setUncaughtHook((err) => {
  if (process.listenerCount("uncaughtException") === 0) return false;
  process.emit("uncaughtException", err, "uncaughtException");
  return true;
});

module.exports = process;
