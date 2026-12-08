"use strict";
const indirectEval = eval;
module.exports = {
  runInThisContext: (code) => indirectEval(code),
  runInNewContext: (code, ctx = {}) => { const keys = Object.keys(ctx); return new Function(...keys, "return eval(" + JSON.stringify(code) + ")")(...keys.map((k) => ctx[k])); },
  runInContext: (code, ctx) => module.exports.runInNewContext(code, ctx),
  createContext: (o = {}) => o,
  isContext: () => true,
  Script: class Script { constructor(code) { this.code = code; } runInThisContext() { return indirectEval(this.code); } runInNewContext(c) { return module.exports.runInNewContext(this.code, c); } runInContext(c) { return module.exports.runInNewContext(this.code, c); } },
};
