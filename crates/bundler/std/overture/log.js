"use strict";
const { paint, stripAnsi } = require("overture/color");
const util = require("node:util");

const LEVELS = { trace: 10, debug: 20, info: 30, warn: 40, error: 50, fatal: 60, silent: 100 };
const COLORS = { trace: "gray", debug: "cyan", info: "green", warn: "yellow", error: "red", fatal: "magenta" };

function serializeError(e) {
  return { name: e.name, message: e.message, stack: e.stack, ...(e.code ? { code: e.code } : {}), ...(e.cause ? { cause: e.cause instanceof Error ? serializeError(e.cause) : e.cause } : {}) };
}

function normalize(value) {
  if (value instanceof Error) return serializeError(value);
  if (typeof value === "bigint") return value.toString();
  return value;
}

class Logger {
  constructor({ level = process.env.LOG_LEVEL || "info", name, json = !process.stdout.isTTY, color, write, fields = {}, time = true } = {}) {
    if (!(level in LEVELS)) throw new RangeError("Unknown log level: " + level);
    this.level = level;
    this.name = name;
    this.json = json;
    this.fields = fields;
    this.time = time;
    this._paint = paint(color === undefined ? !process.env.NO_COLOR && !!process.stdout.isTTY : color);
    this._write = write || ((line, lvl) => (LEVELS[lvl] >= LEVELS.warn ? process.stderr : process.stdout).write(line + "\n"));
  }

  isEnabled(level) { return LEVELS[level] >= LEVELS[this.level]; }

  child(fields, name) {
    const c = new Logger({ level: this.level, name: name || this.name, json: this.json, color: false, write: this._write, fields: { ...this.fields, ...fields }, time: this.time });
    c._paint = this._paint;
    return c;
  }

  _emit(level, args) {
    if (!this.isEnabled(level)) return;
    let data = {};
    let message;
    if (args.length && args[0] && typeof args[0] === "object" && !(args[0] instanceof Error) && typeof args[1] === "string") {
      data = args[0];
      message = util.format(...args.slice(1));
    } else if (args[0] instanceof Error) {
      data = { err: args[0] };
      message = args.length > 1 ? util.format(...args.slice(1)) : args[0].message;
    } else message = util.format(...args);
    const now = new Date();
    if (this.json) {
      const rec = { level, ...(this.time ? { time: now.toISOString() } : {}), ...(this.name ? { name: this.name } : {}), ...this.fields };
      for (const k of Object.keys(data)) rec[k] = normalize(data[k]);
      rec.msg = message;
      this._write(JSON.stringify(rec), level);
      return;
    }
    const p = this._paint;
    const head = (this.time ? p.gray(now.toISOString().slice(11, 23)) + " " : "") + p[COLORS[level]].bold(level.toUpperCase().padEnd(5)) + " " + (this.name ? p.cyan(this.name) + " " : "");
    const extra = { ...this.fields };
    for (const k of Object.keys(data)) extra[k] = normalize(data[k]);
    const keys = Object.keys(extra);
    let line = head + message;
    if (keys.length) line += " " + p.gray(keys.map((k) => k + "=" + (typeof extra[k] === "string" ? extra[k] : util.inspect(extra[k], { breakLength: Infinity, depth: 3 }))).join(" "));
    this._write(line, level);
  }
}

for (const level of Object.keys(LEVELS)) {
  if (level === "silent") continue;
  Logger.prototype[level] = function (...args) { this._emit(level, args); };
}

function createLogger(options) { return new Logger(options); }

module.exports = { Logger, createLogger, LEVELS, stripAnsi };
