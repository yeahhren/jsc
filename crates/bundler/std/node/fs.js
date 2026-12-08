"use strict";
const H = __host;
const S = (n) => H.op(n);
const A = (n) => H.opAsync(n);

function toPath(p, name = "path") {
  if (typeof p === "string") return p;
  if (p instanceof Uint8Array) return Buffer.from(p).toString();
  if (p && typeof p === "object" && p.href !== undefined && p.protocol === "file:") return require("node:url").fileURLToPath(p);
  throw Object.assign(new TypeError('The "' + name + '" argument must be of type string or an instance of Buffer or URL. Received ' + (p === null ? "null" : p === undefined ? "undefined" : typeof p === "object" ? "an instance of " + (p.constructor && p.constructor.name) : "type " + typeof p + " (" + String(p) + ")")), { code: "ERR_INVALID_ARG_TYPE" });
}

function encOf(opts) { return typeof opts === "string" ? opts : opts && opts.encoding; }

class Stats {
  constructor(j, bigint) {
    this.dev = j.dev; this.mode = j.mode; this.nlink = j.nlink; this.uid = j.uid; this.gid = j.gid; this.rdev = 0;
    this.blksize = 4096; this.ino = j.ino; this.size = j.size; this.blocks = Math.ceil(j.size / 512);
    this.atimeMs = j.atimeMs; this.mtimeMs = j.mtimeMs; this.ctimeMs = j.ctimeMs; this.birthtimeMs = j.birthtimeMs;
    this.atime = new Date(j.atimeMs); this.mtime = new Date(j.mtimeMs); this.ctime = new Date(j.ctimeMs); this.birthtime = new Date(j.birthtimeMs);
    Object.defineProperty(this, "_t", { value: j.type, enumerable: false });
    if (bigint) {
      for (const k of ["dev", "mode", "nlink", "uid", "gid", "rdev", "blksize", "ino", "size", "blocks"]) this[k] = BigInt(Math.floor(this[k]));
      for (const k of ["atimeMs", "mtimeMs", "ctimeMs", "birthtimeMs"]) { this[k] = BigInt(Math.floor(this[k])); this[k.replace("Ms", "Ns")] = this[k] * 1000000n; }
    }
  }
  isFile() { return this._t === "file"; }
  isDirectory() { return this._t === "dir"; }
  isSymbolicLink() { return this._t === "symlink"; }
  isFIFO() { return false; }
  isSocket() { return false; }
  isBlockDevice() { return false; }
  isCharacterDevice() { return false; }
}

class Dirent {
  constructor(name, type, parentPath) {
    this.name = name;
    this.parentPath = parentPath;
    this.path = parentPath;
    Object.defineProperty(this, "_t", { value: type, enumerable: false });
  }
  isFile() { return this._t === 1; }
  isDirectory() { return this._t === 2; }
  isSymbolicLink() { return this._t === 3; }
  isFIFO() { return false; }
  isSocket() { return false; }
  isBlockDevice() { return false; }
  isCharacterDevice() { return false; }
}

const kFlagMap = { O_RDONLY: 0, O_WRONLY: 1, O_RDWR: 2, O_CREAT: 64, O_EXCL: 128, O_TRUNC: 512, O_APPEND: 1024 };
function flagStr(f) {
  if (f === undefined) return "r";
  if (typeof f === "string") return f;
  const acc = f & 3;
  const app = f & kFlagMap.O_APPEND;
  const tr = f & kFlagMap.O_TRUNC;
  const cr = f & kFlagMap.O_CREAT;
  const ex = f & kFlagMap.O_EXCL;
  if (app) return acc === 2 ? "a+" : "a";
  if (acc === 0) return "r";
  if (acc === 1) return ex ? "wx" : cr || tr ? "w" : "r+";
  return ex ? "wx+" : tr ? "w+" : "r+";
}

const spec = {
  readFile: {
    op: "fs.readFile",
    args: (path, opts) => (typeof path === "number" ? null : [toPath(path)]),
    post: (raw, path, opts) => { const b = Buffer.from(raw.buffer, raw.byteOffset, raw.length); const e = encOf(opts); return e && e !== "buffer" ? b.toString(e) : b; },
  },
  writeFile: {
    op: "fs.writeFile",
    args: (path, data, opts) => [toPath(path), toBytes(data, encOf(opts)), (opts && typeof opts === "object" && opts.flag) || "w"],
  },
  appendFile: {
    op: "fs.writeFile",
    args: (path, data, opts) => [toPath(path), toBytes(data, encOf(opts)), "a"],
  },
  stat: {
    op: "fs.stat",
    args: (path, opts) => [toPath(path), false, !!(opts && opts.throwIfNoEntry === false)],
    post: (raw, path, opts) => (raw === undefined ? undefined : new Stats(JSON.parse(raw), opts && opts.bigint)),
  },
  lstat: {
    op: "fs.stat",
    args: (path, opts) => [toPath(path), true, !!(opts && opts.throwIfNoEntry === false)],
    post: (raw, path, opts) => (raw === undefined ? undefined : new Stats(JSON.parse(raw), opts && opts.bigint)),
  },
  readdir: {
    op: "fs.readdir",
    args: (path) => [toPath(path)],
    post: (raw, path, opts) => {
      const dir = toPath(path);
      const names = raw.map((e) => e[0]).sort();
      const types = Object.fromEntries(raw);
      if (opts && opts.recursive) {
        const out = [];
        const walk = (base, rel) => {
          const list = S("fs.readdir")(base).sort((a, b) => (a[0] < b[0] ? -1 : 1));
          for (const [n, t] of list) {
            const r = rel ? rel + "/" + n : n;
            out.push(opts.withFileTypes ? new Dirent(n, t, base) : r);
            if (t === 2) walk(base.replace(/[\\/]$/, "") + "/" + n, r);
          }
        };
        walk(dir, "");
        return out;
      }
      return opts && opts.withFileTypes ? names.map((n) => new Dirent(n, types[n], dir)) : names;
    },
  },
  mkdir: { op: "fs.mkdir", args: (path, opts) => [toPath(path), !!(opts && (opts === true || opts.recursive))] },
  rm: { op: "fs.rm", args: (path, opts) => [toPath(path), !!(opts && opts.recursive), !!(opts && opts.force)] },
  rmdir: { op: "fs.rm", args: (path, opts) => [toPath(path), !!(opts && opts.recursive), false] },
  unlink: { op: "fs.rm", args: (path) => [toPath(path), false, false] },
  rename: { op: "fs.rename", args: (a, b) => [toPath(a, "oldPath"), toPath(b, "newPath")] },
  copyFile: { op: "fs.copyFile", args: (a, b, mode) => [toPath(a, "src"), toPath(b, "dest"), !!(mode & 1)] },
  realpath: { op: "fs.realpath", args: (p) => [toPath(p)] },
  readlink: { op: "fs.readlink", args: (p) => [toPath(p)] },
  symlink: { op: "fs.symlink", args: (t, p) => [toPath(t, "target"), toPath(p)] },
  link: { op: "fs.copyFile", args: (a, b) => [toPath(a, "existingPath"), toPath(b, "newPath"), false] },
  chmod: { op: "fs.chmod", args: (p, m) => [toPath(p), typeof m === "string" ? parseInt(m, 8) : m] },
  truncate: { op: "fs.truncate", args: (p, n) => [toPath(p), n || 0] },
  utimes: { op: "fs.utimes", args: (p, a, m) => [toPath(p), +a, +m] },
  mkdtemp: { op: "fs.mkdtemp", args: (p) => [toPath(p, "prefix")] },
  access: {
    op: "fs.stat",
    args: (p) => [toPath(p), false, false],
    post: () => undefined,
  },
  open: { op: "fs.open", args: (p, flags, mode) => [toPath(p), flagStr(flags)] },
  close: { op: "fs.close", args: (fd) => [fd] },
  fstat: { op: "fs.fstat", args: (fd) => [fd], post: (raw, fd, opts) => new Stats(JSON.parse(raw), opts && opts.bigint) },
  fsync: { op: "fs.fsync", args: (fd) => [fd] },
  fdatasync: { op: "fs.fsync", args: (fd) => [fd] },
  ftruncate: { op: "fs.ftruncate", args: (fd, n) => [fd, n || 0] },
};

function toBytes(data, enc) {
  if (typeof data === "string") return enc && enc !== "utf8" && enc !== "utf-8" ? Buffer.from(data, enc) : data;
  if (data instanceof Uint8Array) return data;
  if (ArrayBuffer.isView(data)) return new Uint8Array(data.buffer, data.byteOffset, data.byteLength);
  throw Object.assign(new TypeError('The "data" argument must be of type string or an instance of Buffer, TypedArray, or DataView. Received ' + (data === null ? "null" : typeof data === "object" ? "an instance of " + (data.constructor && data.constructor.name) : "type " + typeof data + " (" + String(data) + ")")), { code: "ERR_INVALID_ARG_TYPE" });
}

const impl = {};
const syncFns = {};
const promiseFns = {};
const cbFns = {};

function readFd(fd, opts) {
  const chunks = [];
  for (;;) {
    const c = S("fs.read")(fd, 65536, -1);
    if (c.length === 0) break;
    chunks.push(c);
  }
  const b = Buffer.concat(chunks.map((c) => Buffer.from(c.buffer, c.byteOffset, c.length)));
  const e = encOf(opts);
  return e && e !== "buffer" ? b.toString(e) : b;
}

for (const [name, s] of Object.entries(spec)) {
  const post = s.post || ((raw) => raw);
  const sync = function (...a) {
    if (name === "readFile" && typeof a[0] === "number") return readFd(a[0], a[1]);
    const args = s.args(...a);
    const opts = a[name === "writeFile" || name === "appendFile" ? 2 : 1];
    try {
      return post(S(s.op)(...args), a[0], opts);
    } catch (e) {
      if (name === "access" && e.syscall === "stat") { e.syscall = "access"; e.message = e.message.replace(", stat ", ", access "); }
      if (name === "rmdir" && e.syscall === "unlink") e.syscall = "rmdir";
      throw e;
    }
  };
  syncFns[name + "Sync"] = sync;
  const promise = function (...a) {
    try {
      if (name === "readFile" && typeof a[0] === "number") return Promise.resolve(readFd(a[0], a[1]));
      const args = s.args(...a);
      const opts = a[name === "writeFile" || name === "appendFile" ? 2 : 1];
      return A(s.op)(...args).then((raw) => post(raw, a[0], opts), (e) => {
        if (name === "access" && e.syscall === "stat") { e.syscall = "access"; e.message = e.message.replace(", stat ", ", access "); }
        throw e;
      });
    } catch (e) {
      return Promise.reject(e);
    }
  };
  promiseFns[name] = promise;
  cbFns[name] = function (...a) {
    const cb = typeof a[a.length - 1] === "function" ? a.pop() : null;
    if (!cb) throw Object.assign(new TypeError('The "cb" argument must be of type function. Received undefined'), { code: "ERR_INVALID_ARG_TYPE" });
    promise(...a).then((v) => cb(null, v), (e) => cb(e));
  };
}

syncFns.existsSync = (p) => { try { return S("fs.exists")(toPath(p)); } catch { return false; } };
cbFns.exists = (p, cb) => { A("fs.exists")(toPath(p)).then((v) => cb(v), () => cb(false)); };
syncFns.readSync = function readSync(fd, buffer, offsetOrOpts, length, position) {
  let offset = offsetOrOpts;
  if (offsetOrOpts && typeof offsetOrOpts === "object") ({ offset = 0, length = buffer.length - offset, position = null } = offsetOrOpts);
  offset = offset || 0;
  if (length === undefined) length = buffer.length - offset;
  const data = fd === 0 ? S("io.stdin")(length) : S("fs.read")(fd, length, typeof position === "number" ? position : -1);
  buffer.set(data, offset);
  return data.length;
};
syncFns.writeSync = function writeSync(fd, data, a, b, c) {
  if (typeof data === "string") {
    const bytes = Buffer.from(data, typeof b === "string" ? b : "utf8");
    return S("fs.write")(fd, bytes, typeof a === "number" ? a : -1);
  }
  const offset = a || 0;
  const length = b === undefined ? data.length - offset : b;
  return S("fs.write")(fd, data.subarray(offset, offset + length), typeof c === "number" ? c : -1);
};
promiseFns.__noop = undefined;
delete promiseFns.__noop;
cbFns.read = (fd, buffer, offset, length, position, cb) => {
  if (typeof offset === "function") { cb = offset; offset = 0; length = buffer.length; position = null; }
  A("fs.read")(fd, length === undefined ? buffer.length - (offset || 0) : length, typeof position === "number" ? position : -1).then((d) => { buffer.set(d, offset || 0); cb(null, d.length, buffer); }, (e) => cb(e));
};
cbFns.write = (fd, data, a, b, c, cb) => {
  cb = [a, b, c, cb].find((x) => typeof x === "function");
  A("fs.write")(fd, typeof data === "string" ? Buffer.from(data) : data, -1).then((n) => cb(null, n, data), (e) => cb(e));
};

syncFns.cpSync = function cpSync(src, dest, opts) {
  src = toPath(src); dest = toPath(dest);
  const st = S("fs.stat")(src, false, false);
  const j = JSON.parse(st);
  if (j.type === "dir") {
    if (!(opts && opts.recursive)) throw Object.assign(new Error("Recursive option is required to copy a directory"), { code: "ERR_FS_EISDIR" });
    S("fs.mkdir")(dest, true);
    for (const [n] of S("fs.readdir")(src)) syncFns.cpSync(src + "/" + n, dest + "/" + n, opts);
  } else {
    S("fs.copyFile")(src, dest, !!(opts && opts.errorOnExist && !opts.force));
  }
};
promiseFns.cp = async (src, dest, opts) => syncFns.cpSync(src, dest, opts);
cbFns.cp = (src, dest, opts, cb) => { if (typeof opts === "function") { cb = opts; opts = {}; } promiseFns.cp(src, dest, opts).then(() => cb(null), cb); };

syncFns.opendirSync = (p) => {
  const entries = syncFns.readdirSync(p, { withFileTypes: true });
  let i = 0;
  return { path: toPath(p), readSync: () => entries[i++] || null, closeSync() {}, [Symbol.iterator]() { return entries[Symbol.iterator](); } };
};

const POLL_MS = 50;
function watchSnapshot(path, recursive) {
  let st;
  try { st = syncFns.statSync(path); } catch { return null; }
  if (!st.isDirectory()) return new Map([["", st.mtimeMs + ":" + st.size]]);
  const m = new Map();
  const walk = (dir, prefix) => {
    let ents;
    try { ents = syncFns.readdirSync(dir, { withFileTypes: true }); } catch { return; }
    for (const e of ents) {
      const rel = prefix ? prefix + "/" + e.name : e.name, full = dir + "/" + e.name;
      let sig = "?";
      try { const s2 = syncFns.statSync(full); sig = s2.mtimeMs + ":" + s2.size; } catch {}
      m.set(rel, sig);
      if (recursive && e.isDirectory()) walk(full, rel);
    }
  };
  walk(path, "");
  return m;
}
class FSWatcher extends require("node:events") {
  constructor(path, opts, listener) {
    super();
    if (typeof opts === "function") { listener = opts; opts = {}; }
    opts = typeof opts === "string" ? {} : opts || {};
    this._path = toPath(path);
    const base = this._path.replace(/[\/]+$/, "").split(/[\/]/).pop();
    this._snap = watchSnapshot(this._path, !!opts.recursive);
    if (this._snap === null) throw Object.assign(new Error("ENOENT: no such file or directory, watch '" + this._path + "'"), { code: "ENOENT", errno: -2, syscall: "watch", path: this._path });
    if (listener) this.on("change", listener);
    const enc = opts.encoding;
    const name = (n) => (enc === "buffer" ? Buffer.from(n) : n);
    this._timer = setInterval(() => {
      const next = watchSnapshot(this._path, !!opts.recursive), prev = this._snap;
      if (opts.signal && opts.signal.aborted) return this.close();
      if (next === null) { this._snap = new Map(); if (prev.size) this.emit("change", "rename", name(base)); return; }
      this._snap = next;
      for (const [k, v] of next) {
        if (!prev.has(k)) { this.emit("change", "rename", name(k || base)); this.emit("change", "change", name(k || base)); }
        else if (prev.get(k) !== v) this.emit("change", "change", name(k || base));
      }
      for (const k of prev.keys()) if (!next.has(k)) this.emit("change", "rename", name(k || base));
    }, POLL_MS);
    if (opts.persistent === false) this._timer.unref();
    if (opts.signal) opts.signal.addEventListener("abort", () => this.close(), { once: true });
  }
  close() { if (this._timer) { clearInterval(this._timer); this._timer = null; this.emit("close"); } }
  ref() { this._timer && this._timer.ref(); return this; }
  unref() { this._timer && this._timer.unref(); return this; }
}
syncFns.watch = (path, opts, listener) => new FSWatcher(path, opts, listener);

const statWatchers = new Map();
function statOrZero(p) {
  try { return syncFns.statSync(p); } catch {
    const z = new Date(0);
    return Object.assign(new Stats({ dev: 0, mode: 0, nlink: 0, uid: 0, gid: 0, ino: 0, size: 0, atimeMs: 0, mtimeMs: 0, ctimeMs: 0, birthtimeMs: 0, type: "file" }, false), { atime: z, mtime: z, ctime: z, birthtime: z });
  }
}
syncFns.watchFile = (path, opts, listener) => {
  if (typeof opts === "function") { listener = opts; opts = {}; }
  opts = opts || {};
  const p = toPath(path);
  let w = statWatchers.get(p);
  if (!w) {
    w = new (require("node:events"))();
    w.prev = statOrZero(p);
    w.timer = setInterval(() => {
      const cur = statOrZero(p);
      if (cur.mtimeMs !== w.prev.mtimeMs || cur.size !== w.prev.size) { const prev = w.prev; w.prev = cur; w.emit("change", cur, prev); }
    }, Math.min(opts.interval || 5007, 250));
    if (opts.persistent === false) w.timer.unref();
    statWatchers.set(p, w);
  }
  if (listener) w.on("change", listener);
  return w;
};
syncFns.unwatchFile = (path, listener) => {
  const p = toPath(path), w = statWatchers.get(p);
  if (!w) return;
  if (listener) w.off("change", listener); else w.removeAllListeners("change");
  if (!w.listenerCount("change")) { clearInterval(w.timer); statWatchers.delete(p); }
};

function mkFd(fd) {
  return {
    fd,
    async readFile(o) { return readFd(fd, o); },
    async writeFile(d, o) { return A("fs.write")(fd, toBytes(d, encOf(o)), -1).then(() => undefined); },
    async appendFile(d, o) { return A("fs.write")(fd, toBytes(d, encOf(o)), -1).then(() => undefined); },
    async read(buffer, offset, length, position) {
      if (buffer && !ArrayBuffer.isView(buffer)) ({ buffer = Buffer.alloc(16384), offset = 0, length, position = null } = buffer);
      offset = offset || 0;
      if (length === undefined) length = buffer.length - offset;
      const d = await A("fs.read")(fd, length, typeof position === "number" ? position : -1);
      buffer.set(d, offset);
      return { bytesRead: d.length, buffer };
    },
    async write(data, a, b, c) {
      const bytes = typeof data === "string" ? Buffer.from(data, typeof b === "string" ? b : "utf8") : data.subarray(a || 0, b === undefined ? undefined : (a || 0) + b);
      const n = await A("fs.write")(fd, bytes, typeof (typeof data === "string" ? a : c) === "number" ? (typeof data === "string" ? a : c) : -1);
      return { bytesWritten: n, buffer: data };
    },
    async stat(o) { return promiseFns.fstat(fd, o); },
    async sync() { return promiseFns.fsync(fd); },
    async datasync() { return promiseFns.fsync(fd); },
    async truncate(n) { return promiseFns.ftruncate(fd, n); },
    async chmod() {},
    async close() { return promiseFns.close(fd); },
    [Symbol.asyncDispose]() { return this.close(); },
    readLines() { return require("node:readline").createInterface({ input: this.createReadStream() })[Symbol.asyncIterator](); },
    createReadStream(o) { return fsExports.createReadStream(null, { ...o, fd }); },
    createWriteStream(o) { return fsExports.createWriteStream(null, { ...o, fd }); },
  };
}

const promises = {
  ...promiseFns,
  open: async (p, flags, mode) => mkFd(await promiseFns.open(p, flags, mode)),
  constants: undefined,
  watch(path, opts) {
    const queue = [], waiters = [];
    let done = false, err;
    const w = new FSWatcher(path, opts || {});
    w.on("change", (eventType, filename) => { const v = { value: { eventType, filename }, done: false }; const r = waiters.shift(); if (r) r.resolve(v); else queue.push(v); });
    const finish = () => { done = true; for (const r of waiters.splice(0)) r.resolve({ value: undefined, done: true }); };
    w.on("close", finish);
    return {
      [Symbol.asyncIterator]() { return this; },
      next() { if (queue.length) return Promise.resolve(queue.shift()); if (done) return Promise.resolve({ value: undefined, done: true }); return new Promise((resolve) => waiters.push({ resolve })); },
      return() { w.close(); finish(); return Promise.resolve({ value: undefined, done: true }); },
    };
  },
  opendir: async (p) => { const entries = await promiseFns.readdir(p, { withFileTypes: true }); return { path: toPath(p), async *[Symbol.asyncIterator]() { yield* entries; }, async read() { return entries.shift() || null; }, async close() {} }; },
};
promises.constants = { F_OK: 0, R_OK: 4, W_OK: 2, X_OK: 1, COPYFILE_EXCL: 1 };
const fsConstants = { F_OK: 0, R_OK: 4, W_OK: 2, X_OK: 1, COPYFILE_EXCL: 1, COPYFILE_FICLONE: 2, COPYFILE_FICLONE_FORCE: 4, ...kFlagMap, S_IFMT: 61440, S_IFREG: 32768, S_IFDIR: 16384, S_IFLNK: 40960 };

let streamMod;
function streams() { return streamMod || (streamMod = require("node:stream")); }

const fsExports = {
  ...syncFns,
  ...cbFns,
  promises,
  constants: fsConstants,
  F_OK: 0, R_OK: 4, W_OK: 2, X_OK: 1,
  Stats, Dirent,
  openSync: (p, flags, mode) => syncFns.openSync(p, flags, mode),
  createReadStream(path, opts) {
    if (typeof opts === "string") opts = { encoding: opts };
    opts = opts || {};
    const { Readable } = streams();
    const fd = opts.fd !== undefined ? opts.fd : syncFns.openSync(path, opts.flags || "r");
    let pos = opts.start === undefined ? -1 : opts.start;
    let remaining = opts.end === undefined ? Infinity : opts.end - (opts.start || 0) + 1;
    const r = new Readable({
      highWaterMark: opts.highWaterMark || 65536,
      encoding: opts.encoding,
      read(size) {
        if (remaining <= 0) { this.push(null); return; }
        A("fs.read")(fd, Math.min(size, remaining), pos).then((d) => {
          if (d.length === 0) { this.push(null); return; }
          remaining -= d.length;
          if (pos >= 0) pos += d.length;
          this.push(Buffer.from(d.buffer, d.byteOffset, d.length));
        }, (e) => this.destroy(e));
      },
      destroy(err, cb) { if (opts.autoClose !== false && opts.fd === undefined) { try { S("fs.close")(fd); } catch {} } cb(err); },
    });
    r.path = path;
    r.fd = fd;
    queueMicrotask(() => r.emit("open", fd));
    return r;
  },
  createWriteStream(path, opts) {
    if (typeof opts === "string") opts = { encoding: opts };
    opts = opts || {};
    const { Writable } = streams();
    const fd = opts.fd !== undefined ? opts.fd : syncFns.openSync(path, opts.flags || "w");
    const w = new Writable({
      decodeStrings: true,
      write(chunk, enc, cb) { A("fs.write")(fd, chunk, -1).then(() => cb(), cb); },
      final(cb) { cb(); },
      destroy(err, cb) { if (opts.autoClose !== false && opts.fd === undefined) { try { S("fs.close")(fd); } catch {} } cb(err); },
    });
    w.path = path;
    w.fd = fd;
    w.bytesWritten = 0;
    queueMicrotask(() => w.emit("open", fd));
    return w;
  },
};
fsExports.realpath.native = fsExports.realpath;
fsExports.realpathSync.native = fsExports.realpathSync;
fsExports.exists[require("node:util").promisify.custom] = (p) => A("fs.exists")(toPath(p)).catch(() => false);
for (const k of ["read", "write"]) {
  fsExports[k][require("node:util").promisify.custom] = (...a) => new Promise((res, rej) => cbFns[k](...a, (e, n, b) => (e ? rej(e) : res(k === "read" ? { bytesRead: n, buffer: b } : { bytesWritten: n, buffer: b }))));
}
module.exports = fsExports;
