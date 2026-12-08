"use strict";
const builtins = ["assert", "buffer", "child_process", "crypto", "events", "fs", "os", "path", "process", "readline", "stream", "string_decoder", "timers", "url", "util", "perf_hooks", "worker_threads", "module", "querystring", "tty", "v8", "vm", "zlib", "http", "https", "net", "dns"];
function createRequire(filename) {
  const req = (id) => { throw Object.assign(new Error("Cannot find module '" + id + "'"), { code: "MODULE_NOT_FOUND" }); };
  req.resolve = (id) => id;
  req.cache = Object.create(null);
  return req;
}
module.exports = { createRequire, builtinModules: builtins, isBuiltin: (n) => builtins.includes(String(n).replace(/^node:/, "")), Module: function Module() {}, register() {}, syncBuiltinESMExports() {} };
