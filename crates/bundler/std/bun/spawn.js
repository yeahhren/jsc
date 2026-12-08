"use strict";
const cp = require("node:child_process");
const { ReadableStream } = require("overture:streams");
const { Blob } = require("overture:blob");

const spawnSyncOp = require("node:child_process")._rawOps;

function normalizeArgs(a, b) {
  if (Array.isArray(a)) return { cmd: a, ...(b || {}) };
  if (a && typeof a === "object") return a;
  throw new TypeError("Bun.spawn expects an array of strings or an options object with `cmd`");
}

function envObject(env) {
  if (!env) return undefined;
  const o = {};
  for (const k of Object.keys(env)) if (env[k] !== undefined) o[k] = String(env[k]);
  return o;
}

function stdioMode(v, d) {
  if (v === undefined || v === null) return d;
  if (v === "inherit" || v === "pipe" || v === "ignore") return v;
  if (v === "ignore") return "ignore";
  if (typeof v === "number") return "inherit";
  return "pipe";
}

async function inputBytes(v) {
  if (typeof v === "string") return Buffer.from(v);
  if (v instanceof Blob) return Buffer.from(await v.arrayBuffer());
  if (v instanceof ArrayBuffer) return Buffer.from(v);
  if (ArrayBuffer.isView(v)) return Buffer.from(v.buffer, v.byteOffset, v.byteLength);
  if (v instanceof Response) return Buffer.from(await v.arrayBuffer());
  return null;
}

class Subprocess {
  constructor(o) {
    const cmd = o.cmd.map(String);
    const modes = [stdioMode(o.stdin, "ignore"), stdioMode(o.stdout, "pipe"), stdioMode(o.stderr, "inherit")];
    const stdinIsPipe = o.stdin === "pipe" || (typeof o.stdin === "object" && o.stdin !== null && !(o.stdin instanceof Blob) && !ArrayBuffer.isView(o.stdin) && !(o.stdin instanceof ArrayBuffer)) || typeof o.stdin === "string" || o.stdin instanceof Blob || ArrayBuffer.isView(o.stdin) || o.stdin instanceof ArrayBuffer;
    const raw = cp._rawSpawn(cmd[0], cmd.slice(1), {
      cwd: o.cwd, env: envObject(o.env),
      stdio: [stdinIsPipe ? "pipe" : modes[0], modes[1], modes[2]],
      windowsHide: o.windowsHide,
    });
    if (raw.error) {
      const e = Object.assign(new Error("Executable not found in $PATH: \"" + cmd[0] + "\""), { code: "ENOENT", errno: -2, syscall: "spawn", path: cmd[0] });
      throw e;
    }
    this._id = raw.id;
    this.pid = raw.pid;
    this._modes = raw.modes;
    this.exitCode = null;
    this.signalCode = null;
    this.killed = false;
    this._onExit = o.onExit;
    const ops = cp._rawOps;
    const id = raw.id;
    this.stdin = null;
    if (raw.modes[0] === "pipe") {
      const self = this;
      let chain = Promise.resolve();
      this.stdin = {
        write(c) { const b = typeof c === "string" ? Buffer.from(c) : Buffer.from(c.buffer ? c.buffer : c, c.byteOffset || 0, c.byteLength); chain = chain.then(() => ops.write(id, b)).catch(() => {}); return b.length; },
        flush() { return chain; },
        end() { chain = chain.then(() => { try { ops.closeStdin(id); } catch {} }); return chain; },
        ref() {}, unref() {},
      };
      if (o.stdin !== "pipe" && o.stdin !== undefined) {
        inputBytes(o.stdin).then((b) => { if (b) this.stdin.write(b); this.stdin.end(); });
      }
    }
    const stream = (which) => {
      let done = false;
      return new ReadableStream({
        async pull(c) {
          if (done) return;
          const b = await ops.read(id, which, 65536);
          if (b.length === 0) { done = true; c.close(); return; }
          c.enqueue(new Uint8Array(b.buffer.slice(b.byteOffset, b.byteOffset + b.length)));
        },
      }, { highWaterMark: 0 });
    };
    this.stdout = raw.modes[1] === "pipe" ? stream("stdout") : null;
    this.stderr = raw.modes[2] === "pipe" ? stream("stderr") : null;
    this.exited = ops.wait(id).then(([code]) => {
      if (code === undefined) { this.signalCode = "SIGTERM"; this.exitCode = null; }
      else this.exitCode = code;
      if (this._onExit) { try { this._onExit(this, this.exitCode, this.signalCode, undefined); } catch {} }
      return code === undefined ? 143 : code;
    });
    this.exited.catch(() => {});
  }
  kill(sig) { if (this.exitCode !== null || this.signalCode) return; this.killed = true; try { cp._rawOps.kill(this._id); } catch {} }
  ref() {}
  unref() {}
  get readable() { return this.stdout; }
  [Symbol.dispose]() { this.kill(); }
}

function spawn(a, b) { return new Subprocess(normalizeArgs(a, b)); }

function spawnSync(a, b) {
  const o = normalizeArgs(a, b);
  const cmd = o.cmd.map(String);
  const input = typeof o.stdin === "string" ? Buffer.from(o.stdin) : o.stdin instanceof ArrayBuffer ? Buffer.from(o.stdin) : ArrayBuffer.isView(o.stdin) ? Buffer.from(o.stdin.buffer, o.stdin.byteOffset, o.stdin.byteLength) : undefined;
  const r = cp.spawnSync(cmd[0], cmd.slice(1), { cwd: o.cwd, env: envObject(o.env), input, stdio: [o.stdin === "inherit" ? "inherit" : "pipe", stdioMode(o.stdout, "pipe"), stdioMode(o.stderr, "pipe")] });
  if (r.error && r.error.code === "ENOENT") throw Object.assign(new Error("Executable not found in $PATH: \"" + cmd[0] + "\""), { code: "ENOENT", errno: -2, syscall: "spawn", path: cmd[0] });
  return {
    success: r.status === 0,
    exitCode: r.status === null ? 143 : r.status,
    signalCode: r.signal || undefined,
    stdout: r.stdout,
    stderr: r.stderr,
    pid: r.pid,
    resourceUsage: { cpuTime: { user: 0, system: 0, total: 0 }, maxRSS: 0 },
  };
}

module.exports = { spawn, spawnSync, Subprocess };
