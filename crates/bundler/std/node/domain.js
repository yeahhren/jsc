"use strict";
const EventEmitter = require("node:events");
class Domain extends EventEmitter {
  constructor() { super(); this.members = []; }
  run(fn, ...a) { return fn(...a); }
  add() {} remove() {} bind(fn) { return fn; } intercept(fn) { return fn; } enter() {} exit() {} dispose() {}
}
module.exports = { Domain, create: () => new Domain(), createDomain: () => new Domain(), active: null };
