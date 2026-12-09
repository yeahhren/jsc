"use strict";
const builtins = ["_http_agent", "_http_client", "_http_common", "_http_incoming", "_http_outgoing", "_http_server", "_stream_duplex", "_stream_passthrough", "_stream_readable", "_stream_transform", "_stream_wrap", "_stream_writable", "assert", "assert/strict", "async_hooks", "buffer", "child_process", "cluster", "console", "constants", "crypto", "dgram", "diagnostics_channel", "dns", "dns/promises", "domain", "events", "fs", "fs/promises", "http", "http2", "https", "inspector", "module", "net", "os", "path", "path/posix", "path/win32", "perf_hooks", "process", "punycode", "querystring", "readline", "readline/promises", "repl", "stream", "stream/consumers", "stream/promises", "stream/web", "string_decoder", "sys", "timers", "timers/promises", "tls", "trace_events", "tty", "url", "util", "util/types", "v8", "vm", "worker_threads", "zlib"];

function notFound(id, from) {
  const e = new Error("Cannot find module '" + id + "'" + (from ? "\nRequire stack:\n- " + from : ""));
  e.code = "MODULE_NOT_FOUND";
  return e;
}

function Module(id = "", parent) {
  this.id = id;
  this.path = id ? id.replace(/[\/][^\/]*$/, "") : ".";
  this.exports = {};
  this.filename = null;
  this.loaded = false;
  this.children = [];
  this.paths = [];
  this.parent = parent;
  if (parent && parent.children) parent.children.push(this);
}

const isBuiltin = (n) => builtins.includes(String(n).replace(/^node:/, ""));

Module.prototype.require = function (id) {
  return Module._load(id, this, false);
};
Module.prototype._compile = function () { throw Object.assign(new Error("Module.prototype._compile is not supported by Overture"), { code: "ERR_FEATURE_UNAVAILABLE_ON_PLATFORM" }); };

Module._cache = Object.create(null);
Module._pathCache = Object.create(null);
Module._extensions = Object.assign(Object.create(null), { ".js": () => {}, ".json": () => {}, ".node": () => {} });
Module.globalPaths = [];
Module.builtinModules = builtins.slice();
Module.isBuiltin = isBuiltin;
Module._load = function (request, parent) {
  const hit = Module._cache[request];
  if (hit) return hit.exports;
  throw notFound(request, parent && parent.filename);
};
Module._resolveFilename = function (request, parent) {
  if (isBuiltin(request) || Module._cache[request]) return request;
  throw notFound(request, parent && parent.filename);
};
Module._nodeModulePaths = function (from) {
  const parts = String(from).split(/[\/]/);
  const out = [];
  for (let i = parts.length; i > 0; i--) {
    if (parts[i - 1] !== "node_modules") out.push(parts.slice(0, i).concat("node_modules").join("/"));
  }
  return out;
};
Module._initPaths = function () {};
Module._preloadModules = function () {};
Module.wrap = (script) => "(function (exports, require, module, __filename, __dirname) { " + script + "\n});";
Module.wrapper = ["(function (exports, require, module, __filename, __dirname) { ", "\n});"];
Module.createRequire = function createRequire(filename) {
  const from = String(filename).replace(/^file:\/\/\/?/, "");
  const req = function require(id) { return Module._load(id, { filename: from }, false); };
  req.resolve = Object.assign((id) => Module._resolveFilename(id, { filename: from }), { paths: () => Module._nodeModulePaths(from) });
  req.cache = Module._cache;
  req.main = undefined;
  req.extensions = Module._extensions;
  return req;
};
Module.register = function () {};
Module.syncBuiltinESMExports = function () {};
Module.findSourceMap = function () { return undefined; };
Module.SourceMap = class SourceMap { constructor(payload) { this.payload = payload; } findEntry() { return {}; } };
Module.enableCompileCache = function () { return { status: 3 }; };
Module.getCompileCacheDir = function () { return undefined; };
Module.findPackageJSON = function () { return undefined; };
Module.runMain = function () {};
Module.Module = Module;

module.exports = Module;
