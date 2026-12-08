(function () {
"use strict";
var __defs = [];
var __cache = [];
var __files = {};
var __entry = -1;
if (typeof global === "undefined") Object.defineProperty(globalThis, "global", { value: globalThis, writable: true, configurable: true });
function __ov_export(o, g) {
  var keys = Object.keys(g);
  for (var i = 0; i < keys.length; i++) {
    Object.defineProperty(o, keys[i], { get: g[keys[i]], enumerable: true, configurable: true });
  }
}
function __ov_star(o, m) {
  var keys = Object.keys(m);
  for (var i = 0; i < keys.length; i++) {
    (function (k) {
      if (k !== "default" && k !== "__esModule" && !Object.prototype.hasOwnProperty.call(o, k)) {
        Object.defineProperty(o, k, { get: function () { return m[k]; }, enumerable: true, configurable: true });
      }
    })(keys[i]);
  }
}
var __nsCache = new WeakMap();
function __ov_ns(m) {
  if (m !== null && (typeof m === "object" || typeof m === "function")) {
    if (m.__esModule) return m;
    var c = __nsCache.get(m);
    if (c) return c;
    var ns = { default: m };
    var keys = Object.keys(m);
    for (var i = 0; i < keys.length; i++) {
      (function (k) {
        if (k !== "default") Object.defineProperty(ns, k, { get: function () { return m[k]; }, enumerable: true, configurable: true });
      })(keys[i]);
    }
    Object.defineProperty(ns, "__esModule", { value: true });
    __nsCache.set(m, ns);
    return ns;
  }
  return { default: m, __esModule: true };
}
function __def(id, file, dir, esm, tla, deps, fn) {
  __defs[id] = { file: file, dir: dir, esm: esm, tla: tla, deps: deps, fn: fn };
  __files[file] = id;
}
function __normalize(p) {
  var parts = p.split("/");
  var out = [];
  for (var i = 0; i < parts.length; i++) {
    var s = parts[i];
    if (s === "..") out.pop();
    else if (s !== "." && !(s === "" && i > 0)) out.push(s);
  }
  return out.join("/");
}
function __load(id) {
  var c = __cache[id];
  if (c) return c.exports;
  var d = __defs[id];
  var module = { exports: {}, id: d.file, filename: d.file };
  __cache[id] = module;
  var deps = d.deps;
  var require = function (spec) {
    var t = deps[spec];
    if (t === undefined) {
      var e = new Error("Cannot find module '" + spec + "'");
      e.code = "MODULE_NOT_FOUND";
      throw e;
    }
    return __load(t);
  };
  var dyn = function (spec) {
    return new Promise(function (resolve, reject) {
      var t = deps[spec];
      if (t === undefined && typeof spec === "string" && (spec.charAt(0) === "." || spec.charAt(0) === "/")) {
        var base = spec.charAt(0) === "/" ? spec : d.dir + "/" + spec;
        base = __normalize(base);
        var cands = [base, base + ".js", base + ".ts", base + ".mjs", base + ".json", base + "/index.js", base + "/index.ts"];
        for (var i = 0; i < cands.length && t === undefined; i++) if (__files[cands[i]] !== undefined) t = __files[cands[i]];
      }
      if (t === undefined) {
        var e = new Error("Cannot find module '" + spec + "'");
        e.code = "ERR_MODULE_NOT_FOUND";
        reject(e);
        return;
      }
      try { resolve(__ov_ns(__load(t))); } catch (err) { reject(err); }
    });
  };
  var url = "file:///" + d.file.replace(/^\//, "");
  var meta = { url: url, filename: d.file, dirname: d.dir, main: id === __entry, path: d.file, dir: d.dir,
    resolve: function (s) { var t = deps[s]; return t === undefined ? s : "file:///" + __defs[t].file.replace(/^\//, ""); } };
  d.fn.call(d.esm ? undefined : module.exports, module.exports, module, require, dyn, meta, d.file, d.dir);
  return module.exports;
}
function __global(name, id, exp) {
  Object.defineProperty(globalThis, name, {
    configurable: true,
    enumerable: false,
    get: function () {
      var m = __load(id);
      var v = exp === "" ? m : m[exp];
      Object.defineProperty(globalThis, name, { value: v, writable: true, configurable: true, enumerable: false });
      return v;
    },
    set: function (v) { Object.defineProperty(globalThis, name, { value: v, writable: true, configurable: true, enumerable: false }); },
  });
}
function __bunext(name, id) {
  var t = globalThis.__ov_bun_ext;
  if (!t) { t = {}; Object.defineProperty(globalThis, "__ov_bun_ext", { value: t, enumerable: false, configurable: true }); }
  t[name] = function () { return __load(id); };
}
function __run(id) {
  __entry = id;
  var d = __defs[id];
  if (d.tla) {
    var module = { exports: {}, id: d.file, filename: d.file };
    __cache[id] = module;
    var deps = d.deps;
    var require = function (spec) { return __load(deps[spec]); };
    var meta = { url: "file:///" + d.file.replace(/^\//, ""), filename: d.file, dirname: d.dir, main: true, path: d.file, dir: d.dir };
    var dyn = function (spec) { return Promise.resolve().then(function () { return __ov_ns(__load(deps[spec])); }); };
    var r = d.fn.call(undefined, module.exports, module, require, dyn, meta, d.file, d.dir);
    return r;
  }
  return __load(id);
}
