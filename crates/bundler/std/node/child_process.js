"use strict";
const H = __host;
const spawnSyncOp = H.op("child.spawnSync");
const EventEmitter = require("events");

function normalize(cmd, args, opts) {
  if (!Array.isArray(args)) { opts = args; args = []; }
  opts = opts || {};
  let file = cmd;
  if (opts.shell) {
    const line = [cmd, ...args].join(" ");
    if (process.platform === "win32") { file = typeof opts.shell === "string" ? opts.shell : process.env.ComSpec || "cmd.exe"; args = ["/d", "/s", "/c", line]; }
    else { file = typeof opts.shell === "string" ? opts.shell : "/bin/sh"; args = ["-c", line]; }
  }
  return { file, args: args.map(String), opts };
}

function stdioOpts(opts) {
  const s = opts.stdio;
  const o = {};
  if (s === "inherit") { o.stdin = o.stdout = o.stderr = "inherit"; }
  else if (Array.isArray(s)) { const names = ["stdin", "stdout", "stderr"]; for (let i = 0; i < 3; i++) if (s[i] === "inherit" || s[i] === 0 || s[i] === 1 || s[i] === 2) o[names[i]] = "inherit"; }
  const j = { cwd: opts.cwd ? String(opts.cwd) : undefined, env: opts.env, ...o };
  return JSON.stringify(j);
}

function spawnSync(cmd, args, opts) {
  const n = normalize(cmd, args, opts);
  const input = n.opts.input === undefined ? undefined : typeof n.opts.input === "string" ? Buffer.from(n.opts.input) : n.opts.input;
  const [status, stdout, stderr, code, message] = spawnSyncOp(n.file, n.args, stdioOpts(n.opts), input);
  const enc = n.opts.encoding && n.opts.encoding !== "buffer" ? n.opts.encoding : null;
  const conv = (b) => (b === undefined ? null : enc ? Buffer.from(b).toString(enc) : Buffer.from(b));
  const r = { pid: 0, output: null, stdout: conv(stdout), stderr: conv(stderr), status: status === undefined ? null : status, signal: null };
  r.output = [null, r.stdout, r.stderr];
  if (code) r.error = Object.assign(new Error("spawnSync " + cmd + " " + code), { code, errno: -2, syscall: "spawnSync " + cmd, path: cmd, spawnargs: n.args });
  return r;
}

function execFileSync(file, args, opts) {
  const r = spawnSync(file, args, opts);
  if (r.error) throw r.error;
  const o = Array.isArray(args) ? opts : args;
  if (r.stderr && r.stderr.length && !(o && o.stdio)) process.stderr.write(r.stderr);
  if (r.status !== 0) {
    const e = new Error("Command failed: " + file + (Array.isArray(args) ? " " + args.join(" ") : ""));
    e.status = r.status; e.signal = r.signal; e.output = r.output; e.pid = r.pid; e.stdout = r.stdout; e.stderr = r.stderr;
    throw e;
  }
  return r.stdout;
}
function execSync(cmd, opts) { return execFileSync(cmd, [], { ...opts, shell: true }); }

const rawOps = {
  spawn: H.op("child.spawn"), read: H.opAsync("child.read"), write: H.opAsync("child.write"),
  closeStdin: H.op("child.closeStdin"), wait: H.opAsync("child.wait"), kill: H.op("child.kill"),
};

function stdioModes(opts) {
  const s = opts.stdio;
  const map = (v, d) => (v === undefined || v === null ? d : v === "inherit" || v === 0 || v === 1 || v === 2 || v === process.stdin || v === process.stdout || v === process.stderr ? "inherit" : v === "ignore" ? "ignore" : "pipe");
  if (typeof s === "string") return [map(s, "pipe"), map(s, "pipe"), map(s, "pipe")];
  if (Array.isArray(s)) return [map(s[0], "pipe"), map(s[1], "pipe"), map(s[2], "pipe")];
  return ["pipe", "pipe", "pipe"];
}

function rawSpawn(file, args, opts) {
  const modes = stdioModes(opts);
  const j = JSON.stringify({ cwd: opts.cwd ? String(opts.cwd) : undefined, env: opts.env, stdin: modes[0], stdout: modes[1], stderr: modes[2], windowsHide: !!opts.windowsHide });
  const [id, pid, message] = rawOps.spawn(file, args, j);
  return { id, pid, error: id === undefined ? { code: pid, message } : null, modes };
}

const signals = { SIGTERM: 15, SIGKILL: 9, SIGINT: 2, SIGHUP: 1 };

class ChildProcess extends EventEmitter {
  constructor() {
    super();
    this.stdin = null; this.stdout = null; this.stderr = null;
    this.stdio = [null, null, null];
    this.pid = undefined;
    this.exitCode = null;
    this.signalCode = null;
    this.killed = false;
    this.connected = false;
    this.spawnfile = ""; this.spawnargs = [];
    this._id = undefined;
  }
  kill(sig) {
    if (this._id === undefined || this.exitCode !== null || this.signalCode !== null) return false;
    this.killed = true;
    this._killSig = typeof sig === "string" ? sig : sig === undefined ? "SIGTERM" : Object.keys(signals).find((k) => signals[k] === sig) || "SIGTERM";
    try { rawOps.kill(this._id); } catch { return false; }
    return true;
  }
  _track(p) {
    if (this._ps === undefined) { this._ps = new Set(); this._refed = true; }
    this._ps.add(p);
    if (!this._refed) __host.setRef(p, false);
    p.then(() => this._ps.delete(p), () => this._ps.delete(p));
    return p;
  }
  _setRef(v) { this._refed = v; if (this._ps) for (const p of this._ps) __host.setRef(p, v); return this; }
  ref() { return this._setRef(true); }
  unref() { return this._setRef(false); }
  disconnect() {}
  send() { return false; }
  [Symbol.dispose]() { this.kill(); }
}

function spawn(cmd, args, opts) {
  const n = normalize(cmd, args, opts);
  const { Readable, Writable } = require("node:stream");
  const cp = new ChildProcess();
  cp.spawnfile = n.file; cp.spawnargs = [n.file, ...n.args];
  const raw = rawSpawn(n.file, n.args, n.opts);
  if (raw.error) {
    const e = Object.assign(new Error("spawn " + cmd + " " + raw.error.code), { code: raw.error.code, errno: -2, syscall: "spawn " + cmd, path: cmd, spawnargs: n.args });
    setImmediate(() => { cp.emit("error", e); cp.emit("close", -2, null); });
    cp.stdout = new Readable({ read() { this.push(null); } }); cp.stderr = new Readable({ read() { this.push(null); } });
    return cp;
  }
  cp._id = raw.id; cp.pid = raw.pid;
  const id = raw.id;
  const reader = (which) => {
    let reading = false;
    return new Readable({
      read() {
        if (reading) return;
        reading = true;
        cp._track(rawOps.read(id, which, 65536)).then((b) => {
          reading = false;
          if (b.length === 0) this.push(null); else if (this.push(Buffer.from(b.buffer, b.byteOffset, b.length))) this._read();
        }, (e) => { reading = false; this.destroy(e); });
      },
    });
  };
  cp.stdout = raw.modes[1] === "pipe" ? reader("stdout") : null;
  cp.stderr = raw.modes[2] === "pipe" ? reader("stderr") : null;
  cp.stdin = raw.modes[0] === "pipe" ? new Writable({
    write(chunk, enc, cb) { rawOps.write(id, typeof chunk === "string" ? Buffer.from(chunk, enc) : chunk).then(() => cb(), (e) => cb(e.code === "EPIPE" ? null : e)); },
    final(cb) { try { rawOps.closeStdin(id); } catch {} cb(); },
  }) : null;
  cp.stdio = [cp.stdin, cp.stdout, cp.stderr];
  if (cp.stdin) cp.stdin.on("error", () => {});
  let pending = (cp.stdout ? 1 : 0) + (cp.stderr ? 1 : 0), exited = false, status = null;
  const maybeClose = () => { if (exited && pending === 0) cp.emit("close", cp.exitCode, cp.signalCode); };
  for (const s of [cp.stdout, cp.stderr]) if (s) s.once("close", () => { pending--; maybeClose(); });
  setImmediate(() => cp.emit("spawn"));
  cp._track(rawOps.wait(id)).then(([code]) => {
    exited = true;
    if (code === undefined) { cp.signalCode = cp._killSig || "SIGTERM"; cp.exitCode = null; }
    else if (cp.killed && cp._killSig && code !== 0 && process.platform === "win32") { cp.signalCode = cp._killSig; cp.exitCode = null; }
    else cp.exitCode = code;
    if (cp.stdin && !cp.stdin.destroyed) cp.stdin.destroy();
    cp.emit("exit", cp.exitCode, cp.signalCode);
    if (cp.stdout && !cp.stdout.readableEnded) cp.stdout.resume();
    if (cp.stderr && !cp.stderr.readableEnded) cp.stderr.resume();
    maybeClose();
  });
  if (n.opts.timeout) { const t = setTimeout(() => cp.kill(n.opts.killSignal || "SIGTERM"), n.opts.timeout); cp.once("close", () => clearTimeout(t)); }
  if (n.opts.signal) {
    const abort = () => { cp.kill(); cp.emit("error", Object.assign(new Error("The operation was aborted"), { name: "AbortError", code: "ABORT_ERR" })); };
    if (n.opts.signal.aborted) setImmediate(abort); else n.opts.signal.addEventListener("abort", abort, { once: true });
  }
  return cp;
}

function execFile(file, args, opts, cb) {
  if (typeof args === "function") { cb = args; args = []; opts = {}; }
  else if (typeof opts === "function") { cb = opts; opts = Array.isArray(args) ? {} : args; if (!Array.isArray(args)) args = []; }
  else if (!Array.isArray(args)) { opts = args; args = []; }
  opts = opts || {};
  const cp = spawn(file, args, { ...opts, stdio: ["ignore", "pipe", "pipe"] });
  const enc = opts.encoding === undefined ? "utf8" : opts.encoding;
  const out = [], err = [];
  if (cp.stdout) cp.stdout.on("data", (c) => out.push(c));
  if (cp.stderr) cp.stderr.on("data", (c) => err.push(c));
  const conv = (parts) => { const b = Buffer.concat(parts); return enc && enc !== "buffer" ? b.toString(enc) : b; };
  let done = false;
  const finish = (e, code, signal) => {
    if (done) return;
    done = true;
    const stdout = conv(out), stderr = conv(err);
    let error = e || null;
    if (!error && (code !== 0 || signal)) {
      const cmdline = file + (args.length ? " " + args.join(" ") : "");
      error = Object.assign(new Error("Command failed: " + cmdline + "\n" + stderr), { code: code === null ? undefined : code, killed: cp.killed, signal, cmd: cmdline });
    }
    if (error) { error.stdout = stdout; error.stderr = stderr; }
    if (cb) cb(error, stdout, stderr);
  };
  cp.on("error", (e) => finish(e, null, null));
  cp.on("close", (code, signal) => finish(null, code, signal));
  return cp;
}
function exec(cmd, opts, cb) {
  if (typeof opts === "function") { cb = opts; opts = {}; }
  return execFile(cmd, [], { ...opts, shell: opts && typeof opts.shell === "string" ? opts.shell : true }, cb);
}
exec[require("node:util").promisify.custom] = (cmd, opts) => new Promise((res, rej) => exec(cmd, opts, (e, stdout, stderr) => (e ? rej(Object.assign(e, { stdout, stderr })) : res({ stdout, stderr }))));
execFile[require("node:util").promisify.custom] = (f, a, o) => new Promise((res, rej) => execFile(f, a, o, (e, stdout, stderr) => (e ? rej(Object.assign(e, { stdout, stderr })) : res({ stdout, stderr }))));

module.exports = { _rawSpawn: rawSpawn, _rawOps: rawOps, spawn, spawnSync, exec, execSync, execFile, execFileSync, fork() { throw new Error("child_process.fork is not supported"); }, ChildProcess };
