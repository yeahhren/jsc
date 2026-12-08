"use strict";
const fs = require("node:fs");
const fsp = require("node:fs/promises");
const path = require("node:path");

function braceExpand(p) {
  const m = /\{([^{}]*)\}/.exec(p);
  if (!m) return [p];
  return m[1].split(",").flatMap((alt) => braceExpand(p.slice(0, m.index) + alt + p.slice(m.index + m[0].length)));
}

function toRegex(pattern) {
  let re = "";
  for (let i = 0; i < pattern.length; i++) {
    const c = pattern[i];
    if (c === "*") {
      if (pattern[i + 1] === "*") {
        i++;
        if (pattern[i + 1] === "/") { i++; re += "(?:[^/]+/)*"; } else re += ".*";
      } else re += "[^/]*";
    } else if (c === "?") re += "[^/]";
    else if (c === "[") { const j = pattern.indexOf("]", i); if (j < 0) re += "\\["; else { let cls = pattern.slice(i + 1, j); if (cls[0] === "!") cls = "^" + cls.slice(1); re += "[" + cls + "]"; i = j; } }
    else if (c === "\\") { re += "\\" + (pattern[++i] || ""); }
    else re += c.replace(/[.+^${}()|]/g, "\\$&");
  }
  return new RegExp("^" + re + "$");
}

class Glob {
  constructor(pattern) {
    this.pattern = pattern;
    this._res = braceExpand(pattern).map((p) => ({ p, re: toRegex(p.replace(/\\/g, "/")) }));
  }
  match(str) { const s = String(str).replace(/\\/g, "/"); return this._res.some((r) => r.re.test(s)); }
  async *scan(opts = {}) { yield* this._scan(typeof opts === "string" ? { cwd: opts } : opts); }
  *scanSync(opts = {}) { const o = typeof opts === "string" ? { cwd: opts } : opts; const cwd = path.resolve(o.cwd || "."); for (const f of this._walk(cwd, "", o)) yield f; }
  async *_scan(o) { for (const f of this.scanSync(o)) yield f; }
  *_walk(cwd, rel, o) {
    let entries;
    try { entries = fs.readdirSync(path.join(cwd, rel), { withFileTypes: true }); } catch { return; }
    for (const e of entries.sort((a, b) => (a.name < b.name ? -1 : 1))) {
      if (!o.dot && e.name.startsWith(".")) continue;
      const r = rel ? rel + "/" + e.name : e.name;
      const isDir = e.isDirectory() || (o.followSymlinks && e.isSymbolicLink() && fs.statSync(path.join(cwd, r)).isDirectory());
      if (isDir) {
        if (o.onlyFiles === false && this.match(r)) yield o.absolute ? path.join(cwd, r) : r;
        yield* this._walk(cwd, r, o);
      } else if (this.match(r)) yield o.absolute ? path.join(cwd, r) : r;
    }
  }
}

module.exports = { Glob };
