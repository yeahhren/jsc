"use strict";
const EventEmitter = require("events");

class Interface extends EventEmitter {
  constructor(input, output, completer, terminal) {
    super();
    let opts = input;
    if (!(input && typeof input.on === "function" && !("input" in input && typeof input.input === "object" && input.input !== null && typeof input.input.on === "function"))) opts = input || {};
    else opts = { input, output, completer, terminal };
    this.input = opts.input;
    this.output = opts.output;
    this.terminal = !!opts.terminal;
    this.line = "";
    this.closed = false;
    this._prompt = opts.prompt !== undefined ? opts.prompt : "> ";
    this._buffer = "";
    this._questions = [];
    this._paused = false;
    this._pendingLines = [];
    if (this.input) {
      this.input.on("data", (chunk) => this._onData(typeof chunk === "string" ? chunk : chunk.toString("utf8")));
      this.input.on("end", () => { if (this._buffer.length) { const l = this._buffer; this._buffer = ""; this._emitLine(l); } this.close(); });
      if (this.input.resume) this.input.resume();
    }
  }
  _onData(s) {
    this._buffer += s;
    let idx;
    while ((idx = this._buffer.search(/\r\n|\n|\r/)) !== -1) {
      const m = /\r\n|\n|\r/.exec(this._buffer);
      const line = this._buffer.slice(0, m.index);
      this._buffer = this._buffer.slice(m.index + m[0].length);
      this._emitLine(line);
    }
  }
  _emitLine(line) {
    if (this._questions.length) { const q = this._questions.shift(); q(line); return; }
    this.emit("line", line);
  }
  setPrompt(p) { this._prompt = p; }
  getPrompt() { return this._prompt; }
  prompt() { if (this.output) this.output.write(this._prompt); }
  question(query, opts, cb) {
    if (typeof opts === "function") cb = opts;
    if (this.closed) throw Object.assign(new Error("readline was closed"), { code: "ERR_USE_AFTER_CLOSE" });
    if (this.output) this.output.write(query);
    this._questions.push(cb);
  }
  write(d) { if (this.output && this.terminal) this.output.write(d); else this._onData(String(d)); }
  pause() { if (this.input && this.input.pause) this.input.pause(); this._paused = true; this.emit("pause"); return this; }
  resume() { if (this.input && this.input.resume) this.input.resume(); this._paused = false; this.emit("resume"); return this; }
  close() { if (this.closed) return; this.closed = true; if (this.input && this.input.pause) this.input.pause(); this.emit("close"); }
  getCursorPos() { return { rows: 0, cols: 0 }; }
  [Symbol.asyncIterator]() {
    const queue = [];
    let waiting = null;
    let done = false;
    this.on("line", (l) => { if (waiting) { const w = waiting; waiting = null; w({ value: l, done: false }); } else queue.push(l); });
    this.on("close", () => { done = true; if (waiting) { const w = waiting; waiting = null; w({ value: undefined, done: true }); } });
    const self = this;
    return {
      next() {
        if (queue.length) return Promise.resolve({ value: queue.shift(), done: false });
        if (done) return Promise.resolve({ value: undefined, done: true });
        return new Promise((r) => { waiting = r; });
      },
      return() { self.close(); return Promise.resolve({ value: undefined, done: true }); },
      [Symbol.asyncIterator]() { return this; },
    };
  }
}
function createInterface(a, b, c, d) { return new Interface(a, b, c, d); }
const promises = {
  Interface: class extends Interface {
    question(q, o) { return new Promise((res) => super.question(q, o || {}, res)); }
  },
  createInterface(...a) { return new promises.Interface(...a); },
};
module.exports = {
  Interface, createInterface, promises,
  clearLine: (s, d, cb) => { if (s.write) s.write(d < 0 ? "\x1b[1K" : d > 0 ? "\x1b[0K" : "\x1b[2K"); if (cb) cb(); return true; },
  clearScreenDown: (s, cb) => { if (s.write) s.write("\x1b[0J"); if (cb) cb(); return true; },
  cursorTo: (s, x, y, cb) => { if (typeof y === "function") { cb = y; y = undefined; } if (s.write) s.write(y === undefined ? "\x1b[" + (x + 1) + "G" : "\x1b[" + (y + 1) + ";" + (x + 1) + "H"); if (cb) cb(); return true; },
  moveCursor: (s, dx, dy, cb) => { let o = ""; if (dx < 0) o += "\x1b[" + -dx + "D"; else if (dx > 0) o += "\x1b[" + dx + "C"; if (dy < 0) o += "\x1b[" + -dy + "A"; else if (dy > 0) o += "\x1b[" + dy + "B"; if (s.write) s.write(o); if (cb) cb(); return true; },
  emitKeypressEvents: () => {},
};
