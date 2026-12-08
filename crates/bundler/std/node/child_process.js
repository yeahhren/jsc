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

class ChildProcess extends EventEmitter {
  constructor() {
    super();
    const { PassThrough } = require("node:stream");
    this.stdout = new PassThrough();
    this.stderr = new PassThrough();
    this.stdin = new (require("node:stream").Writable)({ write(c, e, cb) { cb(); } });
    this.pid = 0;
    this.exitCode = null;
    this.signalCode = null;
    this.killed = false;
    this.connected = false;
  }
  kill() { this.killed = true; return true; }
  ref() {}
  unref() {}
}

function spawn(cmd, args, opts) {
  const n = normalize(cmd, args, opts);
  const cp = new ChildProcess();
  const inputChunks = [];
  const stdin = n.opts.stdio === "inherit" ? null : cp.stdin;
  if (stdin) { stdin._write = (c, e, cb) => { inputChunks.push(c); cb(); }; }
  const run = () => {
    const [status, stdout, stderr, code, message] = spawnSyncOp(n.file, n.args, stdioOpts(n.opts), inputChunks.length ? Buffer.concat(inputChunks) : undefined);
    if (code) {
      const e = Object.assign(new Error("spawn " + cmd + " " + code), { code, errno: -2, syscall: "spawn " + cmd, path: cmd, spawnargs: n.args });
      cp.emit("error", e);
      cp.emit("close", -2, null);
      return;
    }
    if (stdout && stdout.length) cp.stdout.write(Buffer.from(stdout));
    if (stderr && stderr.length) cp.stderr.write(Buffer.from(stderr));
    cp.stdout.end();
    cp.stderr.end();
    cp.exitCode = status;
    cp.emit("exit", status, null);
    cp.emit("close", status, null);
  };
  if (stdin) { stdin.on("finish", () => setImmediate(run)); setTimeout(() => { if (!stdin.writableEnded && !n.opts.waitForStdin) stdin.end(); }, 0); }
  else setImmediate(run);
  return cp;
}

function execFile(file, args, opts, cb) {
  if (typeof args === "function") { cb = args; args = []; opts = {}; }
  else if (typeof opts === "function") { cb = opts; opts = Array.isArray(args) ? {} : args; if (!Array.isArray(args)) args = []; }
  opts = opts || {};
  const cp = new ChildProcess();
  setImmediate(() => {
    const r = spawnSync(file, args, { ...opts, encoding: opts.encoding || "utf8" });
    let err = null;
    if (r.error) err = r.error;
    else if (r.status !== 0) { err = new Error("Command failed: " + file + " " + args.join(" ") + "\n" + (r.stderr || "")); err.code = r.status; err.killed = false; err.signal = null; err.cmd = file + " " + args.join(" "); }
    if (cb) cb(err, r.stdout, r.stderr);
    cp.exitCode = r.status;
    cp.emit("exit", r.status, null);
    cp.emit("close", r.status, null);
  });
  return cp;
}
function exec(cmd, opts, cb) {
  if (typeof opts === "function") { cb = opts; opts = {}; }
  return execFile(cmd, [], { ...opts, shell: true }, cb);
}
exec[require("node:util").promisify.custom] = (cmd, opts) => new Promise((res, rej) => exec(cmd, opts, (e, stdout, stderr) => (e ? rej(Object.assign(e, { stdout, stderr })) : res({ stdout, stderr }))));
execFile[require("node:util").promisify.custom] = (f, a, o) => new Promise((res, rej) => execFile(f, a, o, (e, stdout, stderr) => (e ? rej(Object.assign(e, { stdout, stderr })) : res({ stdout, stderr }))));

module.exports = { spawn, spawnSync, exec, execSync, execFile, execFileSync, fork() { throw new Error("child_process.fork is not supported"); }, ChildProcess };
