"use strict";
module.exports = { start() { throw new Error("repl is not supported by Overture"); }, REPLServer: class REPLServer {}, builtinModules: require("node:module").builtinModules };
