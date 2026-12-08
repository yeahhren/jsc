"use strict";
const { Writable } = require("node:stream");
const util = require("node:util");
class Console {
  constructor(opts, stderr) {
    if (opts && typeof opts.write === "function") opts = { stdout: opts, stderr };
    this._out = (opts && opts.stdout) || process.stdout; this._err = (opts && opts.stderr) || this._out; this._indent = ""; this._counts = new Map(); this._timers = new Map();
    for (const k of Object.getOwnPropertyNames(Console.prototype)) if (k !== "constructor" && typeof this[k] === "function") this[k] = this[k].bind(this);
  }
  _w(s, err) { (err ? this._err : this._out).write(this._indent + String(s).replace(/\n/g, "\n" + this._indent) + "\n"); }
  log(...a) { this._w(util.format(...a)); } info(...a) { this.log(...a); } debug(...a) { this.log(...a); }
  error(...a) { this._w(util.format(...a), true); } warn(...a) { this.error(...a); }
  trace(...a) { this._w("Trace: " + util.format(...a) + "\n" + (new Error().stack || "").split("\n").slice(2).join("\n"), true); }
  dir(o, opts) { this._w(util.inspect(o, opts)); }
  assert(c, ...a) { if (!c) this.error("Assertion failed" + (a.length ? ": " + util.format(...a) : "")); }
  group(...a) { if (a.length) this.log(...a); this._indent += "  "; } groupEnd() { this._indent = this._indent.slice(2); }
  count(l = "default") { const n = (this._counts.get(l) || 0) + 1; this._counts.set(l, n); this.log(l + ": " + n); } countReset(l = "default") { this._counts.delete(l); }
  time(l = "default") { this._timers.set(l, performance.now()); } timeEnd(l = "default") { const t = this._timers.get(l); if (t !== undefined) { this.log(l + ": " + (performance.now() - t).toFixed(3) + "ms"); this._timers.delete(l); } } timeLog(l = "default", ...a) { const t = this._timers.get(l); if (t !== undefined) this.log(l + ": " + (performance.now() - t).toFixed(3) + "ms", ...a); }
  table(d) { this.log(util.inspect(d)); }
}
module.exports = Object.assign(Object.create(globalThis.console), { Console });
