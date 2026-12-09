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
var __esms = new WeakSet();
function __ov_ns(m, node) {
  if (m !== null && (typeof m === "object" || typeof m === "function")) {
    if (m.__esModule && (!node || __esms.has(m))) return m;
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
var __mocks = {};
var __extensions = { ".js": function () {}, ".json": function () {}, ".node": function () {} };
var __modcache = {};
function __load(id) {
  var c = __cache[id];
  if (c) return c.exports;
  var mk = __mocks[id];
  if (mk) return mk;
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
  require.__id = function (spec) { return deps[spec]; };
  require.extensions = __extensions;
  require.cache = __modcache;
  Object.defineProperty(require, "main", { get: function () { return __entry >= 0 && __cache[__entry] ? __cache[__entry] : undefined; } });
  require.resolve = function (spec) {
    var t = deps[spec];
    if (t === undefined || __defs[t].file.indexOf("missing:") === 0) {
      var e = new Error("Cannot find module '" + spec + "'");
      e.code = "MODULE_NOT_FOUND";
      throw e;
    }
    return __defs[t].file;
  };
  require.resolve.paths = function () { return []; };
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
  if (d.esm) __esms.add(module.exports);
  d.fn.call(d.esm ? undefined : module.exports, module.exports, module, require, dyn, meta, d.file, d.dir);
  return module.exports;
}
function __mockExports(id, value) {
  if (value === null || (typeof value !== "object" && typeof value !== "function")) value = { default: value };
  if (__defs[id].esm && !Object.prototype.hasOwnProperty.call(value, "__esModule")) Object.defineProperty(value, "__esModule", { value: true });
  var c = __cache[id];
  if (c && c.exports !== null && typeof c.exports === "object" && typeof value === "object") {
    var old = c.exports, ks = Object.keys(old), i;
    for (i = 0; i < ks.length; i++) { try { delete old[ks[i]]; } catch (e) {} }
    ks = Object.keys(value);
    for (i = 0; i < ks.length; i++) Object.defineProperty(old, ks[i], { value: value[ks[i]], writable: true, enumerable: true, configurable: true });
    __mocks[id] = old;
  } else {
    __mocks[id] = value;
    if (c) c.exports = value;
  }
}
Object.defineProperty(globalThis, "__ov_mock", { configurable: true, enumerable: false, writable: true, value: function (spec, factory) {
  var ids = [], i, t;
  for (i = 0; i < __defs.length; i++) {
    t = __defs[i] && __defs[i].deps[spec];
    if (t !== undefined && ids.indexOf(t) < 0) ids.push(t);
  }
  if (!ids.length && typeof spec === "string" && __files[spec] !== undefined) ids.push(__files[spec]);
  if (!ids.length) return false;
  var make = function () { return typeof factory === "function" ? factory() : factory; };
  for (i = 0; i < ids.length; i++) {
    var v = make();
    if (v && typeof v.then === "function") throw new Error("mock.module factories must be synchronous in Overture");
    __mockExports(ids[i], v);
  }
  return true;
} });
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
function __ov_wk(req, spec) { return "\u0000ovw:" + req.__id(spec); }
function __ov_boot(root, wt) {
  try {
    var e = __host.op("proc.env")();
    for (var i = 0; i < e.length; i++) {
      if (e[i][0] === "OVERTURE_WORKER") {
        var cfg = JSON.parse(e[i][1]);
        Object.defineProperty(globalThis, "__ov_worker", { value: cfg, enumerable: false, configurable: true });
        if (wt >= 0) __load(wt);
        return cfg.entry;
      }
    }
  } catch (_) {}
  return root;
}
function __run(id) {
  if (id < 0) return undefined;
  __entry = id;
  var d = __defs[id];
  if (d.tla) {
    var module = { exports: {}, id: d.file, filename: d.file };
    __cache[id] = module;
    var deps = d.deps;
    var require = function (spec) { return __load(deps[spec]); };
    require.__id = function (spec) { return deps[spec]; };
    var meta = { url: "file:///" + d.file.replace(/^\//, ""), filename: d.file, dirname: d.dir, main: true, path: d.file, dir: d.dir };
    var dyn = function (spec) { return Promise.resolve().then(function () { return __ov_ns(__load(deps[spec])); }); };
    var r = d.fn.call(undefined, module.exports, module, require, dyn, meta, d.file, d.dir);
    return r;
  }
  return __load(id);
}
